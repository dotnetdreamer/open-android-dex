//! A window's link to the phone, whatever draws the window (doc/apps-on-pc.md,
//! "The window"): its own socket to the phone's app server, the display size
//! it asks for, the phone's clock, and what the phone says about its app.
//! `win` (Windows) and `mac` (macOS) are the windows; this is what they share.
//!
//! Three threads of its own, so nothing waits on anything it does not need to:
//!
//! - the reader (over Wi-Fi, frames are acknowledged the moment they land,
//!   which is what the phone paces itself by), which hands each piece of the
//!   picture to the window as it comes;
//! - the writer (a slow link can make a write wait; the window never does);
//! - the clock (a ping a few times a minute: what says how old a frame is).
//!
//! A window's connection is not the window. When the way to the phone it took
//! goes — the cable pulled, Wi-Fi dropping — the window keeps its last picture,
//! and the app around it makes the connection again another way
//! ([`reconnect`]): to the same window on the phone, if its server is still up,
//! or the app opened in it again on a new one. Each connection has threads of
//! its own, and those of a connection that was replaced end quietly.
//!
//! A window can also show the phone's own screen instead of an app
//! ([`ScreenSpec`], [`start_screen`]; doc/phone-screen.md). Nothing on the phone
//! gets that window's size then: the phone says what shape its screen has
//! ([`Screen`]), the window takes that shape, and what the phone is told is the
//! room there is for the picture ([`Room`]).

use std::collections::HashMap;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::place::At;
use super::clipboard::{Clip, For};
use super::{adbsock, fetch, shape, sound, wire};

/// What a window is opened with.
pub struct Spec {
    pub id: u64,
    pub serial: String,
    pub socket: String,
    pub pkg: String,
    pub activity: Option<String>,
    pub label: String,
    /// The phone's name, shown after the app's in the title bar.
    pub device: String,
    pub icon_png: Option<Vec<u8>>,
    /// How Windows starts this app again from a pinned taskbar button.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub relaunch: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub relaunch_icon: Option<String>,
    /// How many windows are already open: each new one is cascaded from the last.
    pub cascade: u32,
    /// One of the phone's Linux windows, by its X id, instead of an Android app.
    pub linux: Option<i32>,
    /// The picture's size to open at, in pixels — a Linux window's own; else a phone's shape.
    pub size: Option<(u32, u32)>,
    /// How the app's window last closed (shape.rs): it opens the same way.
    /// None, the first time: a phone's shape.
    pub shape: Option<shape::Shape>,
    /// The phone is on a cable: its display can draw straight into the encoder, unpaced.
    pub direct: bool,
    /// How the window reaches its phone, said in its title bar: "USB" or "Wi‑Fi".
    pub via: &'static str,
    /// When the click that asked for the window came: what its first picture is timed from.
    pub clicked: Instant,
    /// The phone's notification it was opened from (its key): the app opens at
    /// what that is about — the conversation — rather than at its front screen.
    pub notif: Option<String>,
    /// Its game controls (apps/game): an Android app's window's; None for a Linux window and the probe.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub game: Option<Arc<super::game::Session>>,
}

/// What a window of the phone's own screen is opened with (doc/phone-screen.md).
/// It names no app and no size: the phone says what shape its screen has.
pub struct ScreenSpec {
    pub id: u64,
    pub serial: String,
    pub socket: String,
    /// What the phone is called, and with that its window.
    pub name: String,
    pub icon_png: Option<Vec<u8>>,
    /// Where its picture goes, when that is known: the window comes back, or
    /// was reckoned out before. The bar is above that, the borders beside it.
    pub at: Option<At>,
    /// Else the free part of the computer's screen it is to open on, once the
    /// phone has said its shape (`place::place_for`). None: of the screen the
    /// pointer is on.
    pub room: Option<At>,
    /// Which of the places side by side it has there: 0 is the middle.
    pub slot: u32,
    /// It comes back by itself: it is shown, and the keyboard stays with the
    /// window that has it.
    pub behind: bool,
    /// The phone is on a cable: its picture is not paced.
    pub direct: bool,
    /// "USB" or "Wi‑Fi".
    pub via: &'static str,
    /// When the click that asked for the window came: what its first picture is timed from.
    pub clicked: Instant,
    /// The game controls, of whichever app is in front there ([`Surface::front`]).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub game: Option<Arc<super::game::Session>>,
}

/// The phone's own screen as it is held now, in the phone's own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub w: u32,
    pub h: u32,
    /// How far it is turned from upright, in quarters: 0 to 3.
    pub rot: u32,
    pub dpi: u32,
}

impl Screen {
    /// What the phone says of it (the wire's `screen`); None if that is no shape.
    fn parse(v: &Value) -> Option<Screen> {
        let n = |key: &str| v[key].as_u64().unwrap_or(0) as u32;
        let s = Screen { w: n("w"), h: n("h"), rot: n("rot"), dpi: n("dpi") };
        (s.w > 0 && s.h > 0).then_some(s)
    }

    pub fn shape(&self) -> (u32, u32) {
        (self.w, self.h)
    }
}

/// An app on the phone: its package, and what the phone calls it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub pkg: String,
    pub label: String,
}

impl App {
    /// The app in front on the phone's own screen, as the phone says it (the
    /// wire's `front`). None: there is none that anybody opened, as on the home
    /// screen and the lock screen.
    fn in_front(v: &Value) -> Option<App> {
        let pkg = v["pkg"].as_str().filter(|p| !p.is_empty())?;
        let label = v["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(pkg);
        Some(App { pkg: pkg.to_string(), label: label.to_string() })
    }
}

/// The room a window has for the picture of the phone's screen, in this
/// computer's own pixels. The phone makes the largest picture of its screen
/// that fits, and never one larger than its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub w: u32,
    pub h: u32,
    /// The room there will be once the phone is turned a quarter: the window
    /// turns with it, but not one that fills the computer's screen. The phone
    /// knows it beforehand, so that its first turned picture is the right size.
    pub turned: (u32, u32),
    /// How many pictures a second this computer's screen can show.
    pub fps: u32,
}

/// What can be pulled down on the phone's own screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Notifications,
    QuickSettings,
}

/// What a window says about itself to the app.
pub enum Event {
    /// The first picture is on screen, this long after the click.
    Live(Duration),
    /// The app could not be shown, and why — said in the window, and to the app.
    Failed(String),
    /// The window's connection went while it showed its app: the way to the
    /// phone it took has gone. The window keeps its last picture meanwhile.
    Lost,
    /// A picture again, on a connection made again, this long after the last went.
    Back(Duration),
    /// The window is gone.
    Closed,
}

/// How a window reaches its phone: the adb serial its connection goes by,
/// the phone's app server there, and what the title bar says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub serial: String,
    pub socket: String,
    /// On a cable: the phone's display draws straight into the encoder, unpaced.
    pub direct: bool,
    /// "USB" or "Wi‑Fi".
    pub via: &'static str,
}

/// Why a connection made again did not take.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The phone's server has no such window: it is not the server the window
    /// had. The app can be opened in the window again.
    Unknown,
    /// The window ended on the phone while this computer was away — its app
    /// was opened on the phone, or this computer came too late. The app is the
    /// phone's: the window goes.
    Gone,
    /// The way there failed, or the app could not be opened.
    Failed(String),
}

/// What a window's title bar says of its phone: the way first — what
/// changes, and what a narrow window must not cut off — then the phone's
/// name: "Wi‑Fi · Galaxy S25".
pub fn way_line(phone: &str, via: &str) -> String {
    if phone.is_empty() {
        via.to_string()
    } else {
        format!("{via} · {phone}")
    }
}

/// How long a connection made again waits for the phone's first word: the
/// app opening again on a slow phone, its display and its launch.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a phone that shows its screen here may say nothing, though it is
/// asked for its clock every two seconds, before the window says that it waits.
const SILENCE: Duration = Duration::from_secs(5);

/// The phone app's display: its size in pixels and its density.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DisplaySize {
    pub w: u32,
    pub h: u32,
    pub dpi: u32,
}

impl DisplaySize {
    /// The display for a picture `w`×`h` pixels big at `scale` (pixels per point).
    pub fn for_area(w: u32, h: u32, scale: f32) -> Self {
        DisplaySize { w: w.max(160) & !1, h: h.max(160) & !1, dpi: density(scale) }
    }

    /// The display for an Android app's picture `w`×`h` pixels big at
    /// `scale`: as [`for_area`](Self::for_area), at the density that makes a
    /// wide window a tablet's size ([`layout_density`]).
    pub fn for_app(w: u32, h: u32, scale: f32) -> Self {
        let d = DisplaySize::for_area(w, h, scale);
        DisplaySize { dpi: layout_density(d.w, d.h, scale), ..d }
    }

    /// It is a tablet's size: its shorter side is [`TABLET_DP`] or more. What
    /// an app does with that room is the app's.
    pub fn tablet(&self) -> bool {
        self.w.min(self.h) as f64 * 160.0 >= TABLET_DP * self.dpi.max(1) as f64
    }
}

/// From this many dp on its shorter side a display is a tablet's size:
/// Android's `sw600dp`, where most apps that have a tablet layout change to
/// it — not every app's line: some go by their width, at sizes of their own,
/// and some have only the one layout — and the size from which Android 16
/// sets aside a fixed orientation in apps built for it (doc/apps-on-pc.md,
/// "Phone or tablet").
pub const TABLET_DP: f64 = 600.0;

/// How far a wide window's density may come down to make it a tablet's
/// size: to the desktop's Small display size (doc/sharp-desktop.md), never
/// further, so that its text is at most an eighth smaller.
pub const SMALLEST: f64 = 0.875;

/// The phone's density for a window at `scale`: one dp to one point of this
/// computer's own interface, as on the desktop that fits its screen.
pub fn density(scale: f32) -> u32 {
    ((160.0 * scale).round() as u32).clamp(72, 960)
}

/// The density of an Android app's display `w`×`h` pixels big at `scale`:
/// [`density`] — except a window wider than it is tall and short of a
/// tablet's [`TABLET_DP`] in height, which is given the density that makes it
/// 600 dp tall where that is no lower than [`SMALLEST`] of its own. The check
/// is on the whole dpi it would be given, rounded down, not on its height, so
/// the bound holds to the dpi. A maximised window on a laptop's short screen is a
/// tablet's shape a little smaller than a tablet; at one dp to the point it
/// was a phone stretched sideways. A window as narrow as a phone is left a
/// phone.
pub fn layout_density(w: u32, h: u32, scale: f32) -> u32 {
    let natural = density(scale);
    if w <= h || h as f64 * 160.0 >= TABLET_DP * natural as f64 {
        return natural;
    }
    let lean = (h as f64 * 160.0 / TABLET_DP).floor();
    if lean >= natural as f64 * SMALLEST {
        (lean as u32).clamp(72, natural)
    } else {
        natural
    }
}

/// This computer's monotonic clock, in µs from a fixed moment.
pub fn now_us() -> i64 {
    static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_micros() as i64
}

/// The median and 95th percentile of `v`, if it has any.
pub fn percentiles(v: &mut [f64]) -> (Option<f64>, Option<f64>) {
    if v.is_empty() {
        return (None, None);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    (Some(at(0.5)), Some(at(0.95)))
}

/// How long a note stays in the window once nothing is happening any more, ms:
/// as long as it takes to read, at an unhurried pace.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn note_ms(text: &str) -> u32 {
    const LEAST: u32 = 4500;
    const PER_CHARACTER: u32 = 65;
    (text.chars().count() as u32 * PER_CHARACTER).max(LEAST)
}

/// Our app on the phone, as a window of the phone's screen needs it: files
/// dropped on an app there and drags out of one go through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launcher {
    Ready,
    /// It is there, and too old for this.
    Old,
    Missing,
    /// This phone's Android does not have what it takes.
    Cannot,
}

impl Launcher {
    fn parse(state: &str) -> Option<Launcher> {
        Some(match state {
            "ready" => Launcher::Ready,
            "old" => Launcher::Old,
            "missing" => Launcher::Missing,
            "cannot" => Launcher::Cannot,
            _ => return None,
        })
    }
}

/// What the link needs of the window it belongs to. Called from the link's
/// threads, never the window's own.
pub trait Surface: Send + Sync {
    /// The app's name, for the log.
    fn label(&self) -> String;
    /// The display the window wants for its size and scale now.
    fn wanted(&self) -> DisplaySize;
    /// A piece of the picture: H.264 Annex B, with the wire's flags.
    fn video(&self, flags: u8, pts: u64, data: Vec<u8>);
    /// The picture has a new size: as coded, and the part that shows.
    fn format(&self, coded: (u32, u32), content: (u32, u32));
    /// The phone's own name for the app, for a window opened knowing only its package.
    fn named(&self, name: &str);
    /// A line to show in the window while it has no picture, or none.
    fn say(&self, text: Option<String>);
    /// How the window reaches its phone now, for its title bar: "USB" or "Wi‑Fi".
    fn way(&self, via: &str);
    /// A short note in the window — where the sound went, how far a dropped
    /// file is — in a strip under the title bar. A `busy` one stays until the
    /// next replaces it; any other goes after a few seconds. None takes it away.
    fn note(&self, text: Option<String>, busy: bool);
    /// The phone says the app has gone: the window goes, telling the phone nothing.
    fn gone(&self);
    /// The app has a drag under way that may leave the window, or no longer
    /// (doc/apps-on-pc.md, "Dragging out"): leaving with it hands it over.
    fn dragging(&self, on: bool);
    /// What a drag handed over carries, for this computer's own drag to take
    /// on; None, it carries nothing this computer can take.
    fn dragged(&self, offer: Option<fetch::Offer>);

    // Of a window of the phone's own screen only.

    /// The screen has this shape now: said after each connection is made and
    /// each time the phone is turned, always before the `format` and the first
    /// picture of that shape. No picture of the shape before comes after it.
    fn screen(&self, _screen: Screen) {}
    /// The room there is for its picture.
    fn room(&self) -> Room {
        let d = self.wanted();
        Room { w: d.w, h: d.h, turned: (d.h, d.w), fps: 60 }
    }
    /// The phone's own panel is dark while its screen goes on here, or is not,
    /// and whether this phone can do that at all.
    fn dark(&self, _on: bool, _can: bool) {}
    /// This app is in front there now, or none is: the window's game controls are one app's.
    fn front(&self, _app: Option<App>) {}
    /// How our app stands on the phone ([`Host::launcher`] hears it next, and may say otherwise).
    fn launcher(&self, _state: Launcher) {}
    /// The connection went ([`Event::Lost`] follows): the last picture stays,
    /// dimmed, and a line says so, until [`Link::is_lost`] says it is back.
    /// Or the phone has not been heard for a while on a connection that still
    /// stands, as over a Wi‑Fi it has walked away from ([`Link::is_silent`]).
    fn lost(&self) {}
    /// The phone answers again, on the connection it was silent on.
    fn heard(&self) {}
}

/// What a window asks of the app around it, from the window's own threads
/// and the link's: the app's policy, which the window only draws.
pub trait Host: Send + Sync {
    /// The window's news: its first picture, a failure, its end.
    fn event(&self, e: Event);
    /// This computer's clipboard for the phone, if it changed since either
    /// side last handed it over and it may go for `why`: the window came to the
    /// front, or a paste. Err: it cannot be pasted there, and what the window
    /// says instead.
    fn clip(&self, why: For) -> Result<Option<Clip>, String>;
    /// The title bar's sound menu, as things stand.
    fn sound_menu(&self) -> Vec<sound::Item>;
    /// A choice from that menu; `window` hears how it went.
    fn pick_sound(&self, choice: sound::Choice, window: Arc<dyn Surface>);
    /// Files dropped on the window, for the phone: `on` the app in it, where
    /// they were let go there, else not on the app (its title bar). `window`
    /// hears how they go.
    fn dropped(&self, paths: Vec<PathBuf>, on: Option<super::drops::On>, window: Arc<dyn Surface>);
    /// More's "Use phone as touchpad": the phone's screen up as the touchpad
    /// of its windows here (apps/pad.rs); `window` hears how it went.
    fn touchpad(&self, _window: Arc<dyn Surface>) {}
    /// More's "Use phone as game controller": the phone's screen up as a game
    /// controller for its windows here (apps/controller.rs); `window` hears how it went.
    fn controller(&self, _window: Arc<dyn Surface>) {}
    /// More's Copy, sent to the app as its copy key: whatever the phone
    /// copies next comes here as anything it copies does, and `window` says
    /// so — or that nothing was.
    fn copying(&self, window: Arc<dyn Surface>);
    /// The window is closing as `shape`: its app's next window opens the same
    /// way (shape.rs). A Linux window says nothing: its size is its app's.
    fn keep_shape(&self, _shape: shape::Shape) {}
    /// More's "Keep in Dock" (a Mac's): the app as an application of its own
    /// in the Dock, which opens it here again from there — this app started
    /// for it if need be (apps/pin.rs). `window` hears how it went.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn keep_in_dock(&self, _window: Arc<dyn Surface>) {}
    /// The person brought the window to the front or clicked in it: one
    /// waiting for its phone, or given up on it, is asked for again, as
    /// opening its app from the page does. Nothing for one showing its app.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn activated(&self) {}
    /// The person moved the window of the phone's screen or changed its size,
    /// or it turned with its phone: where its picture is now, for the next
    /// window to open there ([`ScreenSpec::at`]).
    fn moved(&self, _at: At) {}
    /// The phone takes neither fingers nor keys from here: its Android wants a
    /// permission for that which only the person can give on it.
    fn no_input(&self) {}
    /// How our app stands on the phone, for a window of its screen: said a
    /// moment after each connection is made, and when it changes. A phone that
    /// says nothing has not told.
    fn launcher(&self, _state: Launcher, _window: Arc<dyn Surface>) {}
    /// More's "Set up dragging files", which is there while our app is not on
    /// the phone; `window` hears how it goes.
    fn set_up_files(&self, _window: Arc<dyn Surface>) {}
}

/// One window's link: what both its sides and its threads share.
pub struct Link {
    out: Mutex<Option<Sender<Vec<u8>>>>,
    /// What this window is called to the phone's server, so that a connection
    /// made again finds the same window there.
    key: String,
    /// The way the window's connection takes now.
    route: Mutex<Route>,
    /// Which connection is the window's: the threads of one replaced end quietly.
    generation: AtomicU64,
    /// How often the phone has heard the window again on the connection it had
    /// already ([`Link::waits`]).
    heard_again: AtomicU64,
    /// What the window holds down on the phone.
    hand: Mutex<Hand>,
    /// The window decodes slower than the pictures come ([`Link::falls_behind`]).
    slow: AtomicBool,
    /// What the window opened, to open it again on a new server.
    opened: Mutex<Option<Shows>>,
    /// The phone's own screen, as the phone last said it: None for an app's window.
    screen: Mutex<Option<Screen>>,
    /// The room for its picture last told to the phone.
    room: Mutex<Room>,
    /// The window, for a connection made again from outside it.
    surface: Mutex<Option<Weak<dyn Surface>>>,
    /// When the connection went, until a picture comes again; `lost` says so without the lock.
    lost_at: Mutex<Option<Instant>>,
    lost: AtomicBool,
    /// …and since then a picture has come on another connection ([`Link::shown`]).
    returned: AtomicBool,
    /// When the phone was last heard (this computer's clock, µs), and whether
    /// that is so long ago that the window says so.
    heard_us: AtomicI64,
    silent: AtomicBool,
    /// Connections being made again now: one that ends meanwhile may only be
    /// the one the phone let go of for the new.
    switching: AtomicU64,
    /// The display size last asked of the phone.
    asked: Mutex<DisplaySize>,
    closing: AtomicBool,
    /// The app closes on the phone with the window, rather than going back to it.
    end_app: AtomicBool,
    live: AtomicBool,
    clicked: Instant,
    /// The phone's CLOCK_MONOTONIC minus this computer's clock (µs), from the
    /// ping with the shortest round trip: what turns a frame's timestamp into
    /// how old it is when it is shown. i64::MIN until the first answer.
    clock_offset_us: AtomicI64,
    best_rtt_us: AtomicU64,
    host: Arc<dyn Host>,
    /// The part of the coded picture that shows, as the phone last said it.
    content: Mutex<(u32, u32)>,
    /// The stream's last codec configuration (SPS and PPS): what a still needs before its key frame.
    config: Mutex<Option<Vec<u8>>>,
    /// Waiting for the next key frame: the game controls' editor, for its still.
    stills: Mutex<Vec<Sender<Still>>>,
    /// The picture since its last key frame, as it passed: the still when no
    /// new key frame comes. A picture that does not change sends nothing, and
    /// many games stop drawing once their window loses the keyboard.
    last_still: Mutex<Option<Gop>>,
}

/// One picture out of the stream, to be decoded by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Still {
    /// The part of the coded picture that shows: an encoder may have wanted it
    /// larger, or taken it only smaller than the phone's display is.
    pub shows: (u32, u32),
    /// The stream's configuration.
    pub config: Vec<u8>,
    /// A key frame, and the frames after it: the last of them is the picture.
    pub frames: Vec<Vec<u8>>,
}

/// The picture since its last key frame.
struct Gop {
    still: Still,
    bytes: usize,
    /// A new key frame was asked for, the frames having grown past [`GOP_MAX`].
    asked: bool,
}

/// How much of the picture is kept after its key frame before a new key frame
/// is asked for (and twice that, with none coming, before it is let go).
const GOP_MAX: usize = 8 << 20;

impl Link {
    /// A link, and the other end of what it sends: for [`start`].
    pub fn new(clicked: Instant, host: Arc<dyn Host>) -> (Arc<Link>, Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let mut b = [0u8; 12];
        crate::wireless::fill_random(&mut b);
        let link = Link {
            out: Mutex::new(Some(tx)),
            key: b.iter().map(|x| format!("{x:02x}")).collect(),
            route: Mutex::new(Route { serial: String::new(), socket: String::new(), direct: false, via: "" }),
            generation: AtomicU64::new(0),
            heard_again: AtomicU64::new(0),
            hand: Mutex::new(Hand::default()),
            slow: AtomicBool::new(false),
            opened: Mutex::new(None),
            screen: Mutex::new(None),
            room: Mutex::new(Room::default()),
            surface: Mutex::new(None),
            lost_at: Mutex::new(None),
            lost: AtomicBool::new(false),
            returned: AtomicBool::new(false),
            heard_us: AtomicI64::new(0),
            silent: AtomicBool::new(false),
            switching: AtomicU64::new(0),
            asked: Mutex::new(DisplaySize { w: 0, h: 0, dpi: 0 }),
            closing: AtomicBool::new(false),
            end_app: AtomicBool::new(false),
            live: AtomicBool::new(false),
            clicked,
            clock_offset_us: AtomicI64::new(i64::MIN),
            best_rtt_us: AtomicU64::new(u64::MAX),
            host,
            content: Mutex::new((0, 0)),
            config: Mutex::new(None),
            stills: Mutex::new(Vec::new()),
            last_still: Mutex::new(None),
        };
        (Arc::new(link), rx)
    }

    /// The phone asked for the picture as it is now, for the game controls'
    /// editor; [`Link::still_from`] waits for it. Asked before the editor's
    /// window opens, while the game still draws.
    pub fn ask_still(&self) -> Receiver<Still> {
        let (tx, rx) = mpsc::channel();
        self.stills.lock().unwrap().push(tx);
        if self.shows_screen() {
            // The phone's own screen may stand still, and then makes no picture a key frame could
            // be: the phone begins its picture anew, with all of the screen.
            self.send(wire::json(&json!({"t": "still"})));
        } else {
            self.ask_key_frame();
        }
        rx
    }

    /// What to decode for the picture now, or why not, after `wait`: the key
    /// frame asked for with [`Link::ask_still`] or — none coming in time — the
    /// last key frame and every frame after it.
    pub fn still_from(&self, rx: Receiver<Still>, wait: Duration) -> Result<Still, String> {
        // With the picture kept, a game that draws answers at once; one that doesn't is not waited for long.
        let kept = self.last_still.lock().unwrap().is_some();
        let wait = if kept { wait.min(Duration::from_millis(300)) } else { wait };
        rx.recv_timeout(wait).or_else(|_| {
            let last = self.last_still.lock().unwrap().as_ref().map(|g| g.still.clone());
            last.ok_or_else(|| "the phone sent no picture in time".to_string())
        })
    }

    /// The window shows the phone's own screen.
    fn shows_screen(&self) -> bool {
        matches!(*self.opened.lock().unwrap(), Some(Shows::Screen))
    }

    /// The phone's next picture whole, one that needs none before it. While
    /// nothing changes on the phone there is no next picture.
    pub fn ask_key_frame(&self) {
        self.send(wire::json(&json!({"t": "keyframe"})));
    }

    /// A piece of the picture, as it passes to the window: the configuration
    /// kept, a key frame handed to whoever waits for one. `keeps`: and the
    /// picture kept, with every frame since its last key frame.
    fn tap(&self, flags: u8, data: &[u8], keeps: bool) {
        if flags & wire::VIDEO_CONFIG != 0 {
            *self.config.lock().unwrap() = Some(data.to_vec());
        } else if flags & wire::VIDEO_KEY != 0 {
            let waiting = std::mem::take(&mut *self.stills.lock().unwrap());
            if waiting.is_empty() && !keeps {
                return;
            }
            let config = self.config.lock().unwrap().clone().unwrap_or_default();
            let still = Still { shows: *self.content.lock().unwrap(), config, frames: vec![data.to_vec()] };
            for tx in waiting {
                let _ = tx.send(still.clone());
            }
            if keeps {
                *self.last_still.lock().unwrap() = Some(Gop { still, bytes: data.len(), asked: false });
            }
        } else if keeps {
            let ask = {
                let mut kept = self.last_still.lock().unwrap();
                match kept.as_mut() {
                    Some(g) if g.bytes > 2 * GOP_MAX => {
                        *kept = None;
                        false
                    }
                    Some(g) => {
                        g.still.frames.push(data.to_vec());
                        g.bytes += data.len();
                        let ask = g.bytes > GOP_MAX && !g.asked;
                        g.asked |= ask;
                        ask
                    }
                    None => false,
                }
            };
            if ask {
                self.ask_key_frame();
            }
        }
    }

    /// A message to the phone, in the order they are sent here. A press, a key,
    /// a letter or a game controller's state meant for a phone that does not
    /// answer goes nowhere ([`Hand`]).
    pub fn send(&self, bytes: Vec<u8>) {
        if Hand::is_for(&bytes) {
            let waits = self.waits();
            if !self.hand.lock().unwrap().passes(&bytes, waits, now_us()) {
                return;
            }
        }
        if let Some(tx) = self.out.lock().unwrap().as_ref() {
            let _ = tx.send(bytes);
        }
    }

    /// The window of the phone's own screen says that it waits for the phone:
    /// nothing has come from it for a while, or its connection went. What is
    /// pressed or typed then would all be carried out at once when it answers
    /// again, on whatever is there by that time.
    pub fn waits(&self) -> bool {
        self.is_silent() || self.is_lost() && self.shows_screen()
    }

    /// The window decodes the pictures slower than they come: this computer
    /// has no video decoder, and a processor that is too slow for so many.
    /// From here on the phone hears of each one when it has been decoded
    /// ([`Link::decoded`]) rather than when it came, and sends no more than
    /// that; its own screen, drawn as often as it likes on a cable, it is
    /// asked to send that way too.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn falls_behind(&self) {
        if self.slow.swap(true, Ordering::SeqCst) || !self.shows_screen() {
            return;
        }
        log::info!("apps: pictures come faster than this computer decodes them: from here on the phone waits for it");
        let mut say = json!({"t": "resize", "direct": false});
        self.put_room(&mut say, *self.room.lock().unwrap());
        self.send(wire::json(&say));
    }

    /// A picture with [`wire::VIDEO_OWED`] on it has been decoded, or left out.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn decoded(&self) {
        self.send(wire::ack());
    }

    /// Another number each time the phone knows nothing of the game controls'
    /// fingers and the game controllers held here, which are sent again then:
    /// on a new connection (cable ↔ Wi‑Fi, or the same way back) it has let go
    /// of them, and while the window waited it was told of none. The pointer
    /// and the keys are this link's to put right ([`Hand`]).
    pub fn generation(&self) -> u64 {
        self.connection() + self.heard_again.load(Ordering::SeqCst)
    }

    /// Which connection is the window's: one more each time it is made again.
    fn connection(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// What the phone's server calls this window: how a notification of its
    /// app is opened in it, as well as how a new connection finds it.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn event(&self, e: Event) {
        self.host.event(e);
    }

    /// The window cannot show what it is for: the phone says so, or nothing on
    /// this computer draws it. One that has shown it before is as one whose
    /// connection went then: the next picture is its return.
    pub fn failed(&self, why: String) {
        if self.is_live() {
            self.went();
        }
        self.event(Event::Failed(why));
    }

    /// The app around the window: its sound menu, a drop.
    pub fn host(&self) -> &Arc<dyn Host> {
        &self.host
    }

    pub fn closing(&self) -> bool {
        self.closing.load(Ordering::SeqCst)
    }

    /// The way the window reaches its phone now.
    pub fn route(&self) -> Route {
        self.route.lock().unwrap().clone()
    }

    /// Its connection went, and no picture has come on another yet: what a
    /// window that only reports its first picture (Windows') checks each one for.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    /// Nothing has come from the phone for [`SILENCE`], pings unanswered, and
    /// its connection has not gone: that may take the system a while to say.
    pub fn is_silent(&self) -> bool {
        self.silent.load(Ordering::SeqCst)
    }

    /// The window is going. The phone is told what becomes of the app — back
    /// to the phone, or closed with the window ([`Link::end_app`]) — unless it
    /// is the one that said; the writer sends what it has and closes the
    /// socket, and with it the phone's display. True the first time.
    pub fn close(&self, tell_phone: bool) -> bool {
        if self.closing.swap(true, Ordering::SeqCst) {
            return false;
        }
        if tell_phone {
            self.send(wire::json(&json!({"t": "close", "app": self.after_close()})));
        }
        self.out.lock().unwrap().take();
        true
    }

    /// When the window closes, the app closes on the phone too — the tasks on
    /// its display removed, as swiping it out of Recents does — instead of
    /// going back to the phone.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn end_app(&self) {
        self.end_app.store(true, Ordering::SeqCst);
    }

    /// What the phone is told becomes of the app as the window closes.
    fn after_close(&self) -> &'static str {
        if self.end_app.load(Ordering::SeqCst) {
            "close"
        } else {
            "phone"
        }
    }

    /// The display size last asked of the phone.
    pub fn asked(&self) -> DisplaySize {
        *self.asked.lock().unwrap()
    }

    /// `want` is what the phone was asked for as the connection was made.
    fn asked_for(&self, want: Want) {
        match want {
            Want::Display(size) => *self.asked.lock().unwrap() = size,
            Want::Room(room) => *self.room.lock().unwrap() = room,
        }
    }

    /// Ask the phone for `want`, if that is not what was asked last.
    pub fn ask_size(&self, want: DisplaySize) {
        {
            let mut asked = self.asked.lock().unwrap();
            if *asked == want {
                return;
            }
            *asked = want;
        }
        self.send(wire::json(&json!({"t": "resize", "w": want.w, "h": want.h, "dpi": want.dpi})));
    }

    /// The phone's own screen as the phone last said it, in a window of it;
    /// None before its first word, and in an app's window.
    pub fn screen(&self) -> Option<Screen> {
        *self.screen.lock().unwrap()
    }

    /// The window, while there is one.
    fn window(&self) -> Option<Arc<dyn Surface>> {
        self.surface.lock().unwrap().as_ref().and_then(Weak::upgrade)
    }

    /// Tell the phone what room there is for the picture of its screen, if
    /// that is not what it was told last.
    pub fn ask_room(&self, room: Room) {
        {
            let mut told = self.room.lock().unwrap();
            if *told == room {
                return;
            }
            *told = room;
        }
        let mut say = json!({"t": "resize"});
        self.put_room(&mut say, room);
        self.send(wire::json(&say));
    }

    /// `room` in a message to the phone: with how its screen was held when the
    /// room was measured, as the phone may have been turned since.
    fn put_room(&self, say: &mut Value, room: Room) {
        say["w"] = json!(room.w);
        say["h"] = json!(room.h);
        say["tw"] = json!(room.turned.0);
        say["th"] = json!(room.turned.1);
        say["fps"] = json!(room.fps);
        if let Some(s) = self.screen() {
            say["rot"] = json!(s.rot);
        }
    }

    /// The phone's display that the window shows: the app's as it was asked
    /// for, or the phone's own screen as the phone last said it. What the
    /// pointer and fingers are counted in there.
    pub fn display(&self) -> DisplaySize {
        self.screen().map_or_else(|| self.asked(), |s| DisplaySize { w: s.w, h: s.h, dpi: s.dpi })
    }

    /// A point in a picture `area` pixels big as a point on the phone's display.
    pub fn to_display(&self, x: f64, y: f64, area: (u32, u32)) -> (u16, u16) {
        let DisplaySize { w: dw, h: dh, .. } = self.display();
        let (aw, ah) = (area.0.max(1) as f64, area.1.max(1) as f64);
        let fx = (x.max(0.0) * dw as f64 / aw).min(dw.saturating_sub(1) as f64);
        let fy = (y.max(0.0) * dh as f64 / ah).min(dh.saturating_sub(1) as f64);
        (fx as u16, fy as u16)
    }

    /// A key pressed and let go on the phone: a button of the bar, More's Copy.
    pub fn press(&self, code: u16, meta: u32) {
        for down in [true, false] {
            self.send(wire::key(down, 0, code, meta));
        }
    }

    /// Pull down the phone's notifications or quick settings.
    pub fn panel(&self, which: Panel) {
        if self.waits() {
            return;
        }
        let what = match which {
            Panel::Notifications => "notifications",
            Panel::QuickSettings => "settings",
        };
        self.send(wire::json(&json!({"t": "panel", "what": what})));
    }

    /// Wake the phone, if it sleeps.
    pub fn wake(&self) {
        self.send(wire::json(&json!({"t": "wake"})));
    }

    /// The phone's own panel off while its screen goes on here, or on again.
    pub fn dark(&self, on: bool) {
        self.send(wire::json(&json!({"t": "dark", "on": on})));
    }

    /// This computer's clipboard to the phone ahead of a paste there, over this
    /// window's own socket — so it lands before the paste that follows it on
    /// the same socket. False if the paste is not to be sent either: what was
    /// copied does not go to a phone, which the window says, or the phone does
    /// not answer.
    pub fn hand_clipboard_over(&self) -> bool {
        if self.waits() {
            return false;
        }
        match self.host.clip(For::Paste) {
            Ok(clip) => {
                if let Some(clip) = clip {
                    self.send_clip(clip);
                }
                true
            }
            Err(why) => {
                if let Some(window) = self.window() {
                    window.note(Some(why), false);
                }
                false
            }
        }
    }

    /// The window came to the front: what was copied on this computer
    /// meanwhile is on the phone too, as far as that goes there by itself.
    pub fn in_front(&self) {
        if self.waits() {
            return;
        }
        if let Ok(Some(clip)) = self.host.clip(For::Front) {
            self.send_clip(clip);
        }
    }

    fn send_clip(&self, clip: Clip) {
        self.send(wire::json(&json!({"t": "clip", "text": clip.text, "private": clip.private})));
    }

    /// A picture is on screen: the first is said once, timed from the click;
    /// the first after the connection went, timed from its going.
    pub fn shown(&self) {
        if !self.live.swap(true, Ordering::SeqCst) {
            self.host.event(Event::Live(self.clicked.elapsed()));
        }
        // Pictures of the last connection may still be on their way through the
        // window when it goes: those are no return.
        if self.returned.swap(false, Ordering::SeqCst) && self.lost.swap(false, Ordering::SeqCst) {
            self.heard_again.fetch_add(1, Ordering::SeqCst);
            if let Some(at) = self.lost_at.lock().unwrap().take() {
                self.host.event(Event::Back(at.elapsed()));
            }
        }
    }

    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }

    /// Its connection went: the window keeps its last picture until another brings one.
    fn went(&self) {
        self.lost_at.lock().unwrap().get_or_insert_with(Instant::now);
        self.returned.store(false, Ordering::SeqCst);
        self.lost.store(true, Ordering::SeqCst);
    }

    /// A picture has come from the phone.
    fn came(&self) {
        if self.lost.load(Ordering::SeqCst) {
            self.returned.store(true, Ordering::SeqCst);
        }
    }

    /// How old a frame the phone stamped `pts` (its clock, µs) is now, in ms —
    /// once the phone's clock is known.
    pub fn age_ms(&self, pts: u64) -> Option<f64> {
        self.age_ms_at(pts, now_us())
    }

    /// How old a frame stamped `pts` was at `at` (this computer's clock, µs), in ms.
    pub fn age_ms_at(&self, pts: u64, at: i64) -> Option<f64> {
        let offset = self.clock_offset_us.load(Ordering::SeqCst);
        if offset == i64::MIN {
            return None;
        }
        let age = (at + offset - pts as i64) as f64 / 1000.0;
        (0.0..2000.0).contains(&age).then_some(age)
    }
}

/// Where the link goes, and what it opens there.
#[derive(Clone)]
pub struct NetSpec {
    pub serial: String,
    pub socket: String,
    pub pkg: String,
    pub activity: Option<String>,
    pub linux: Option<i32>,
    pub direct: bool,
    /// "USB" or "Wi‑Fi": how the window reaches the phone, for its title bar.
    pub via: &'static str,
    /// The notification the window was opened from, for its first opening only.
    pub notif: Option<String>,
}

/// What a window shows, as the phone is asked for it.
#[derive(Clone)]
enum Shows {
    App(NetSpec),
    /// The phone's own screen.
    Screen,
}

impl Shows {
    /// What it is called in the log and in the threads' names.
    fn name(&self) -> &str {
        match self {
            Shows::App(net) => &net.pkg,
            Shows::Screen => "screen",
        }
    }

    /// Whether the picture is kept for a still of it: a game in a window of its
    /// own may draw no more once the editor of its controls has the keyboard.
    /// The phone's own screen gives one whenever it is asked ([`Link::ask_still`]).
    fn keeps_stills(&self) -> bool {
        matches!(self, Shows::App(_))
    }
}

/// Connect to the phone and open the app, on the link's own threads.
pub fn start(link: Arc<Link>, surface: Arc<dyn Surface>, net: NetSpec, out: Receiver<Vec<u8>>) {
    let route = Route { serial: net.serial.clone(), socket: net.socket.clone(), direct: net.direct, via: net.via };
    begin(link, surface, route, Shows::App(net), out);
}

/// Connect to the phone and open its own screen, likewise.
pub fn start_screen(link: Arc<Link>, surface: Arc<dyn Surface>, spec: &ScreenSpec, out: Receiver<Vec<u8>>) {
    let route = Route { serial: spec.serial.clone(), socket: spec.socket.clone(), direct: spec.direct, via: spec.via };
    begin(link, surface, route, Shows::Screen, out);
}

fn begin(link: Arc<Link>, surface: Arc<dyn Surface>, route: Route, shows: Shows, out: Receiver<Vec<u8>>) {
    *link.route.lock().unwrap() = route.clone();
    // Opened again on a new server, the app opens as it is: its notification was the first opening's.
    *link.opened.lock().unwrap() = Some(match &shows {
        Shows::App(net) => Shows::App(NetSpec { notif: None, ..net.clone() }),
        Shows::Screen => Shows::Screen,
    });
    *link.surface.lock().unwrap() = Some(Arc::downgrade(&surface));
    let _ = thread::Builder::new()
        .name(format!("app-socket-{}", shows.name()))
        .spawn(move || run(link, surface, route, shows, out));
}

/// How large a picture a window asks for: the size of its app's display, or the
/// room for the picture of the phone's screen.
#[derive(Clone, Copy)]
enum Want {
    Display(DisplaySize),
    Room(Room),
}

impl Shows {
    fn want(&self, surface: &dyn Surface) -> Want {
        match self {
            Shows::App(_) => Want::Display(surface.wanted()),
            Shows::Screen => Want::Room(surface.room()),
        }
    }
}

/// What asks the phone for the window's picture: `reopen`, to open what it
/// shows, else to take the window up again that the phone still has.
fn ask_for(link: &Link, shows: &Shows, want: Want, direct: bool, reopen: bool) -> Value {
    let mut say = match (shows, want) {
        (Shows::App(net), Want::Display(want)) if reopen => return open_message(net, want, direct, &link.key),
        (_, Want::Display(want)) => json!({"t": "attach", "w": want.w, "h": want.h, "dpi": want.dpi}),
        (_, Want::Room(room)) => {
            let mut say = if reopen {
                json!({"t": "open", "screen": true, "onClose": "phone"})
            } else {
                json!({"t": "attach"})
            };
            link.put_room(&mut say, room);
            say
        }
    };
    say["key"] = json!(link.key);
    say["direct"] = json!(direct && !link.slow.load(Ordering::SeqCst));
    say
}

/// What opens the app in a window on the phone — this one's, by its key.
fn open_message(net: &NetSpec, want: DisplaySize, direct: bool, key: &str) -> Value {
    let mut open = json!({
        "t": "open",
        "pkg": net.pkg,
        "activity": net.activity.clone().unwrap_or_default(),
        "w": want.w,
        "h": want.h,
        "dpi": want.dpi,
        "fps": 60,
        "onClose": "phone",
        "direct": direct,
        "key": key,
    });
    if let Some(xid) = net.linux {
        open["linux"] = json!(xid);
    }
    if let Some(key) = &net.notif {
        open["notif"] = json!(key);
    }
    open
}

fn run(link: Arc<Link>, surface: Arc<dyn Surface>, route: Route, shows: Shows, out_rx: Receiver<Vec<u8>>) {
    let mut stream = match adbsock::connect(&route.serial, &route.socket) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("apps: {}: cannot reach the phone: {e}", shows.name());
            surface.say(Some("Couldn't reach your phone. Is it still connected?".into()));
            link.event(Event::Failed(e));
            return;
        }
    };
    let want = shows.want(surface.as_ref());
    link.asked_for(want);
    if stream.write_all(&wire::json(&ask_for(&link, &shows, want, route.direct, true))).is_err() {
        surface.say(Some("Couldn't reach your phone. Is it still connected?".into()));
        link.event(Event::Failed("the phone did not take the window".into()));
        return;
    }
    serve(link, surface, shows, stream, out_rx, 0, None);
}

/// Make the window's connection again, over `route`: to the same window on
/// the phone (its server still up), or — `reopen` — the app opened in it
/// again, on a new server. Waits for the phone's first word, so the caller
/// knows which it got; on success the window's picture follows on threads of
/// this connection's own, and the title bar says the new way.
pub fn reconnect(link: &Arc<Link>, route: Route, reopen: bool) -> Result<(), Refused> {
    link.switching.fetch_add(1, Ordering::SeqCst);
    let made = connect_again(link, route, reopen);
    link.switching.fetch_sub(1, Ordering::SeqCst);
    made
}

fn connect_again(link: &Arc<Link>, route: Route, reopen: bool) -> Result<(), Refused> {
    // The connection it has as it asks for another: two ways may be tried side by side.
    let had = link.connection();
    let surface = link.window().ok_or_else(|| Refused::Failed("the window has closed".into()))?;
    let shows = link.opened.lock().unwrap().clone().ok_or_else(|| Refused::Failed("the window has not opened yet".into()))?;
    if link.closing() {
        return Err(Refused::Failed("the window is closing".into()));
    }
    let mut stream = adbsock::connect(&route.serial, &route.socket).map_err(Refused::Failed)?;
    let want = shows.want(surface.as_ref());
    let ask = ask_for(link, &shows, want, route.direct, reopen);
    stream.write_all(&wire::json(&ask)).map_err(|e| Refused::Failed(format!("the phone: {e}")))?;
    let _ = stream.set_read_timeout(Some(ANSWER_TIMEOUT));
    let first = match wire::read(&mut stream) {
        Ok(Some(m)) => m,
        Ok(None) => return Err(Refused::Failed("the phone closed the connection".into())),
        Err(e) => return Err(Refused::Failed(format!("the phone did not answer: {e}"))),
    };
    let _ = stream.set_read_timeout(None);
    answer_of(&first)?;
    let (generation, rx) = take_over(link, had, want, &route)?;
    surface.way(route.via);
    let (link, name) = (link.clone(), format!("app-socket-{}", shows.name()));
    thread::Builder::new()
        .name(name)
        .spawn(move || serve(link, surface, shows, stream, rx, generation, Some(first)))
        .map(|_| ())
        .map_err(|e| Refused::Failed(e.to_string()))
}

/// The window's connection is the one just made from here on, over `route`:
/// its number, and what is sent on it. The last one's writer ends with its
/// channel. A window closing meanwhile closes this one too, and so does another
/// connection made since this one was asked for, when the window `had` its last:
/// that one was quicker, and the phone has let go of this one for it already.
fn take_over(link: &Link, had: u64, want: Want, route: &Route) -> Result<(u64, Receiver<Vec<u8>>), Refused> {
    let mut out = link.out.lock().unwrap();
    if link.closing() {
        return Err(Refused::Failed("the window is closing".into()));
    }
    if link.connection() != had {
        return Err(Refused::Failed("another connection was quicker".into()));
    }
    link.asked_for(want);
    *link.route.lock().unwrap() = route.clone();
    // The new way's own round trip, not the last one's.
    link.best_rtt_us.store(u64::MAX, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    for word in link.hand.lock().unwrap().first_words() {
        let _ = tx.send(word);
    }
    *out = Some(tx);
    Ok((link.generation.fetch_add(1, Ordering::SeqCst) + 1, rx))
}

/// What the phone's first word on a connection made again says: it took the
/// window ("attached", or the display an app opened on), or why not.
fn answer_of(first: &wire::Msg) -> Result<(), Refused> {
    if first.kind != wire::JSON {
        return Ok(());
    }
    let v: Value = serde_json::from_slice(&first.data).unwrap_or(Value::Null);
    if v["t"] != "state" {
        return Ok(());
    }
    Err(match v["state"].as_str() {
        Some("closed") => Refused::Gone,
        Some("unknown") => Refused::Unknown,
        _ => Refused::Failed(v["message"].as_str().unwrap_or("the app could not be opened").to_string()),
    })
}

/// Hand the window's app back to the phone — or close it there, if the window
/// asked for that ([`Link::end_app`]) — over `route`, for a window closed
/// while its connection was gone: the phone's server still has it waiting.
/// False if the phone could not be told that way; true once it has been, or
/// has answered that it no longer has the window.
pub fn hand_back(link: &Link, route: &Route) -> bool {
    let Ok(mut stream) = adbsock::connect(&route.serial, &route.socket) else { return false };
    let Some(shows) = link.opened.lock().unwrap().clone() else { return false };
    let want = match shows {
        Shows::App(_) => Want::Display(link.asked()),
        Shows::Screen => Want::Room(*link.room.lock().unwrap()),
    };
    let ask = ask_for(link, &shows, want, route.direct, false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    if stream.write_all(&wire::json(&ask)).is_err() {
        return false;
    }
    let Ok(Some(first)) = wire::read(&mut stream) else { return false };
    if answer_of(&first).is_err() {
        return true;
    }
    let close = wire::json(&json!({"t": "close", "app": link.after_close()}));
    stream.write_all(&close).and_then(|()| stream.flush()).is_ok()
}

/// One of the window's connections: what the window sends, in order, on a
/// writer of its own; the phone's clock; and what the phone says, on this
/// thread. `first` is a word of the phone's read already.
fn serve(
    link: Arc<Link>,
    surface: Arc<dyn Surface>,
    shows: Shows,
    stream: TcpStream,
    out_rx: Receiver<Vec<u8>>,
    generation: u64,
    first: Option<wire::Msg>,
) {
    let mut writer = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => {
            link.event(Event::Failed(e.to_string()));
            return;
        }
    };
    let ack_tx = link.out.lock().unwrap().clone();
    let w_stream = stream.try_clone().ok();
    let screen = matches!(shows, Shows::Screen);
    if screen {
        urgent();
    }
    let _ = thread::Builder::new().name("app-out".into()).spawn(move || {
        if screen {
            urgent();
        }
        let mut moves = Moves::default();
        let mut next = None;
        while let Some(mut bytes) = next.take().or_else(|| out_rx.recv().ok()) {
            // A finger's moves that piled up while the last message was written
            // are one move, to where the finger is now.
            while screen {
                let Ok(after) = out_rx.try_recv() else { break };
                if !moves.overtaken(&bytes, &after) {
                    next = Some(after);
                    break;
                }
                bytes = after;
            }
            moves.sent(&bytes);
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
        // The window closed, or this connection was replaced: the socket goes.
        let _ = writer.flush();
        if let Some(s) = w_stream {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    });
    // The phone's clock, a few times a minute: each answer says what it read,
    // and the one that came back quickest says it with the least doubt.
    let pings: Arc<Mutex<HashMap<u64, i64>>> = Arc::new(Mutex::new(HashMap::new()));
    let done = Arc::new(AtomicBool::new(false));
    {
        let (link, surface, pings, done) = (link.clone(), surface.clone(), pings.clone(), done.clone());
        let _ = thread::Builder::new().name("app-clock".into()).spawn(move || {
            let mut n = 0u64;
            while !link.closing() && !done.load(Ordering::SeqCst) && link.generation.load(Ordering::SeqCst) == generation {
                if screen && link.is_live() && !link.is_lost() {
                    let quiet = now_us() - link.heard_us.load(Ordering::SeqCst);
                    if quiet > SILENCE.as_micros() as i64 && !link.silent.swap(true, Ordering::SeqCst) {
                        log::info!("apps: {}: nothing from the phone for {} s", surface.label(), quiet / 1_000_000);
                        surface.lost();
                    }
                }
                n += 1;
                pings.lock().unwrap().insert(n, now_us());
                link.send(wire::json(&json!({"t": "ping", "n": n})));
                thread::sleep(Duration::from_millis(if n < 5 { 300 } else { 2000 }));
            }
        });
    }
    read_loop(&link, surface.as_ref(), &shows, stream, ack_tx, pings, generation, first);
    done.store(true, Ordering::SeqCst);
}

/// This thread carries the phone's screen, or the hand on it: it goes before
/// whatever else the computer is busy with.
fn urgent() {
    #[cfg(any(windows, target_os = "macos"))]
    super::native::urgent();
}

/// What the window holds down on its phone, as it said so there: the mouse's
/// buttons, a touch screen's fingers, keys.
///
/// The phone keeps a button and a key held when a new connection takes the
/// window over, so that a drag goes on across a move between Wi‑Fi and the
/// cable. One let go while the old connection was dying, and nobody knew yet,
/// would so stay held there for good: a long press by itself, and the next
/// click a swipe from the old place. So each new connection begins with what
/// the pointer holds, or that it holds nothing any more, and with the keys let
/// go, as far as the phone has not answered since.
///
/// And while the window says that it waits for its phone, nothing is begun
/// ([`Link::waits`]): only what lets something go gets through.
#[derive(Default)]
struct Hand {
    /// The buttons held, and the last message that held one or let it go.
    buttons: u8,
    pointer: Option<[u8; 14]>,
    /// When the last button was let go (µs), until the phone has heard it.
    let_go: Option<i64>,
    fingers: Vec<u8>,
    keys: Vec<u16>,
    /// The keys let go, each until the phone has heard it.
    keys_let_go: Vec<(u16, i64)>,
}

impl Hand {
    /// Whether `message` is one of the hand's.
    fn is_for(message: &[u8]) -> bool {
        matches!(message.first(), Some(&(wire::POINTER | wire::SCROLL | wire::KEY | wire::TEXT | wire::TOUCH | wire::GAMEPAD)))
    }

    /// Whether `message`, one of the hand's, is to go out at `now`; what it
    /// holds and lets go is remembered if so.
    fn passes(&mut self, message: &[u8], waits: bool, now: i64) -> bool {
        if let Some((buttons, _)) = wire::pointer_of(message) {
            let (pressed, released) = (buttons & !self.buttons != 0, self.buttons & !buttons != 0);
            if waits && (pressed || !released) {
                return false;
            }
            if buttons != 0 || released {
                self.let_go = (buttons == 0).then_some(now);
                // Not where it is moved to with nothing held: it was let go here.
                self.pointer = message.try_into().ok();
            }
            self.buttons = buttons;
            return true;
        }
        if let Some((down, code)) = wire::key_of(message) {
            let held = self.keys.contains(&code);
            if down {
                if waits {
                    return false;
                }
                if !held {
                    self.keys.push(code);
                }
                self.keys_let_go.retain(|k| k.0 != code);
            } else if held {
                self.keys.retain(|k| *k != code);
                self.keys_let_go.push((code, now));
            }
            // The letting go of a key whose press went nowhere goes there too: of Home, it alone is a Home.
            return down || held;
        }
        if let Some(fingers) = wire::fingers_of(message) {
            let fewer = fingers.clone().count() < self.fingers.len() && fingers.clone().all(|f| self.fingers.contains(&f));
            if waits && !fewer {
                return false;
            }
            self.fingers.clear();
            self.fingers.extend(fingers);
            return true;
        }
        // The wheel, what is typed, and a game controller.
        !waits
    }

    /// The phone has answered what was sent to it at `sent`, and so has had all that went before.
    fn heard(&mut self, sent: i64) {
        self.let_go = self.let_go.filter(|at| *at >= sent);
        self.keys_let_go.retain(|k| k.1 >= sent);
    }

    /// What a new connection hears before anything else.
    fn first_words(&self) -> Vec<Vec<u8>> {
        let pointer = self.pointer.filter(|_| self.buttons != 0 || self.let_go.is_some());
        let keys = self.keys_let_go.iter().map(|(code, _)| wire::key(false, 0, *code, 0));
        pointer.map(|p| p.to_vec()).into_iter().chain(keys).collect()
    }
}

/// Which of the finger's messages may be left out for the one behind it.
#[derive(Default)]
struct Moves {
    /// The buttons held in the last pointer message that went out.
    held: u8,
    /// The fingers that were down in the last message about several.
    down: Vec<u8>,
}

impl Moves {
    /// `now` only says where the pointer is, and `after` says it anew. Never
    /// one that presses or lets go: where a swipe begins and ends counts.
    fn overtaken(&self, now: &[u8], after: &[u8]) -> bool {
        if let (Some(a), Some(b)) = (wire::pointer_of(now), wire::pointer_of(after)) {
            return a == b && a.0 == self.held;
        }
        match (wire::fingers_of(now), wire::fingers_of(after)) {
            (Some(a), Some(b)) => a.clone().eq(b) && a.eq(self.down.iter().copied()),
            _ => false,
        }
    }

    fn sent(&mut self, bytes: &[u8]) {
        if let Some((buttons, _)) = wire::pointer_of(bytes) {
            self.held = buttons;
        }
        if let Some(fingers) = wire::fingers_of(bytes) {
            self.down.clear();
            self.down.extend(fingers);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_loop(
    link: &Link,
    surface: &dyn Surface,
    shows: &Shows,
    mut stream: TcpStream,
    ack: Option<Sender<Vec<u8>>>,
    pings: Arc<Mutex<HashMap<u64, i64>>>,
    generation: u64,
    mut first: Option<wire::Msg>,
) {
    let ack_bytes = wire::ack();
    // Whether the phone paces its frames by these acks; a stream drawn straight
    // into the encoder (on a cable) does not, and an ack a frame is then only
    // a wake-up on both ends. Until the phone says, as a phone that never says.
    let mut paced = true;
    let mut said_stats = Instant::now();
    loop {
        let m = match first.take() {
            Some(m) => m,
            None => match wire::read(&mut stream) {
                Ok(Some(m)) => m,
                Ok(None) | Err(_) => break,
            },
        };
        // Another connection has the window: a late picture of this one's after the
        // first of that one's would spoil every one up to the next whole one.
        if link.connection() != generation {
            return;
        }
        link.heard_us.store(now_us(), Ordering::SeqCst);
        if link.silent.swap(false, Ordering::SeqCst) {
            // After it: what is sent for the new number goes out.
            link.heard_again.fetch_add(1, Ordering::SeqCst);
            surface.heard();
        }
        match m.kind {
            wire::VIDEO => {
                let Some((mut flags, pts, data)) = wire::video(&m.data) else { continue };
                if paced && flags & wire::VIDEO_CONFIG == 0 {
                    // Acknowledged on arrival: the phone paces itself by the link, not by
                    // this decoder — unless that is what is too slow for it.
                    if link.slow.load(Ordering::SeqCst) {
                        flags |= wire::VIDEO_OWED;
                    } else if let Some(a) = &ack {
                        let _ = a.send(ack_bytes.clone());
                    }
                }
                link.tap(flags, data, shows.keeps_stills());
                link.came();
                surface.video(flags, pts, data.to_vec());
            }
            wire::JSON => {
                let Ok(v) = serde_json::from_slice::<Value>(&m.data) else { continue };
                match v["t"].as_str() {
                    Some("pong") => {
                        let arrived = now_us();
                        let sent = v["n"].as_u64().and_then(|n| pings.lock().unwrap().remove(&n));
                        if let Some(sent) = sent {
                            link.hand.lock().unwrap().heard(sent);
                        }
                        if let (Some(sent), Some(at)) = (sent, v["at"].as_i64()) {
                            let rtt = (arrived - sent).max(0) as u64;
                            if rtt <= link.best_rtt_us.load(Ordering::SeqCst) {
                                link.best_rtt_us.store(rtt, Ordering::SeqCst);
                                // The phone read its clock about half way through the round trip.
                                link.clock_offset_us.store(at - (sent + rtt as i64 / 2), Ordering::SeqCst);
                            }
                        }
                    }
                    Some("display") => {
                        if let Some(name) = v["label"].as_str().filter(|n| !n.is_empty()) {
                            surface.named(name);
                        }
                    }
                    Some("drag") => surface.dragging(v["on"].as_bool() == Some(true)),
                    // The phone could not make a game controller (doc/game-mode.md): said once per window.
                    Some("gamepad") if v["ok"].as_bool() == Some(false) => {
                        log::warn!("apps: {}: the phone made no game controller: {}", surface.label(), v["message"]);
                        surface.note(Some(super::gamepad::REFUSED.into()), false);
                    }
                    // The phone holds the controller's input: the window's display does not have its
                    // focus, which below Android 13 only a click there gives (doc/game-mode.md).
                    Some("gamepad") if v["focus"].as_bool() == Some(false) => {
                        log::info!("apps: {}: the game controller waits for a click in the window", surface.label());
                        surface.note(Some(super::gamepad::CLICK_FIRST.into()), false);
                    }
                    Some("dragged") => surface.dragged(fetch::Offer::parse(&v)),
                    Some("noInput") => link.host.no_input(),
                    // The phone's own screen: what it is like, and each time it turned.
                    Some("screen") => {
                        if let Some(screen) = Screen::parse(&v) {
                            log::info!("apps: the phone's screen is {}x{}, turned {}", screen.w, screen.h, screen.rot);
                            *link.screen.lock().unwrap() = Some(screen);
                            surface.screen(screen);
                        }
                    }
                    Some("dark") => surface.dark(v["on"].as_bool() == Some(true), v["can"].as_bool() != Some(false)),
                    Some("front") => surface.front(App::in_front(&v)),
                    Some("launcher") => {
                        if let Some(state) = v["state"].as_str().and_then(Launcher::parse) {
                            log::info!("apps: our app on the phone: {state:?}");
                            surface.launcher(state);
                            if let Some(window) = link.window() {
                                link.host.launcher(state, window);
                            }
                        }
                    }
                    Some("video") => {
                        let coded = (v["w"].as_u64().unwrap_or(0) as u32, v["h"].as_u64().unwrap_or(0) as u32);
                        let content = (v["cw"].as_u64().unwrap_or(0) as u32, v["ch"].as_u64().unwrap_or(0) as u32);
                        paced = v["paced"].as_bool() != Some(false);
                        log::info!(
                            "apps: {}: {}x{} from {}{}, {} kb/s",
                            surface.label(),
                            content.0,
                            content.1,
                            v["encoder"].as_str().unwrap_or("?"),
                            if v["hw"].as_bool() == Some(true) { "" } else { " (software)" },
                            v["bitrate"].as_u64().unwrap_or(0) / 1000
                        );
                        *link.content.lock().unwrap() = content;
                        surface.format(coded, content);
                        // The phone has caught up with a resize: ask for the next if the window moved on.
                        match shows.want(surface) {
                            Want::Display(size) => link.ask_size(size),
                            Want::Room(room) => link.ask_room(room),
                        }
                    }
                    Some("state") => {
                        let message = v["message"].as_str().map(str::to_string);
                        match v["state"].as_str() {
                            Some("closed") => {
                                surface.gone();
                                return;
                            }
                            Some("failed") => {
                                let text = message.unwrap_or_else(|| match shows {
                                    Shows::App(_) => "The app could not be opened.".into(),
                                    Shows::Screen => "Your phone's screen could not be shown.".into(),
                                });
                                link.failed(text.clone());
                                match shows {
                                    // The program around it makes a connection anew at once.
                                    Shows::Screen if link.is_live() => surface.lost(),
                                    _ => surface.say(Some(text)),
                                }
                            }
                            _ => {}
                        }
                    }
                    Some("stats") => {
                        if said_stats.elapsed() >= Duration::from_secs(10) {
                            said_stats = Instant::now();
                            // The phone times its frames' acks; without acks, the clock's quickest ping.
                            let rtt = match v["rttMs"].as_f64() {
                                Some(ms) if ms >= 0.0 => format!("{ms}"),
                                _ => match link.best_rtt_us.load(Ordering::SeqCst) {
                                    u64::MAX => "?".into(),
                                    us => format!("{:.1}", us as f64 / 1000.0),
                                },
                            };
                            log::info!(
                                "apps: {}: phone sends {} fps, {} kb/s, {} ms in the encoder, link round trip {} ms",
                                surface.label(),
                                v["fps"],
                                v["kbps"],
                                v["encodeMs"],
                                rtt
                            );
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    // The phone lets go of a connection as another takes the window: until
    // that one is made, this end may only be that.
    let until = Instant::now() + ANSWER_TIMEOUT;
    while link.switching.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
    if link.closing() || link.generation.load(Ordering::SeqCst) != generation {
        // Closed, or another connection has the window now.
        return;
    }
    if link.is_live() {
        // The way to the phone this connection took has gone. The window keeps
        // its last picture; the app around it makes the connection again. A drag
        // of the app's under way there has ended, and nobody is left to say so.
        surface.dragging(false);
        link.went();
        log::info!("apps: {}: the connection over {} went", surface.label(), link.route().via);
        surface.lost();
        link.event(Event::Lost);
    } else {
        surface.say(Some(match shows {
            Shows::App(_) => "Your phone stopped answering. Open the app again to bring it back.".into(),
            Shows::Screen => "Your phone stopped answering.".into(),
        }));
        link.event(Event::Failed("the phone stopped answering".into()));
    }
}

/// A link of nobody's, for the tests of what uses one; and what it would send.
#[cfg(test)]
pub(super) fn alone() -> (Arc<Link>, Receiver<Vec<u8>>) {
    Link::new(Instant::now(), Arc::new(tests::NoHost))
}

#[cfg(test)]
mod tests {
    use super::super::keys;
    use super::*;

    pub(super) struct NoHost;

    impl Host for NoHost {
        fn event(&self, _e: Event) {}
        fn clip(&self, _why: For) -> Result<Option<Clip>, String> {
            Ok(None)
        }
        fn sound_menu(&self) -> Vec<sound::Item> {
            Vec::new()
        }
        fn pick_sound(&self, _choice: sound::Choice, _window: Arc<dyn Surface>) {}
        fn dropped(&self, _paths: Vec<PathBuf>, _on: Option<super::super::drops::On>, _window: Arc<dyn Surface>) {}
        fn copying(&self, _window: Arc<dyn Surface>) {}
    }

    fn link() -> Arc<Link> {
        Link::new(Instant::now(), Arc::new(NoHost)).0
    }

    #[test]
    fn a_long_note_stays_longer() {
        assert_eq!(note_ms("Sound: this computer"), 4500);
        assert_eq!(note_ms(&"é".repeat(100)), 6500);
    }

    #[test]
    fn a_point_maps_to_the_display_and_stays_on_it() {
        let l = link();
        l.ask_size(DisplaySize { w: 1080, h: 2400, dpi: 320 });
        // A window showing it at half size.
        assert_eq!(l.to_display(270.0, 600.0, (540, 1200)), (540, 1200));
        assert_eq!(l.to_display(-5.0, -5.0, (540, 1200)), (0, 0));
        assert_eq!(l.to_display(9999.0, 9999.0, (540, 1200)), (1079, 2399));
    }

    #[test]
    fn a_size_is_asked_once() {
        let (l, rx) = Link::new(Instant::now(), Arc::new(NoHost));
        let want = DisplaySize::for_area(825, 1831, 2.0);
        assert_eq!(want, DisplaySize { w: 824, h: 1830, dpi: 320 });
        l.ask_size(want);
        l.ask_size(want);
        assert_eq!(rx.try_iter().count(), 1);
    }

    /// A window that only remembers what it was told, and the app around it
    /// that hands on each of its events.
    #[derive(Default)]
    struct Window(Mutex<Vec<String>>);

    impl Window {
        fn heard(&self, what: impl Into<String>) {
            self.0.lock().unwrap().push(what.into());
        }

        fn told(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl Surface for Window {
        fn label(&self) -> String {
            "Phone".into()
        }
        fn wanted(&self) -> DisplaySize {
            DisplaySize { w: 100, h: 200, dpi: 160 }
        }
        fn video(&self, flags: u8, pts: u64, _data: Vec<u8>) {
            self.heard(format!("picture {pts} {flags:#x}"));
        }
        fn format(&self, _coded: (u32, u32), _content: (u32, u32)) {}
        fn named(&self, _name: &str) {}
        fn say(&self, text: Option<String>) {
            self.heard(format!("says {text:?}"));
        }
        fn way(&self, _via: &str) {}
        fn note(&self, text: Option<String>, _busy: bool) {
            self.heard(format!("note {text:?}"));
        }
        fn gone(&self) {}
        fn dragging(&self, on: bool) {
            self.heard(format!("dragging {on}"));
        }
        fn dragged(&self, _offer: Option<fetch::Offer>) {}
        fn lost(&self) {
            self.heard("lost");
        }
    }

    struct Around(Mutex<Sender<&'static str>>);

    impl Host for Around {
        fn event(&self, e: Event) {
            let _ = self.0.lock().unwrap().send(match e {
                Event::Live(_) => "live",
                Event::Failed(_) => "failed",
                Event::Lost => "lost",
                Event::Back(_) => "back",
                Event::Closed => "closed",
            });
        }
        fn clip(&self, _why: For) -> Result<Option<Clip>, String> {
            Ok(None)
        }
        fn sound_menu(&self) -> Vec<sound::Item> {
            Vec::new()
        }
        fn pick_sound(&self, _choice: sound::Choice, _window: Arc<dyn Surface>) {}
        fn dropped(&self, _paths: Vec<PathBuf>, _on: Option<super::super::drops::On>, _window: Arc<dyn Surface>) {}
        fn copying(&self, _window: Arc<dyn Surface>) {}
    }

    /// A window's link to the phone's own screen, its events, and what it sends.
    fn screen_link() -> (Arc<Link>, Receiver<&'static str>, Receiver<Vec<u8>>) {
        let (tx, events) = mpsc::channel();
        let (l, sent) = Link::new(Instant::now(), Arc::new(Around(Mutex::new(tx))));
        *l.opened.lock().unwrap() = Some(Shows::Screen);
        (l, events, sent)
    }

    /// A connection: the phone's end, and the window's.
    fn connection() -> (TcpStream, TcpStream) {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let here = TcpStream::connect(door.local_addr().unwrap()).unwrap();
        (door.accept().unwrap().0, here)
    }

    fn picture(pts: u64) -> Vec<u8> {
        let mut p = vec![wire::VIDEO_KEY];
        p.extend_from_slice(&pts.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 1, 0x65]);
        wire::frame(wire::VIDEO, &p)
    }

    fn read(link: &Link, window: &Window, stream: TcpStream, generation: u64) {
        read_loop(link, window, &Shows::Screen, stream, None, Default::default(), generation, None);
    }

    fn way(via: &'static str) -> Route {
        Route { serial: String::new(), socket: String::new(), direct: false, via }
    }

    fn room() -> Want {
        Want::Room(Room { w: 100, h: 200, turned: (200, 100), fps: 60 })
    }

    #[test]
    fn a_connection_that_was_replaced_passes_nothing_on() {
        let (l, _events, _sent) = screen_link();
        let window = Window::default();
        let (mut phone, here) = connection();
        phone.write_all(&[picture(1), picture(2)].concat()).unwrap();
        drop(phone);
        // Another one has the window by the time its last pictures are read.
        l.generation.store(1, Ordering::SeqCst);
        read(&l, &window, here, 0);
        assert!(window.told().is_empty());
    }

    #[test]
    fn of_two_connections_asked_for_the_quicker_one_has_the_window() {
        let (l, _events, _sent) = screen_link();
        // Both asked for while the window had its first.
        assert_eq!(take_over(&l, 0, room(), &way("USB")).unwrap().0, 1);
        assert!(matches!(take_over(&l, 0, room(), &way("Wi-Fi")), Err(Refused::Failed(_))));
        assert_eq!((l.connection(), l.route().via), (1, "USB"));
        // What the window says goes on the one that has it.
        let (_, sent) = take_over(&l, 1, room(), &way("Wi-Fi")).unwrap();
        l.panel(Panel::Notifications);
        assert_eq!((l.route().via, sent.try_iter().count()), ("Wi-Fi", 1));
    }

    /// The phone's encoder gives up while the window shows it: the window says
    /// that it waits, and the next picture, on another connection, brings it back.
    #[test]
    fn a_phone_that_gives_up_showing_its_screen_is_waited_for() {
        let (l, events, _sent) = screen_link();
        let window = Window::default();
        let (mut phone, here) = connection();
        l.came();
        l.shown();
        phone.write_all(&wire::json(&json!({"t": "state", "state": "failed", "message": "The encoder stopped."}))).unwrap();
        phone.write_all(&picture(3)).unwrap();
        // Connected anew at once, as the program does, before the old connection is seen to end.
        l.switching.fetch_add(1, Ordering::SeqCst);
        thread::scope(|s| {
            s.spawn(|| read(&l, &window, here, 0));
            assert_eq!((events.recv(), events.recv()), (Ok("live"), Ok("failed")));
            assert!(l.is_lost());
            take_over(&l, 0, room(), &way("USB")).unwrap();
            l.switching.fetch_sub(1, Ordering::SeqCst);
            drop(phone);
        });
        assert_eq!(window.told().first().map(String::as_str), Some("lost"));
        l.came();
        l.shown();
        assert_eq!(events.try_iter().collect::<Vec<_>>(), ["back"]);
        assert!(!l.is_lost());
    }

    #[test]
    fn a_new_connection_begins_with_what_is_held_or_let_go() {
        let (l, _events, _sent) = screen_link();
        l.send(wire::pointer(1, 300, 800, 0));
        // Held across a move from Wi-Fi to the cable: a drag goes on.
        let (_, sent) = take_over(&l, 0, room(), &way("USB")).unwrap();
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [wire::pointer(1, 300, 800, 0)]);

        // Let go of while that one is dying, and moved on: let go where it was, once it is heard.
        l.send(wire::key(true, 0, keys::code::HOME, 0));
        l.send(wire::key(false, 0, keys::code::HOME, 0));
        l.send(wire::pointer(0, 310, 820, 0));
        l.send(wire::pointer(0, 20, 30, 0));
        let let_go = [wire::pointer(0, 310, 820, 0), wire::key(false, 0, keys::code::HOME, 0)];
        let (_, sent) = take_over(&l, 1, room(), &way("Wi-Fi")).unwrap();
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), let_go);

        // The phone has not answered since: the next one hears it again. Then it has.
        l.hand.lock().unwrap().heard(now_us() - 10_000_000);
        let (_, sent) = take_over(&l, 2, room(), &way("USB")).unwrap();
        assert_eq!(sent.try_iter().count(), 2);
        l.hand.lock().unwrap().heard(now_us() + 1);
        let (_, sent) = take_over(&l, 3, room(), &way("Wi-Fi")).unwrap();
        assert_eq!(sent.try_iter().count(), 0);
    }

    /// A phone's answer to the clock says that it has had what was sent before.
    #[test]
    fn an_answer_says_what_the_phone_has_heard() {
        let (l, _events, _sent) = screen_link();
        l.send(wire::pointer(1, 5, 5, 0));
        l.send(wire::pointer(0, 5, 5, 0));
        let asked = Arc::new(Mutex::new(HashMap::from([(7u64, now_us() + 1)])));
        let (mut phone, here) = connection();
        phone.write_all(&wire::json(&json!({"t": "pong", "n": 7, "at": 1}))).unwrap();
        drop(phone);
        read_loop(&l, &Window::default(), &Shows::Screen, here, None, asked, 0, None);
        assert!(l.hand.lock().unwrap().first_words().is_empty());
    }

    #[test]
    fn while_the_window_waits_for_its_phone_nothing_is_begun_there() {
        let (l, _events, sent) = screen_link();
        l.send(wire::pointer(1, 5, 5, 0));
        l.send(wire::key(true, 0, 29, 0));
        l.silent.store(true, Ordering::SeqCst);
        sent.try_iter().for_each(drop);
        // What was held is let go, and nothing else goes out.
        l.send(wire::pointer(1, 9, 9, 0));
        l.send(wire::pointer(0, 9, 9, 0));
        l.send(wire::key(false, 0, 29, 0));
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [wire::pointer(0, 9, 9, 0), wire::key(false, 0, 29, 0)]);
        l.send(wire::pointer(1, 5, 5, 0));
        l.send(wire::pointer(0, 5, 5, 0));
        l.send(wire::text("a letter"));
        l.send(wire::scroll(5, 5, 0.0, 1.0, 0));
        l.send(wire::gamepad(0, &[0; 13]));
        l.press(keys::code::HOME, 0);
        l.panel(Panel::QuickSettings);
        l.in_front();
        assert!(!l.hand_clipboard_over());
        assert_eq!(sent.try_iter().count(), 0);
        // It answers: what is pressed now counts, the end of what was pressed before does not.
        l.send(wire::key(true, 0, keys::code::HOME, 0));
        l.silent.store(false, Ordering::SeqCst);
        l.send(wire::key(false, 0, keys::code::HOME, 0));
        l.send(wire::pointer(1, 5, 5, 0));
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), [wire::pointer(1, 5, 5, 0)]);
    }

    #[test]
    fn of_a_touch_screens_fingers_only_a_lift_gets_through_while_it_waits() {
        let finger = |id| super::super::game::engine::Finger { id, x: 10, y: 20 };
        let mut hand = Hand::default();
        assert!(hand.passes(&wire::touch(&[finger(0), finger(1)]), false, 1));
        assert!(!hand.passes(&wire::touch(&[finger(0), finger(1)]), true, 2), "moved");
        assert!(!hand.passes(&wire::touch(&[finger(2)]), true, 2), "another one");
        assert!(hand.passes(&wire::touch(&[finger(1)]), true, 3));
        assert!(hand.passes(&wire::touch(&[]), true, 4));
        assert!(!hand.passes(&wire::touch(&[finger(0)]), true, 5));
    }

    /// What a controller holds is told again by the number `generation` gives:
    /// another one after a silence, and after a lost connection's return.
    #[test]
    fn a_phone_that_hears_the_window_again_is_told_what_is_held() {
        let (l, _events, _sent) = screen_link();
        let window = Window::default();
        l.came();
        l.shown();
        let before = l.generation();
        l.silent.store(true, Ordering::SeqCst);
        let (mut phone, here) = connection();
        phone.write_all(&picture(1)).unwrap();
        thread::scope(|s| {
            s.spawn(|| read(&l, &window, here, 0));
            while l.waits() {
                thread::yield_now();
            }
            // The number is another one by the time it is seen to answer, or right after.
            while l.generation() == before {
                thread::yield_now();
            }
            l.went();
            take_over(&l, 0, room(), &way("Wi-Fi")).unwrap();
            drop(phone);
        });
        // What is sent on the new connection before its first picture goes nowhere either.
        let sent_while_away = l.generation();
        assert!(l.waits());
        l.came();
        l.shown();
        assert!(!l.waits() && l.generation() > sent_while_away);
        assert_eq!(l.connection(), 1);
    }

    /// A window whose computer decodes too slowly answers for each picture once it is decoded.
    #[test]
    fn a_slow_window_answers_for_a_picture_when_it_is_decoded() {
        let (l, _events, sent) = screen_link();
        let window = Window::default();
        let (tx, answers) = mpsc::channel();
        let (mut phone, here) = connection();
        phone.write_all(&picture(1)).unwrap();
        thread::scope(|s| {
            s.spawn(|| read_loop(&l, &window, &Shows::Screen, here, Some(tx), Default::default(), 0, None));
            assert_eq!(answers.recv(), Ok(wire::ack()));
            l.falls_behind();
            l.falls_behind();
            phone.write_all(&picture(2)).unwrap();
            drop(phone);
        });
        assert_eq!(window.told()[..2], ["picture 1 0x1", "picture 2 0x81"]);
        assert_eq!(answers.try_iter().count(), 0, "the window has not decoded it yet");
        l.decoded();
        let sent: Vec<_> = sent.try_iter().collect();
        assert_eq!((said(&sent[0])["direct"].as_bool(), &sent[1]), (Some(false), &wire::ack()));
        assert_eq!(sent.len(), 2, "said once");
    }

    #[test]
    fn the_last_connections_pictures_are_no_return() {
        let l = link();
        l.came();
        l.shown();
        assert!(l.is_live() && !l.is_lost());
        l.went();
        // One that was being drawn as it went.
        l.shown();
        assert!(l.is_lost());
        l.came();
        assert!(l.is_lost(), "it has come, and nobody has seen it yet");
        l.shown();
        assert!(!l.is_lost());
        l.shown();
        assert!(!l.is_lost());
    }

    fn said(message: &[u8]) -> Value {
        serde_json::from_slice(&message[5..]).unwrap()
    }

    #[test]
    fn a_point_in_the_phones_screen_is_in_that_screens_own_pixels() {
        let l = link();
        l.ask_room(Room { w: 374, h: 832, turned: (832, 374), fps: 60 });
        *l.screen.lock().unwrap() = Screen::parse(&json!({"w": 1080, "h": 2400, "rot": 0, "dpi": 420}));
        // The first and the last pixel of a picture this size are at the screen's edges, where its own gestures begin.
        assert_eq!(l.to_display(0.0, 0.0, (374, 832)), (0, 0));
        assert_eq!(l.to_display(373.0, 831.0, (374, 832)), (1077, 2397));
        assert_eq!(l.to_display(374.0, 832.0, (374, 832)), (1079, 2399));
        // Turned on its side, in a window that turned with it.
        *l.screen.lock().unwrap() = Screen::parse(&json!({"w": 2400, "h": 1080, "rot": 1, "dpi": 420}));
        assert_eq!(l.to_display(416.0, 187.0, (832, 374)), (1200, 540));
        assert_eq!(Screen::parse(&json!({"w": 0, "h": 2400})), None);
    }

    #[test]
    fn the_phone_says_which_app_is_in_front_or_that_none_is() {
        let front = |pkg: &str, label: &str| App::in_front(&json!({"t": "front", "pkg": pkg, "label": label}));
        assert_eq!(front("org.game", "A game"), Some(App { pkg: "org.game".into(), label: "A game".into() }));
        assert_eq!(front("", ""), None, "the home screen, the lock screen");
        // Its name could not be read: the package stands for it.
        assert_eq!(front("org.game", "").unwrap().label, "org.game");
        assert_eq!(App::in_front(&json!({"t": "front"})), None);
    }

    #[test]
    fn a_still_of_the_phones_screen_is_its_next_whole_picture_and_nothing_is_kept_for_it() {
        let (l, rx) = Link::new(Instant::now(), Arc::new(NoHost));
        *l.opened.lock().unwrap() = Some(Shows::Screen);
        *l.content.lock().unwrap() = (324, 720);
        l.tap(wire::VIDEO_CONFIG, b"config", false);
        l.tap(wire::VIDEO_KEY, b"an old one", false);
        let asked = l.ask_still();
        // Not a key frame: a screen on which nothing moves would never have one.
        assert_eq!(rx.try_iter().map(|m| said(&m)["t"].clone()).collect::<Vec<_>>(), [json!("still")]);
        l.tap(0, b"one that needs the old one", false);
        l.tap(wire::VIDEO_KEY, b"the whole screen", false);
        let still = l.still_from(asked, Duration::ZERO).unwrap();
        assert_eq!(still, Still { shows: (324, 720), config: b"config".to_vec(), frames: vec![b"the whole screen".to_vec()] });
        assert!(l.last_still.lock().unwrap().is_none());
        assert!(l.still_from(l.ask_still(), Duration::ZERO).is_err(), "none came");
    }

    #[test]
    fn a_window_of_the_phones_screen_says_its_room_and_no_display() {
        let (l, rx) = Link::new(Instant::now(), Arc::new(NoHost));
        let room = Room { w: 374, h: 832, turned: (832, 374), fps: 120 };
        let ask = |reopen| ask_for(&l, &Shows::Screen, Want::Room(room), true, reopen);
        let (open, attach) = (ask(true), ask(false));
        assert_eq!((&open["t"], &open["screen"], &open["w"], &open["h"]), (&json!("open"), &json!(true), &json!(374), &json!(832)));
        assert_eq!((&open["tw"], &open["th"], &open["fps"], &open["key"]), (&json!(832), &json!(374), &json!(120), &json!(l.key())));
        // It names no app, and before the phone's first word nothing is known of how it is held.
        assert!(open.get("pkg").is_none() && open.get("dpi").is_none() && open.get("rot").is_none());
        assert_eq!((&attach["t"], &attach["w"], &attach["direct"]), (&json!("attach"), &json!(374), &json!(true)));
        assert!(attach.get("screen").is_none());
        // A new room is said once, with how the phone was held when it was measured.
        *l.screen.lock().unwrap() = Some(Screen { w: 2400, h: 1080, rot: 3, dpi: 420 });
        l.ask_room(room);
        l.ask_room(room);
        let told: Vec<_> = rx.try_iter().collect();
        assert_eq!(told.len(), 1);
        assert_eq!((&said(&told[0])["t"], &said(&told[0])["rot"]), (&json!("resize"), &json!(3)));
    }

    #[test]
    fn several_fingers_move_past_the_moves_that_piled_up_but_not_past_one_that_comes_or_goes() {
        let at = |fingers: &[(u8, u16)]| {
            wire::touch(&fingers.iter().map(|&(id, x)| super::super::game::engine::Finger { id, x, y: 5 }).collect::<Vec<_>>())
        };
        let mut m = Moves::default();
        assert!(!m.overtaken(&at(&[(0, 10)]), &at(&[(0, 20)])));
        m.sent(&at(&[(0, 10)]));
        assert!(m.overtaken(&at(&[(0, 20)]), &at(&[(0, 30)])));
        // A second finger: where the first was then, and where the second came down, are both said.
        assert!(!m.overtaken(&at(&[(0, 30)]), &at(&[(0, 30), (1, 90)])));
        assert!(!m.overtaken(&at(&[(0, 30), (1, 90)]), &at(&[(0, 30), (1, 80)])));
        m.sent(&at(&[(0, 30), (1, 90)]));
        assert!(m.overtaken(&at(&[(0, 30), (1, 80)]), &at(&[(0, 40), (1, 70)])));
        assert!(!m.overtaken(&at(&[(0, 40), (1, 70)]), &at(&[(1, 70)])));
        // None are down any more, and that is said once at least.
        assert!(!m.overtaken(&at(&[]), &at(&[(0, 10)])));
        // The mouse's finger is another matter.
        assert!(!m.overtaken(&at(&[(0, 30), (1, 80)]), &wire::pointer(1, 30, 30, 0)));
    }

    #[test]
    fn a_finger_moves_past_the_moves_that_piled_up_but_not_past_a_press() {
        let mut m = Moves::default();
        let (press, on, further, up) =
            (wire::pointer(1, 10, 10, 0), wire::pointer(1, 20, 20, 0), wire::pointer(1, 30, 30, 0), wire::pointer(0, 30, 30, 0));
        // Where the finger went down is said, however far it has moved since.
        assert!(!m.overtaken(&press, &on));
        m.sent(&press);
        assert!(m.overtaken(&on, &further));
        // Where it was last is said before it is let go there, and Ctrl before what is done with it.
        assert!(!m.overtaken(&further, &up));
        assert!(!m.overtaken(&further, &wire::pointer(1, 40, 40, 0x1000)));
        assert!(!m.overtaken(&further, &wire::key(true, 0, 4, 0)));
        m.sent(&up);
        // A second press at once after the first one's end.
        assert!(!m.overtaken(&press, &on));
    }

    /// One dp to the point, but for a wide window a little short of a
    /// tablet's height, which is made a tablet's size by a density no lower
    /// than the desktop's Small.
    #[test]
    fn a_wide_window_short_of_a_tablet_leans_to_one() {
        // A phone's shape stays a phone, at one dp to the point, at any scale.
        let phone = DisplaySize::for_app(412, 915, 1.0);
        assert_eq!((phone.dpi, phone.tablet()), (160, false));
        assert_eq!(DisplaySize::for_app(824, 1830, 2.0).dpi, 320);
        // Tall enough already: one dp to the point.
        let tab = DisplaySize::for_app(1280, 800, 1.0);
        assert_eq!((tab.dpi, tab.tablet()), (160, true));
        // Maximised on a 1080p laptop at 175 %: 1097 × 537 points.
        let laptop = DisplaySize::for_app(1920, 940, 1.75);
        assert_eq!(laptop.dpi, 250);
        assert!(laptop.tablet());
        assert!(laptop.dpi as f64 >= density(1.75) as f64 * SMALLEST);
        // The lean stops at the desktop's Small, 525 points tall (displays are even: 526 and 524).
        assert!(DisplaySize::for_app(1000, 526, 1.0).tablet());
        let short = DisplaySize::for_app(1000, 524, 1.0);
        assert_eq!((short.dpi, short.tablet()), (160, false));
        // Taller than wide is a phone until it is 600 points wide.
        assert_eq!(DisplaySize::for_app(560, 900, 1.0).dpi, 160);
        assert!(DisplaySize::for_app(600, 900, 1.0).tablet());
        // A Linux window's display is never leant.
        assert_eq!(DisplaySize::for_area(1920, 940, 1.75).dpi, density(1.75));
        // Windows at a custom 104 dpi, 568 pixels tall: 151 would be 600 dp,
        // under 0.875 of 173. Not leant (it was, 12.7 % smaller, before the
        // check was made on the dpi rounded down).
        assert_eq!(DisplaySize::for_app(1100, 568, 104.0 / 96.0).dpi, 173);
    }

    /// The bound holds to the dpi, at every Windows scale from 100 % to 300 %
    /// in steps of one dpi and every even height: a window leant is a tablet's
    /// size, never denser than [`SMALLEST`] of its own, and only a wide one.
    #[test]
    fn a_lean_is_never_more_than_an_eighth() {
        for dpi in 96..=288u32 {
            let scale = dpi as f32 / 96.0;
            let natural = density(scale);
            for h in (200..2400u32).step_by(2) {
                for w in [h * 2, h + 2, h] {
                    let d = DisplaySize::for_app(w, h, scale);
                    if d.dpi != natural {
                        assert!(w > h, "{w}×{h} at {dpi} leant");
                        assert!(d.dpi as f64 >= natural as f64 * SMALLEST, "{w}×{h} at {dpi}: {} of {natural}", d.dpi);
                        assert!(d.tablet(), "{w}×{h} at {dpi}: leant to {} and still not a tablet's size", d.dpi);
                    }
                }
            }
        }
    }

    #[test]
    fn the_phones_first_word_says_whether_it_took_the_window() {
        let word = |v: Value| wire::Msg { kind: wire::JSON, data: v.to_string().into_bytes() };
        assert_eq!(answer_of(&word(json!({"t": "attached", "display": 7}))), Ok(()));
        assert_eq!(answer_of(&word(json!({"t": "display", "id": 7}))), Ok(()));
        assert_eq!(answer_of(&word(json!({"t": "state", "state": "closed"}))), Err(Refused::Gone));
        assert_eq!(answer_of(&word(json!({"t": "state", "state": "unknown"}))), Err(Refused::Unknown));
        assert_eq!(
            answer_of(&word(json!({"t": "state", "state": "failed", "message": "no"}))),
            Err(Refused::Failed("no".into()))
        );
        // A picture first is a window taken back too.
        assert_eq!(answer_of(&wire::Msg { kind: wire::VIDEO, data: vec![0; 9] }), Ok(()));
    }

    #[test]
    fn a_window_asks_for_its_app_by_its_key() {
        let net = NetSpec {
            serial: "s".into(),
            socket: "k".into(),
            pkg: "com.android.settings".into(),
            activity: None,
            linux: None,
            direct: true,
            via: "USB",
            notif: None,
        };
        let open = open_message(&net, DisplaySize { w: 400, h: 800, dpi: 320 }, false, "abc");
        assert_eq!((open["t"].as_str(), open["key"].as_str(), open["direct"].as_bool()), (Some("open"), Some("abc"), Some(false)));
        assert!(open.get("linux").is_none());
        assert!(open.get("notif").is_none());
        // Two windows are never the same window to the phone.
        assert_ne!(link().key, link().key);
    }

    #[test]
    fn a_window_opened_from_a_notification_opens_at_it() {
        let net = NetSpec {
            serial: "s".into(),
            socket: "k".into(),
            pkg: "com.google.android.apps.messaging".into(),
            activity: None,
            linux: None,
            direct: true,
            via: "USB",
            notif: Some("0|com.google.android.apps.messaging|2|tag|10145".into()),
        };
        let open = open_message(&net, DisplaySize { w: 400, h: 800, dpi: 320 }, true, "abc");
        assert_eq!(open["notif"].as_str(), Some("0|com.google.android.apps.messaging|2|tag|10145"));
    }

    #[test]
    fn the_way_comes_before_the_phones_name() {
        assert_eq!(way_line("Galaxy S25 Ultra", "Wi\u{2011}Fi"), "Wi\u{2011}Fi · Galaxy S25 Ultra");
        assert_eq!(way_line("", "USB"), "USB");
    }

    #[test]
    fn a_frames_age_needs_the_phones_clock() {
        let l = link();
        assert_eq!(l.age_ms_at(1_000, 5_000), None);
        // The phone's clock is 1 s ahead of this one.
        l.clock_offset_us.store(1_000_000, Ordering::SeqCst);
        assert_eq!(l.age_ms_at(1_000_000 + 4_000 - 12_500, 4_000), Some(12.5));
        // A frame from the future, or from long ago, is a clock that slipped.
        assert_eq!(l.age_ms_at(1_000_000 + 9_000, 4_000), None);
    }

    /// The app goes back to the phone as its window closes, unless the window
    /// asked for it to close there too; once, and not when the phone said.
    #[test]
    fn a_closing_window_says_what_becomes_of_its_app() {
        let said = |end: bool, tell_phone: bool| {
            let (l, rx) = Link::new(Instant::now(), Arc::new(NoHost));
            if end {
                l.end_app();
            }
            assert!(l.close(tell_phone));
            assert!(!l.close(tell_phone), "a window closes once");
            rx.try_iter()
                .map(|bytes| {
                    let m = wire::read(&mut &bytes[..]).unwrap().unwrap();
                    serde_json::from_slice::<Value>(&m.data).unwrap()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(said(false, true), [json!({"t": "close", "app": "phone"})]);
        assert_eq!(said(true, true), [json!({"t": "close", "app": "close"})]);
        // The phone said the app went: there is nothing to tell it.
        assert!(said(true, false).is_empty());
    }
}
