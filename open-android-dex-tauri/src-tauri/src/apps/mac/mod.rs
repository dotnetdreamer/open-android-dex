//! One phone app in a window of its own on a Mac (doc/apps-on-pc.md, "The
//! window" and "On a Mac").
//!
//! An AppKit window, not a webview, with its own link to the phone (link.rs).
//! Its picture is an AVSampleBufferDisplayLayer handed the phone's H.264 as it
//! arrives (video.rs): macOS decodes it on its media engine and composites the
//! decoded frames as they are, so this process neither decodes, copies nor
//! draws. The link's reader feeds the layer from its own thread; AppKit's
//! main thread, which is busy while a window is dragged or resized, is never
//! in the way of a frame.
//!
//! The window's view takes the mouse, the trackpad's scrolling and the
//! keyboard — text through AppKit's own input, so dead keys and input methods
//! type what they type (keys.rs, `mac`). Its title bar is macOS's, with a Back
//! button beside the window's buttons, since an Android app needs one and a
//! Mac keyboard has none; ⌘[ is Back too, as in Safari, and so is a mouse's
//! side button. Beside Back is More (☰), the window's own menu: a phone's or
//! a tablet's size for the app — the window made that shape (shape.rs) — and
//! full screen. At the bar's other end, a speaker: where the phone's sound plays
//! (sound.rs), as a menu, Mute at its top — the speaker is crossed out while it
//! is on. A Mac pins apps to the Dock, not windows, so the
//! windows are this app's, listed under its Dock icon and in its Window menu.
//! Files dropped on one from Finder go to the phone (drops.rs), and a note
//! in a strip under the title bar says how it went, as on Windows.
//!
//! A drag the app lets go of goes the other way: when the pointer leaves the
//! window with one held, the phone drops it on the launcher's pixel and says
//! what it carried (doc/apps-on-pc.md, "Dragging out"), and this Mac's own
//! drag takes it on from there — files promised to whatever they are dropped
//! on, as Photos' are, and written there as they come from the phone.
//!
//! Full screen is macOS's own, in a space of its own — whichever way it is
//! asked for: More, the green button, ⌃⌘F — but with the menu bar kept away,
//! and with it the title bar that would come down from the top. A small bar
//! of the window's own comes down instead when the pointer touches the top of
//! the screen, in the middle, as Remote Desktop's does on Windows; while it is
//! up, a little tab with an arrow there says where it is. Esc leaves.
//!
//! A window can show the phone's own screen instead of an app
//! (doc/phone-screen.md). It is this same window; what differs is in screen.rs.
//!
//! Everything AppKit is touched on the main thread, through the main dispatch
//! queue (which runs during a window's drag and resize as well).

pub mod pads;
mod screen;
mod video;

pub use screen::open as open_screen;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSApplication, NSApplicationPresentationOptions,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSControlStateValueOn, NSCursor, NSDragOperation,
    NSDraggingContext, NSDraggingDestination, NSDraggingInfo, NSDraggingItem, NSDraggingSession, NSDraggingSource,
    NSEvent, NSEventModifierFlags, NSFilePromiseProvider, NSFilePromiseProviderDelegate, NSFont, NSFontWeightMedium,
    NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSLayoutAttribute, NSLineBreakMode, NSMenu,
    NSMenuItem, NSPasteboardTypeFileURL, NSPasteboardWriting, NSResponder, NSScreen, NSTextAlignment, NSTextField,
    NSTextInputClient,
    NSTitlebarAccessoryViewController, NSTrackingArea, NSTrackingAreaOptions, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowCollectionBehavior,
    NSWindowDelegate, NSWindowStyleMask, NSWindowTabbingMode, NSWorkspace,
};
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_foundation::{
    ns_string, NSArray, NSAttributedString, NSAttributedStringKey, NSData, NSError, NSInteger, NSNotFound,
    NSNotification, NSOperationQueue, NSPoint, NSQualityOfService, NSRange, NSRangePointer, NSRect, NSSize, NSString,
    NSUInteger, NSURL,
};
use objc2_quartz_core::{CALayer, CATransaction};
use serde_json::json;

use super::drops;
use super::fetch::{self, Offer, Taking};
use super::gamepad;
use super::game::{self, engine::Event as GameEvent, engine::Input as GameInput, engine::MouseButton, engine::WheelWay};
use super::keys::{self, mac as mk};
use super::link::{self, DisplaySize, Event, Host, Launcher, Link, NetSpec, Panel, Refused, Room, Route, Screen, Spec, Surface};
use super::place::At;
use super::shape;
use super::sound;
use super::underway::{self, Underway};
use super::wire;
use video::{Fed, Feed};

/// The title bar's height a window is fitted to its screen with, in points:
/// macOS 26's (doc/sharp-desktop.md, "The fit").
const TITLE_BAR: f64 = 32.0;
/// A note's room in its strip: above and below its lines, and at their sides.
const NOTE_PAD_Y: f64 = 6.0;
const NOTE_PAD_X: f64 = 12.0;

/// A window, from outside: what the app holds, from any thread.
pub struct Window {
    pub id: u64,
    pub pkg: String,
    pub label: String,
    pub linux: Option<i32>,
    shared: Arc<Shared>,
}

impl Window {
    /// Bring it to the front, back from the Dock if it was minimised.
    pub fn focus(&self) {
        with_window(self.id, |w, _| {
            if w.isMiniaturized() {
                w.deminiaturize(None);
            }
            w.makeKeyAndOrderFront(None);
            activate(w.mtm());
        });
    }

    /// Close it, as its ✕ does: the app goes back to the phone.
    pub fn close(&self) {
        with_window(self.id, |w, _| w.performClose(None));
    }

    /// More's "Use phone as game controller" (apps/controller.rs), as its menu item does it: the debug hook's.
    #[cfg(debug_assertions)]
    pub fn use_phone_controller(&self) {
        self.shared.link.host().controller(self.shared.clone());
    }

    /// Zoomed if it is not, back if it is: a gesture on the phone's touchpad.
    pub fn toggle_maximized(&self) {
        with_window(self.id, |w, _| w.zoom(None));
    }

    /// The phone says what it shows is gone (a Linux window closed): the window goes too.
    pub fn gone(&self) {
        self.shared.gone();
    }

    /// A new title: a Linux window's, as its app changes it.
    pub fn set_title(&self, title: &str) {
        self.shared.named(title);
    }

    /// The adb serial its connection goes by now.
    pub fn serial(&self) -> String {
        self.shared.link.route().serial
    }

    /// What the phone's server calls it: a notification of its app opens in it by this.
    pub fn key(&self) -> String {
        self.shared.link.key().to_string()
    }

    /// It is the window the person is using: the key window, this app active.
    pub fn is_front(&self) -> bool {
        self.shared.front.load(Ordering::SeqCst)
    }

    /// The way it reaches its phone now: the serial, the server, USB or Wi‑Fi.
    pub fn route(&self) -> Route {
        self.shared.link.route()
    }

    /// Its connection made again over `route` (link::reconnect).
    pub fn reconnect(&self, route: Route, reopen: bool) -> Result<(), Refused> {
        link::reconnect(&self.shared.link, route, reopen)
    }

    /// Its app handed back to the phone over `route`, for a window closed while its connection was gone.
    /// False if the phone could not be told that way (link::hand_back).
    pub fn hand_back(&self, route: &Route) -> bool {
        link::hand_back(&self.shared.link, route)
    }

    /// A short note in the strip under its title bar (Surface::note).
    pub fn note(&self, text: Option<String>, busy: bool) {
        self.shared.note(text, busy);
    }

    /// Its phone's Mute on or off (sound.rs): the speakers crossed out, or not.
    pub fn show_muted(&self, on: bool) {
        with_window(self.id, move |_, v| v.show_muted(on));
    }

    /// A line over its picture, which is dimmed under it; None takes it away.
    pub fn say(&self, text: Option<String>) {
        Surface::say(&*self.shared, text);
    }

    /// A message on its connection to the phone (a game controller's state).
    pub fn send(&self, bytes: Vec<u8>) {
        self.shared.link.send(bytes);
    }

    /// Which of its connections that goes on (link::Link::generation).
    pub fn generation(&self) -> u64 {
        self.shared.link.generation()
    }

    /// Its game controls, an Android app's window's.
    pub fn game(&self) -> Option<Arc<game::Session>> {
        self.shared.game.clone()
    }

    /// Where the picture of the phone's own screen is on this Mac's, in points
    /// from the top left of the first one: for the next window to open there.
    /// None while it is minimised, zoomed or full screen, and in an app's window.
    #[allow(dead_code)]
    pub fn place(&self) -> Option<At> {
        screen::place_of(self.id)
    }

    /// Wake the phone, if it sleeps.
    #[allow(dead_code)]
    pub fn wake(&self) {
        self.shared.link.wake();
    }
}

/// This thread goes before whatever else this Mac is busy with: the link's own
/// say so, which bring the phone's screen and take the hand on it there.
pub fn urgent() {
    unsafe extern "C" {
        /// libSystem's (pthread/qos.h).
        fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
    }
    const USER_INTERACTIVE: u32 = 0x21;
    unsafe { pthread_set_qos_class_self_np(USER_INTERACTIVE, 0) };
}

/// The scale of the screen the pointer is on — the one a click just opened something from.
pub fn screen_scale() -> f32 {
    dispatch2::run_on_main(|mtm| screen_under_pointer(mtm).map_or(2.0, |s| s.backingScaleFactor())) as f32
}

/// State the window's main-thread side and the link's threads share.
struct Shared {
    link: Arc<Link>,
    id: u64,
    label: Mutex<String>,
    /// The picture's size in pixels: the view's, at its screen's scale.
    area: Mutex<(u32, u32)>,
    /// Pixels per point, ×1000.
    scale_milli: AtomicU32,
    feed: Mutex<Feed>,
    /// The picture as the phone codes it, and the part of that which is the
    /// app (top left): the rest is the encoder's padding, laid off-window.
    picture: Mutex<((u32, u32), (u32, u32))>,
    /// A Linux window: its ✕ asks the app, and the window goes when the X window does.
    linux: bool,
    /// When the ✕ last asked a Linux app to close its window; a second ✕ soon after closes it here.
    asked_close: Mutex<Option<Instant>>,
    /// When the window last changed size: the phone is asked once it holds still.
    resized_at: Mutex<Instant>,
    stats: Mutex<Stats>,
    /// The phone's name, which the subtitle begins with.
    device: String,
    /// Counts the notes, so a note's fading never takes the next one with it.
    note_seq: Arc<AtomicU64>,
    /// The key window: the one in front, what the keyboard types into. A
    /// window resigns it when this app stops being the active one, too.
    front: AtomicBool,
    /// Its game controls (apps/game): an Android app's, or those of whichever
    /// app is in front on the phone's own screen.
    game: Option<Arc<game::Session>>,
    /// In a window of the phone's own screen: the room there is for its
    /// picture, as the main thread last reckoned it (screen.rs). None in an app's.
    room: Option<Mutex<Room>>,
    /// There, too: the phone was turned, and no picture has come since (screen.rs).
    turned: AtomicBool,
}

/// How the picture has been doing, for the log every ten seconds.
struct Stats {
    since: Instant,
    frames: u64,
    /// How old each frame was when macOS was handed it, ms.
    ages: Vec<f64>,
}

impl Shared {
    fn new(
        link: Arc<Link>,
        id: u64,
        label: &str,
        device: &str,
        linux: bool,
        game: Option<Arc<game::Session>>,
        room: Option<Mutex<Room>>,
    ) -> Shared {
        Shared {
            link,
            id,
            label: Mutex::new(label.to_string()),
            area: Mutex::new((0, 0)),
            scale_milli: AtomicU32::new(2000),
            feed: Mutex::new(Feed::new()),
            picture: Mutex::new(((0, 0), (0, 0))),
            linux,
            asked_close: Mutex::new(None),
            resized_at: Mutex::new(Instant::now()),
            stats: Mutex::new(Stats { since: Instant::now(), frames: 0, ages: Vec::new() }),
            device: device.to_string(),
            note_seq: Arc::new(AtomicU64::new(0)),
            front: AtomicBool::new(false),
            game,
            room,
            turned: AtomicBool::new(false),
        }
    }

    fn scale(&self) -> f64 {
        self.scale_milli.load(Ordering::SeqCst) as f64 / 1000.0
    }

    fn ask_size(&self) {
        match &self.room {
            None => self.link.ask_size(Surface::wanted(self)),
            // Until its first picture the link itself tells the phone what room there is, as it opens and with each new size.
            Some(_) if self.link.is_live() => self.link.ask_room(Surface::room(self)),
            Some(_) => {}
        }
    }

    fn shown(&self, pts: u64) {
        // The first picture, or in a window of the phone's screen the first
        // since the phone was lost: none that was still under way as it went.
        let waiting = !self.link.is_live() || (self.room.is_some() && self.link.is_lost());
        self.link.shown();
        if waiting && !self.link.is_lost() {
            with_window(self.id, |_, v| v.phone_is_back());
        }
        if self.turned.swap(false, Ordering::SeqCst) {
            with_window(self.id, |_, v| v.last_goes());
        }
        let mut s = self.stats.lock().unwrap();
        s.frames += 1;
        if let Some(age) = self.link.age_ms(pts) {
            s.ages.push(age);
        }
        if s.since.elapsed() >= Duration::from_secs(10) {
            let (median, p95) = link::percentiles(&mut s.ages);
            let ms = |v: Option<f64>| v.map(|m| format!("{m:.1} ms")).unwrap_or_else(|| "?".into());
            log::info!(
                "apps: {}: {} frames in {:.0}s, each handed to macOS {} after the phone composed it (p95 {})",
                self.label.lock().unwrap(),
                s.frames,
                s.since.elapsed().as_secs_f32(),
                ms(median),
                ms(p95),
            );
            *s = Stats { since: Instant::now(), frames: 0, ages: Vec::new() };
        }
    }
}

/// What the link to the phone needs of the window, from the link's threads.
impl Surface for Shared {
    fn label(&self) -> String {
        self.label.lock().unwrap().clone()
    }

    /// For an Android app, at the density that makes a wide window a tablet's size.
    fn wanted(&self) -> DisplaySize {
        let (w, h) = *self.area.lock().unwrap();
        if self.linux {
            DisplaySize::for_area(w, h, self.scale() as f32)
        } else {
            DisplaySize::for_app(w, h, self.scale() as f32)
        }
    }

    fn video(&self, flags: u8, pts: u64, data: Vec<u8>) {
        let fed = self.feed.lock().unwrap().push(flags, &data);
        match fed {
            Ok(Fed::Shown) => self.shown(pts),
            Ok(Fed::Nothing) => {}
            Ok(Fed::WantsKeyFrame) => self.link.ask_key_frame(),
            Err(e) => {
                log::warn!("apps: {}: {e}", self.label.lock().unwrap());
                if !self.link.is_live() {
                    let what = if self.room.is_some() { "your phone's screen" } else { "the app's picture" };
                    self.say(Some(format!("This Mac could not show {what}.")));
                }
            }
        }
    }

    fn format(&self, coded: (u32, u32), content: (u32, u32)) {
        if self.room.is_some() {
            return self.make_ready(coded, content);
        }
        *self.picture.lock().unwrap() = (coded, content);
        with_window(self.id, |_, v| v.lay_out_picture());
    }

    fn named(&self, name: &str) {
        if name.is_empty() {
            return;
        }
        {
            let mut label = self.label.lock().unwrap();
            if *label == name {
                return;
            }
            *label = name.to_string();
        }
        // In a window of the phone's own screen the name is the phone's, not its game's.
        if let Some(g) = self.game.as_ref().filter(|_| self.room.is_none()) {
            g.named(name);
        }
        let name = name.to_string();
        with_window(self.id, move |w, v| {
            let name = NSString::from_str(&name);
            w.setTitle(&name);
            if let Some(bar) = v.ivars().bar.borrow().as_ref() {
                bar.title.setStringValue(&name);
            }
        });
    }

    fn say(&self, text: Option<String>) {
        with_window(self.id, move |_, v| v.say(text.as_deref()));
    }

    /// In a strip of its own under the title bar, as on Windows: the subtitle
    /// has room for a word or two in a window the shape of a phone.
    fn note(&self, text: Option<String>, busy: bool) {
        let seq = self.note_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let id = self.id;
        let stays = Duration::from_millis(link::note_ms(text.as_deref().unwrap_or_default()).into());
        with_window(id, move |_, v| v.show_note(text.as_deref()));
        if busy {
            return;
        }
        let latest = self.note_seq.clone();
        if let Ok(when) = DispatchTime::try_from(stays) {
            let _ = DispatchQueue::main().after(when, move || {
                if latest.load(Ordering::SeqCst) == seq {
                    with_window(id, |_, v| v.show_note(None));
                }
            });
        }
    }

    /// A new way to the phone, in the subtitle: "Wi‑Fi · Galaxy S25".
    fn way(&self, via: &str) {
        let text = link::way_line(&self.device, via);
        with_window(self.id, move |w, _| w.setSubtitle(&NSString::from_str(&text)));
    }

    fn gone(&self) {
        with_window(self.id, |w, v| {
            v.ivars().gone.set(true);
            w.close();
        });
    }

    fn dragging(&self, on: bool) {
        with_window(self.id, move |_, v| v.ivars().phone_drag.set(on));
    }

    fn dragged(&self, offer: Option<Offer>) {
        with_window(self.id, move |_, v| v.carry_out(offer));
    }

    fn screen(&self, screen: Screen) {
        with_window(self.id, move |_, v| v.phone_is(screen.shape()));
        // Turned, its game has its other set of controls, or none (apps/game).
        if let Some(g) = &self.game {
            g.follow();
        }
    }

    fn front(&self, app: Option<link::App>) {
        if let Some(g) = &self.game {
            g.in_front(app);
        }
    }

    fn room(&self) -> Room {
        self.room.as_ref().map(|r| *r.lock().unwrap()).unwrap_or_default()
    }

    /// The phone's own screen: its last picture stays, dimmed, under a line that says so, until the next
    /// one comes ([`shown`](Shared::shown)). Over an app the app around the window has a note for it.
    fn lost(&self) {
        with_window(self.id, |_, v| {
            v.no_drag_of_the_phones();
            v.phone_is_away();
        });
    }

    /// Unless its connection went as well: then a picture on the next one takes the line away (shown).
    fn heard(&self) {
        if self.link.is_live() && !self.link.is_lost() {
            with_window(self.id, |_, v| v.phone_is_back());
        }
    }

    fn dark(&self, on: bool, can: bool) {
        with_window(self.id, move |_, v| v.panel_is(on, can));
    }

    fn launcher(&self, state: Launcher) {
        with_window(self.id, move |_, v| v.launcher_is(state));
    }
}

/// What the window's game controls ask of it (apps/game), from their own threads.
impl game::Shell for Shared {
    fn capture(&self, on: bool) {
        with_window(self.id, move |_, v| v.capture(on));
    }

    fn game_note(&self, text: Option<String>, busy: bool) {
        Surface::note(self, text, busy);
    }

    fn bring_forward(&self) {
        with_window(self.id, |w, _| {
            if w.isMiniaturized() {
                w.deminiaturize(None);
            }
            w.makeKeyAndOrderFront(None);
            activate(w.mtm());
        });
    }

    /// The app's part of the picture (the clip), and its screen, from the main
    /// screen's top left in points: AppKit counts up from the bottom.
    fn picture_frame(&self) -> Option<game::Frame> {
        let id = self.id;
        dispatch2::run_on_main(move |mtm| {
            let (w, v) = parts(id)?;
            let in_window = v.convertRect_toView(v.ivars().clip.frame(), None);
            let r = w.convertRectToScreen(in_window);
            let top = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
            let s = w.screen().map(|s| s.visibleFrame())?;
            Some(game::Frame {
                x: r.origin.x,
                y: top - (r.origin.y + r.size.height),
                w: r.size.width,
                h: r.size.height,
                screen: (s.origin.x, top - (s.origin.y + s.size.height), s.size.width, s.size.height),
                scale: 1.0,
            })
        })
    }
}

// ── the main thread's ──

/// A window's AppKit objects, held on the main thread while it is open.
struct Parts {
    window: Retained<NSWindow>,
    view: Retained<AppView>,
}

thread_local! {
    /// The open windows by id. Only ever touched on the main thread.
    static OPEN: RefCell<HashMap<u64, Parts>> = RefCell::new(HashMap::new());
}

/// Run `f` on the main thread with window `id`'s window and view, if it is still open.
fn with_window(id: u64, f: impl FnOnce(&NSWindow, &AppView) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        // Out of the table before `f` runs: closing the window takes it out.
        let parts = OPEN.with(|o| o.borrow().get(&id).map(|p| (p.window.clone(), p.view.clone())));
        if let Some((w, v)) = parts {
            f(&w, &v);
        }
    });
}

/// Let go of window `id`, closed, once AppKit is done closing it. One that
/// closes from outside while its menu is open or a drag out of it under way is
/// kept until that is over: AppKit, and what called it, go on with the view then.
fn forget(id: u64) {
    DispatchQueue::main().exec_async(move || {
        let busy = |p: &Parts| p.view.ivars().menu.borrow().is_some() || p.view.ivars().out.get() == Out::Dragging;
        if !OPEN.with(|o| o.borrow().get(&id).is_some_and(busy)) {
            // Out of the table first: what goes with the window may look into that.
            let gone = OPEN.with(|o| o.borrow_mut().remove(&id));
            drop(gone);
        } else if let Ok(when) = DispatchTime::try_from(Duration::from_millis(200)) {
            let _ = DispatchQueue::main().after(when, move || forget(id));
        }
    });
}

fn activate(mtm: MainThreadMarker) {
    #[allow(deprecated)] // activate() is macOS 14's; this one is every version's
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

fn screen_under_pointer(mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let at = NSEvent::mouseLocation();
    let inside = |r: NSRect| {
        at.x >= r.origin.x && at.x < r.origin.x + r.size.width && at.y >= r.origin.y && at.y < r.origin.y + r.size.height
    };
    NSScreen::screens(mtm).iter().find(|s| inside(s.frame())).or_else(|| NSScreen::mainScreen(mtm))
}

// ── the phone's touchpad (apps/pad.rs) ──

/// Where the phone's touchpad is among the phone's windows here. Main thread only.
#[derive(Default)]
struct Pad {
    /// The window whose picture the pointer is over, if it is one of these.
    over: Option<u64>,
    /// The window a held button went down in: a drag stays with it wherever the pointer goes.
    held_in: Option<u64>,
    buttons: u8,
}

thread_local! {
    static PAD: RefCell<Pad> = RefCell::new(Pad::default());
}

/// What the phone's touchpad did: this Mac's pointer moved, and the phone's
/// window whose picture is under it hovered, pressed, dragged or scrolled —
/// those windows only, each as its own picture takes the mouse. The pointer is
/// warped, which takes no permission and makes no event: nothing else on this
/// Mac hears the pad.
pub fn pad(input: super::pad::Input) {
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else { return };
        PAD.with(|p| pad_main(&mut p.borrow_mut(), input, mtm));
    });
}

fn pad_main(pad: &mut Pad, input: super::pad::Input, mtm: MainThreadMarker) {
    use super::pad::Input;
    let at = NSEvent::mouseLocation();
    match input {
        Input::Move { dx, dy } => {
            // A screen counts upwards; the pad, as the phone does, downwards.
            let to = on_a_screen(NSPoint::new(at.x + dx, at.y - dy), at, mtm);
            warp(to, mtm);
            if pad.buttons != 0 {
                let held = pad.buttons;
                if let Some((w, v)) = pad.held_in.and_then(parts) {
                    v.pad_pointer(view_point(&w, &v, to), held);
                }
                return;
            }
            let under = picture_at(to, mtm);
            let now = under.as_ref().map(|(id, _, _)| *id);
            if pad.over != now {
                if let Some((_, v)) = pad.over.and_then(parts) {
                    v.pad_leave();
                }
                pad.over = now;
            }
            if let Some((_, w, v)) = under {
                v.pad_pointer(view_point(&w, &v, to), 0);
            }
        }
        Input::Buttons(b) => {
            if pad.buttons == 0 && b != 0 {
                // A press lands only on one of these windows' pictures: anywhere else, nothing.
                let Some((id, w, _)) = picture_at(at, mtm) else { return };
                pad.held_in = Some(id);
                if !w.isKeyWindow() {
                    w.makeKeyAndOrderFront(None);
                    activate(mtm);
                }
            }
            pad.buttons = b;
            if let Some((w, v)) = pad.held_in.and_then(parts) {
                v.pad_pointer(view_point(&w, &v, at), b);
            }
            if b == 0 {
                pad.held_in = None;
            }
        }
        Input::Wheel { h, v: notches } => {
            if let Some((_, w, v)) = picture_at(at, mtm) {
                v.pad_scroll(view_point(&w, &v, at), h, notches);
            }
        }
        Input::Back => {
            let id = picture_at(at, mtm).map(|(id, _, _)| id).or(pad.held_in).or_else(key_window);
            if let Some((_, v)) = id.and_then(parts) {
                v.pad_back();
            }
        }
        Input::Gone => {
            if pad.buttons != 0 {
                if let Some((w, v)) = pad.held_in.and_then(parts) {
                    v.pad_pointer(view_point(&w, &v, at), 0);
                }
            }
            if let Some((_, v)) = pad.over.and_then(parts) {
                v.pad_leave();
            }
            *pad = Pad::default();
        }
    }
}

/// Window `id`'s window and view, if it is open. Main thread.
fn parts(id: u64) -> Option<(Retained<NSWindow>, Retained<AppView>)> {
    OPEN.with(|o| o.borrow().get(&id).map(|p| (p.window.clone(), p.view.clone())))
}

/// The phone's window whose picture is the frontmost thing on screen at `p`, if one is.
fn picture_at(p: NSPoint, mtm: MainThreadMarker) -> Option<(u64, Retained<NSWindow>, Retained<AppView>)> {
    let number = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(p, 0, mtm);
    let (id, w, v) = OPEN.with(|o| {
        o.borrow()
            .iter()
            .find(|(_, x)| x.window.windowNumber() == number)
            .map(|(id, x)| (*id, x.window.clone(), x.view.clone()))
    })?;
    v.on_picture(view_point(&w, &v, p)).then_some((id, w, v))
}

/// The key window, if it is one of the phone's.
fn key_window() -> Option<u64> {
    OPEN.with(|o| o.borrow().iter().find(|(_, x)| x.window.isKeyWindow()).map(|(id, _)| *id))
}

/// A point on screen, in a window's view.
fn view_point(w: &NSWindow, v: &AppView, p: NSPoint) -> NSPoint {
    v.convertPoint_fromView(w.convertPointFromScreen(p), None)
}

/// `p`, if a screen has it; else as near as the screen `from` is on lets it be.
/// A screen counts up from its bottom, its top row at its top edge.
fn on_a_screen(p: NSPoint, from: NSPoint, mtm: MainThreadMarker) -> NSPoint {
    let has = |r: NSRect, q: NSPoint| {
        q.x >= r.origin.x && q.x < r.origin.x + r.size.width && q.y > r.origin.y && q.y <= r.origin.y + r.size.height
    };
    let screens = NSScreen::screens(mtm);
    if screens.iter().any(|s| has(s.frame(), p)) {
        return p;
    }
    let Some(home) = screens.iter().find(|s| has(s.frame(), from)).or_else(|| NSScreen::mainScreen(mtm)) else {
        return from;
    };
    let r = home.frame();
    NSPoint::new(
        p.x.clamp(r.origin.x, r.origin.x + r.size.width - 1.0),
        p.y.clamp(r.origin.y + 1.0, r.origin.y + r.size.height),
    )
}

/// The pointer to `p`, in AppKit's screen points.
fn warp(p: NSPoint, mtm: MainThreadMarker) {
    // CoreGraphics counts down from the top of the main screen; AppKit up from its bottom.
    let top = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    let _ = objc2_core_graphics::CGWarpMouseCursorPosition(NSPoint::new(p.x, top - p.y));
}

/// What the main thread needs to make a window.
struct Look {
    id: u64,
    label: String,
    subtitle: String,
    /// The line in it until its picture comes.
    waiting: String,
    icon_png: Option<Vec<u8>>,
}

/// Where an app's window opens, and how large.
struct Opens {
    cascade: u32,
    size: Option<(u32, u32)>,
    /// How its app's last window closed (shape.rs).
    shape: Option<shape::Shape>,
}

/// Open a window for `spec`; it runs until it is closed. The window shows at
/// once, with the app's name, and the picture follows.
pub fn open(spec: Spec, host: Arc<dyn Host>) -> Result<Arc<Window>, String> {
    video::warm_up();
    let (link, out_rx) = Link::new(spec.clicked, host);
    let linux = spec.linux.is_some();
    let shared = Arc::new(Shared::new(link, spec.id, &spec.label, &spec.device, linux, spec.game.clone(), None));
    if let Some(g) = &shared.game {
        g.attach(shared.link.clone(), shared.clone());
    }
    let look = Look {
        id: spec.id,
        label: spec.label.clone(),
        subtitle: link::way_line(&spec.device, spec.via),
        waiting: format!("Opening on {}…", if spec.device.is_empty() { "your phone" } else { &spec.device }),
        icon_png: spec.icon_png.clone(),
    };
    let opens = Opens { cascade: spec.cascade, size: spec.size, shape: spec.shape };
    {
        let shared = shared.clone();
        on_main(move |mtm| make(mtm, &look, &opens, &shared))?;
    }
    let net = NetSpec {
        serial: spec.serial.clone(),
        socket: spec.socket.clone(),
        pkg: spec.pkg.clone(),
        activity: spec.activity.clone(),
        linux: spec.linux,
        direct: spec.direct,
        via: spec.via,
        notif: spec.notif.clone(),
    };
    link::start(shared.link.clone(), shared.clone(), net, out_rx);
    Ok(Arc::new(Window {
        id: spec.id,
        pkg: spec.pkg,
        label: spec.label,
        linux: spec.linux,
        shared,
    }))
}

/// Make a window on the main thread, and wait until it is made.
fn on_main(make: impl FnOnce(MainThreadMarker) + Send + 'static) -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<()>();
    // Whichever comes first: the main thread starting on the window, or this
    // giving up on it. One made after would be no one's — its picture never
    // coming — and the open asked for again beside it.
    let begun = Arc::new(AtomicBool::new(false));
    let starting = begun.clone();
    DispatchQueue::main().exec_async(move || {
        if starting.swap(true, Ordering::SeqCst) {
            return;
        }
        make(MainThreadMarker::new().expect("the main queue runs on the main thread"));
        let _ = tx.send(());
    });
    if rx.recv_timeout(Duration::from_secs(10)).is_err() {
        if !begun.swap(true, Ordering::SeqCst) {
            return Err("the window did not open".to_string());
        }
        // Being made as this gave up: it is moments away.
        rx.recv().map_err(|_| "the window did not open".to_string())?;
    }
    Ok(())
}

/// An app's window, on the screen the pointer is on (the one the click was made
/// on), cascaded from the windows already open: as its app's last window
/// closed (shape.rs), a phone's shape the first time, or a Linux window's own
/// size.
fn make(mtm: MainThreadMarker, look: &Look, opens: &Opens, shared: &Arc<Shared>) {
    let screen = screen_under_pointer(mtm);
    let (visible, scale) = screen
        .as_ref()
        .map(|s| (s.visibleFrame(), s.backingScaleFactor()))
        .unwrap_or((NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)), 2.0));
    let room = (visible.size.width, visible.size.height);
    let (w, h, zoomed) = match opens.size {
        // A Linux window asked for its size, in pixels.
        Some((pw, ph)) => {
            let (w, h) = shape::fit(((pw.max(160) as f64) / scale, (ph.max(120) as f64) / scale), room, TITLE_BAR);
            (w, h, false)
        }
        None => shape::opening(opens.shape, room, TITLE_BAR),
    };
    let (w, h) = (w.round(), h.round());
    let (window, view) = build(mtm, look, NSSize::new(w, h), shared, None);
    window.setContentMinSize(NSSize::new(240.0, 320.0));
    let frame = window.frame();
    let step = 28.0 * (opens.cascade % 8) as f64;
    let x = visible.origin.x + (visible.size.width - frame.size.width) / 2.0 + step;
    let y = visible.origin.y + (visible.size.height - frame.size.height) / 2.0 - step / 2.0;
    // Cascaded, but kept on the screen: a window as large as it, kept so, is where it fits.
    let x = x.min(visible.origin.x + visible.size.width - frame.size.width).max(visible.origin.x);
    let y = y.min(visible.origin.y + visible.size.height - frame.size.height).max(visible.origin.y);
    window.setFrameOrigin(NSPoint::new(x, y));
    view.placed(&window);
    // The size it is zoomed from, and what its app's next window opens at until it is resized.
    view.ivars().windowed.set(NSSize::new(w, h));
    window.makeKeyAndOrderFront(None);
    if zoomed {
        window.zoom(None);
    }
    activate(mtm);
    OPEN.with(|o| o.borrow_mut().insert(look.id, Parts { window, view }));
    watch_the_session();
}

/// A window of the phone's, its picture `size` points big, not on the screen
/// yet: its bar, the view of its picture, and the line over that until one
/// comes. With `stand` it is one of the phone's own screen (screen.rs), else an
/// app's.
fn build(
    mtm: MainThreadMarker,
    look: &Look,
    size: NSSize,
    shared: &Arc<Shared>,
    stand: Option<screen::Stand>,
) -> (Retained<NSWindow>, Retained<AppView>) {
    let (w, h) = (size.width, size.height);
    let content = NSRect::new(NSPoint::new(0.0, 0.0), size);
    let phone = stand.is_some();
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            content,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Held in OPEN, and let go of there: AppKit must not release it as well.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(&look.label));
    window.setSubtitle(&NSString::from_str(&look.subtitle));
    // Each app its own window, never a tab of another's.
    window.setTabbingMode(NSWindowTabbingMode::Disallowed);
    // Minimised, it is the app's own icon in the Dock.
    if let Some(png) = &look.icon_png {
        let icon = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png));
        if let Some(icon) = icon {
            window.setMiniwindowImage(Some(&icon));
        }
    }
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);

    // The content: the app's view, and a line over it until its picture comes.
    let container = NSView::initWithFrame(NSView::alloc(mtm), content);
    container.setWantsLayer(true);
    if let (true, Some(layer)) = (phone, container.layer()) {
        // Before its first picture, beside it full screen, and under it while it is dimmed.
        layer.setBackgroundColor(Some(&NSColor::blackColor().CGColor()));
    }
    let view = AppView::new(mtm, content, shared.clone(), stand);
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    container.addSubview(&view);
    // Wrapping: "Your phone stopped answering…" is wider than a phone-shaped window.
    let message = NSTextField::wrappingLabelWithString(&NSString::from_str(&look.waiting), mtm);
    only_to_read(&message);
    message.setAlignment(NSTextAlignment::Center);
    let ink = if phone { NSColor::whiteColor() } else { NSColor::secondaryLabelColor() };
    message.setTextColor(Some(&ink));
    message.setFrame(NSRect::new(NSPoint::new(16.0, h / 2.0 - 30.0), NSSize::new((w - 32.0).max(40.0), 60.0)));
    message.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    container.addSubview(&message);
    *view.ivars().message.borrow_mut() = Some(message);
    // Over the top of the picture, out of sight until there is a note.
    let note = make_note(mtm, w);
    container.addSubview(&note.view);
    *view.ivars().note.borrow_mut() = Some(note);
    // Over everything, out of sight until the window is full screen: the
    // bar's tab, and the bar over it.
    let handle = make_handle(mtm, &view);
    container.addSubview(&handle);
    *view.ivars().handle.borrow_mut() = Some(handle);
    let bar = make_bar(mtm, &view, &look.label);
    container.addSubview(&bar.view);
    *view.ivars().bar.borrow_mut() = Some(bar);
    window.setContentView(Some(&container));
    window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
    window.setAcceptsMouseMovedEvents(true);
    window.makeFirstResponder(Some(&view));
    add_title_buttons(mtm, &window, &view);
    add_sound_button(mtm, &window, &view);
    // A file let go on the bar, which the view does not cover, is for the phone too. The window hands it on to its delegate.
    window.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
    (window, view)
}

/// A borderless button showing one of the system's symbols, which `target` answers.
fn symbol_button(
    mtm: MainThreadMarker,
    symbol: &str,
    name: &str,
    tip: &str,
    action: Sel,
    target: &AnyObject,
) -> Option<Retained<NSButton>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&NSString::from_str(name)),
    )?;
    let button = unsafe { NSButton::buttonWithImage_target_action(&image, Some(target), Some(action), mtm) };
    button.setBordered(false);
    button.setToolTip(Some(&NSString::from_str(tip)));
    Some(button)
}

/// The buttons at the left of a window's bar, each 28 points wide from
/// [`BUTTONS_FROM`] on: Back and More, and between them Home on the phone's
/// own screen, which a Mac's keyboard has no key for.
fn left_buttons(view: &AppView) -> Vec<(&'static str, &'static str, &'static str, Sel)> {
    let mut buttons = vec![
        ("chevron.backward", "Back", "Back (⌘[)", sel!(goBack:)),
        ("line.3.horizontal", "More", "More", sel!(showMore:)),
    ];
    if view.stand().is_some() {
        buttons.insert(1, ("house", "Home", "Home", sel!(goHome:)));
    }
    buttons
}

const BUTTONS_FROM: f64 = 4.0;

/// In the middle of the bar, which is a little higher than a button from macOS 26 on.
const MIDDLE: NSAutoresizingMaskOptions =
    NSAutoresizingMaskOptions::ViewMinYMargin.union(NSAutoresizingMaskOptions::ViewMaxYMargin);

/// Back and More, in the title bar beside the window's own buttons.
fn add_title_buttons(mtm: MainThreadMarker, window: &NSWindow, view: &AppView) {
    let target: &AnyObject = view;
    let buttons = left_buttons(view);
    let wide = 2.0 * BUTTONS_FROM + 28.0 * buttons.len() as f64;
    let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(wide, 28.0)));
    for (i, (symbol, name, tip, action)) in buttons.into_iter().enumerate() {
        if let Some(button) = symbol_button(mtm, symbol, name, tip, action, target) {
            button.setFrame(NSRect::new(NSPoint::new(BUTTONS_FROM + 28.0 * i as f64, 0.0), NSSize::new(28.0, 28.0)));
            button.setAutoresizingMask(MIDDLE);
            holder.addSubview(&button);
        }
    }
    let accessory = NSTitlebarAccessoryViewController::new(mtm);
    accessory.setView(&holder);
    accessory.setLayoutAttribute(NSLayoutAttribute::Left);
    window.addTitlebarAccessoryViewController(&accessory);
}

/// Where the phone's sound plays, at the title bar's other end: a menu.
fn add_sound_button(mtm: MainThreadMarker, window: &NSWindow, view: &AppView) {
    let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        ns_string!("speaker.wave.2"),
        Some(ns_string!("Sound")),
    ) else {
        return;
    };
    let target: &AnyObject = view;
    let button = unsafe { NSButton::buttonWithImage_target_action(&image, Some(target), Some(sel!(soundMenu:)), mtm) };
    button.setBordered(false);
    button.setToolTip(Some(ns_string!("Where the sound plays")));
    button.setFrame(NSRect::new(NSPoint::new(4.0, 0.0), NSSize::new(28.0, 28.0)));
    button.setAutoresizingMask(MIDDLE);
    view.ivars().sound_buttons.borrow_mut().push(button.clone());
    let holder = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(36.0, 28.0)));
    holder.addSubview(&button);
    let accessory = NSTitlebarAccessoryViewController::new(mtm);
    accessory.setView(&holder);
    accessory.setLayoutAttribute(NSLayoutAttribute::Right);
    window.addTitlebarAccessoryViewController(&accessory);
}

/// The full-screen bar: how wide and tall the part of it that shows is, and
/// how far its rounded top hangs above the screen, out of sight.
const BAR_W: f64 = 380.0;
const BAR_H: f64 = 30.0;
const BAR_ROUND: f64 = 9.0;
/// How near the top of the screen the pointer must come to bring the bar down, in points.
const TOP_EDGE: f64 = 2.0;
/// How far off the bar the pointer may stray before the bar goes back up, in points.
const BAR_NEAR: f64 = 24.0;
/// How long the bar stays once the pointer has left it…
const BAR_STAYS: Duration = Duration::from_millis(600);
/// …and when the window has just gone full screen, to show where it is.
const BAR_ON_ARRIVAL: Duration = Duration::from_secs(2);

/// The tab at the top of a full-screen window while its bar is up: how wide
/// and tall the part of it that shows is (its rounded top is above the screen too).
const HANDLE_W: f64 = 44.0;
const HANDLE_H: f64 = 14.0;
const HANDLE_ROUND: f64 = 7.0;

/// The bar a full-screen window brings down from the top of the screen, as
/// Remote Desktop's does: small and in the middle, with Back and More (and
/// Home), the window's name, where the sound plays, leaving full screen, and closing.
struct Bar {
    view: Retained<NSVisualEffectView>,
    title: Retained<NSTextField>,
}

/// What the full-screen bar and its tab are made of: the title bar's
/// material over the app's picture, which shows through, blurred; rounded,
/// in the middle at the top whatever the window's size, and out of sight
/// until the window is full screen.
fn top_piece(mtm: MainThreadMarker, size: NSSize, round: f64) -> Retained<NSVisualEffectView> {
    let piece = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), size));
    piece.setMaterial(NSVisualEffectMaterial::Titlebar);
    piece.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    piece.setState(NSVisualEffectState::Active);
    piece.setWantsLayer(true);
    if let Some(layer) = piece.layer() {
        layer.setCornerRadius(round);
        layer.setMasksToBounds(true);
    }
    piece.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMinXMargin
            | NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMinYMargin,
    );
    piece.setHidden(true);
    piece
}

/// The tab: an arrow pointing down, at the top of the screen, where the bar is.
fn make_handle(mtm: MainThreadMarker, view: &AppView) -> Retained<NSVisualEffectView> {
    let handle = top_piece(mtm, NSSize::new(HANDLE_W, HANDLE_H + HANDLE_ROUND), HANDLE_ROUND);
    let target: &AnyObject = view;
    if let Some(button) = symbol_button(mtm, "chevron.down", "Show the bar", "Show the bar", sel!(showBar:), target) {
        let small = NSImageSymbolConfiguration::configurationWithPointSize_weight(9.0, unsafe { NSFontWeightSemibold });
        if let Some(image) = button.image().and_then(|i| i.imageWithSymbolConfiguration(&small)) {
            button.setImage(Some(&image));
        }
        button.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(HANDLE_W, HANDLE_H)));
        handle.addSubview(&button);
    }
    handle
}

fn make_bar(mtm: MainThreadMarker, view: &AppView, label: &str) -> Bar {
    let bar = top_piece(mtm, NSSize::new(BAR_W, BAR_H + BAR_ROUND), BAR_ROUND);
    let target: &AnyObject = view;
    let left = left_buttons(view).into_iter().enumerate().map(|(i, b)| (BUTTONS_FROM + 28.0 * i as f64, b));
    let right = [
        (BAR_W - 88.0, ("speaker.wave.2", "Sound", "Where the sound plays", sel!(soundMenu:))),
        (
            BAR_W - 60.0,
            ("arrow.down.right.and.arrow.up.left", "Exit full screen", "Exit full screen (Esc)", sel!(switchFullScreen:)),
        ),
        (BAR_W - 32.0, ("xmark", "Close", "Close", sel!(closeWindow:))),
    ];
    for (x, (symbol, name, tip, action)) in left.chain(right) {
        if let Some(button) = symbol_button(mtm, symbol, name, tip, action, target) {
            button.setFrame(NSRect::new(NSPoint::new(x, (BAR_H - 24.0) / 2.0), NSSize::new(28.0, 24.0)));
            if action == sel!(soundMenu:) {
                view.ivars().sound_buttons.borrow_mut().push(button.clone());
            }
            bar.addSubview(&button);
        }
    }
    let title = NSTextField::labelWithString(&NSString::from_str(label), mtm);
    title.setAlignment(NSTextAlignment::Center);
    title.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium })));
    // In the middle: as far from the bar's ends as the three buttons at its right reach.
    title.setFrame(NSRect::new(NSPoint::new(92.0, (BAR_H - 16.0) / 2.0), NSSize::new(BAR_W - 184.0, 16.0)));
    bar.addSubview(&title);
    Bar { view: bar, title }
}

/// A note's strip, just under the title bar — full screen, under where the
/// bar comes down — over the top of the picture: a line, or up to four for a
/// longer note in a window the shape of a phone, the last cut short if it must,
/// as Windows draws it (render.rs).
struct NoteStrip {
    view: Retained<NSVisualEffectView>,
    text: Retained<NSTextField>,
}

fn make_note(mtm: MainThreadMarker, width: f64) -> NoteStrip {
    let view = NSVisualEffectView::initWithFrame(
        NSVisualEffectView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, 2.0 * NOTE_PAD_Y)),
    );
    view.setMaterial(NSVisualEffectMaterial::Titlebar);
    view.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    view.setState(NSVisualEffectState::Active);
    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin);
    view.setHidden(true);
    let text = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
    only_to_read(&text);
    text.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    text.setTextColor(Some(&NSColor::labelColor()));
    text.setAlignment(NSTextAlignment::Center);
    text.setMaximumNumberOfLines(4);
    if let Some(cell) = text.cell() {
        cell.setTruncatesLastVisibleLine(true);
    }
    view.addSubview(&text);
    NoteStrip { view, text }
}

/// A label that wraps is one whose text can be selected, unless it is told
/// not to be: a click on it would take the keyboard from the phone, and a right
/// click bring up macOS's own menu for text over the picture.
fn only_to_read(label: &NSTextField) {
    label.setSelectable(false);
}

/// Android's MotionEvent.BUTTON_* bits.
const BUTTON_PRIMARY: u8 = 1;
const BUTTON_SECONDARY: u8 = 2;
const BUTTON_TERTIARY: u8 = 4;
/// Where a mouse's side buttons stand among the keys held: macOS numbers a keyboard's below this.
const BUTTON_KEYS: u16 = 0x100;

/// Android's KEYCODE_* of the letters that do the menu bar's Edit with Ctrl, beside C and V (keys.rs).
const SELECT_ALL: u16 = 29; // A
const CUT: u16 = 52; // X
const UNDO: u16 = 54; // Z

/// A trackpad scrolls in points; a mouse wheel's notch is about this many.
const POINTS_PER_NOTCH: f64 = 10.0;

/// A drag of the app's carried out of the window, as far as it has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    No,
    /// The pointer left with it: the phone is asked what it carries, the button still held.
    Asked,
    /// The phone handed it over: this Mac's own drag starts at the pointer's
    /// next move — from inside a drag of the mouse, where AppKit begins one.
    Ready,
    /// The button was let go before this Mac's drag could start: its files go to Downloads.
    LetGo,
    /// This Mac's own drag has it.
    Dragging,
    /// The phone had nothing to hand over: not asked again until the next press.
    Refused,
}

/// The view's own state. Main thread only.
struct Ui {
    shared: Arc<Shared>,
    /// Mouse buttons held in the picture, as MotionEvent.BUTTON_* bits.
    buttons: Cell<u8>,
    /// Control+click is a Mac's right click: the primary button went as the secondary.
    control_click: Cell<bool>,
    /// Keys sent to the phone as keys, by macOS's code, with the code each went
    /// as: their release goes too.
    keys_down: RefCell<HashMap<u16, u16>>,
    /// The last ⌘V went to the phone, and so do its repeats.
    pastes: Cell<bool>,
    /// An input method's text, while it is being composed.
    marked: RefCell<String>,
    /// Where the pointer last went down, in the view: where an input method's
    /// candidates show (the app's caret is on the phone).
    caret: Cell<NSPoint>,
    /// The picture, inside a layer that crops off the phone's padding.
    clip: Retained<CALayer>,
    picture: RefCell<Retained<AVSampleBufferDisplayLayer>>,
    /// The layer with the last picture from before the phone was turned, under
    /// that one until it has a picture as well (screen.rs).
    last_picture: RefCell<Option<Retained<AVSampleBufferDisplayLayer>>>,
    message: RefCell<Option<Retained<NSTextField>>>,
    /// The note under the title bar, while there is one.
    note: RefCell<Option<NoteStrip>>,
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
    /// The sound menu as last shown: its items' tags index it.
    sound: RefCell<Vec<sound::Item>>,
    /// The speakers that open it, the title bar's and the full-screen bar's:
    /// crossed out while the phone's sound is muted.
    sound_buttons: RefCell<Vec<Retained<NSButton>>>,
    /// Full screen, from the moment the window starts to go there.
    full_screen: Cell<bool>,
    /// The content's size as the window last held still neither zoomed nor
    /// full screen, and whether it was zoomed as it went full screen: how its
    /// app's next window opens (shape.rs).
    windowed: Cell<NSSize>,
    zoomed_before: Cell<bool>,
    /// More's Phone size or Tablet size, picked full screen: done once the
    /// window is out of it.
    layout_after: Cell<Option<shape::Layout>>,
    /// The bar a full-screen window brings down from the top, and whether it
    /// is down; and the tab that shows where it is while it is up.
    bar: RefCell<Option<Bar>>,
    handle: RefCell<Option<Retained<NSVisualEffectView>>>,
    bar_down: Cell<bool>,
    /// The bar is due to go back up; a new `bar_hide` calls that off.
    bar_leaving: Cell<bool>,
    bar_hide: Cell<u64>,
    /// More's menu or the sound menu, while it is open: the bar stays until it closes.
    menu: RefCell<Option<Retained<NSMenu>>>,
    /// Esc took the window out of full screen: its repeats go nowhere either.
    esc_held: Cell<bool>,
    /// Closing because the phone said the app had gone: the phone is not told.
    gone: Cell<bool>,
    closed: Cell<bool>,
    /// The app has a drag under way that may leave the window (link.rs, `dragging`).
    phone_drag: Cell<bool>,
    out: Cell<Out>,
    /// What the phone handed over, its files already on their way, until
    /// this Mac's own drag starts.
    ready: RefCell<Option<(Offer, Arc<Taking>)>>,
    /// Keys handed to the game controls, by macOS's code: their let-go goes
    /// there too. With each, whether the keyboard's own state has said it is
    /// down (game::released).
    game_keys: RefCell<HashMap<u16, bool>>,
    /// A look at the keyboard's state is due for the keys above.
    reconciling: Cell<bool>,
    /// The pointer is taken for a look area (game controls), and where it was before.
    captured: Cell<bool>,
    captured_from: Cell<Option<NSPoint>>,
    /// A trackpad's scrolling, added up into notches for a control bound to the wheel.
    wheel: Cell<f64>,
    /// How a window of the phone's own screen stands (screen.rs); None in an app's.
    screen: Option<screen::Stand>,
}

define_class!(
    // SAFETY: NSView asks nothing of a subclass that this breaks; AppView has no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OpenAndroidDeXPhoneAppView"]
    #[ivars = Ui]
    struct AppView;

    impl AppView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// A click on a window behind others both brings it forward and
        /// reaches the app, as on Windows.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            // Until it is in its window, the window is still being made.
            self.resized(self.window().is_some());
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            if let Some(w) = self.window() {
                self.ivars().shared.scale_milli.store((w.backingScaleFactor() * 1000.0) as u32, Ordering::SeqCst);
            }
            self.resized(true);
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            // Hover reaches the app whether or not the window is in front, as on Windows.
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let owner: &AnyObject = self;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    options,
                    Some(owner),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // Whatever became of the last drag out: this press is another one's. Of one
            // that is ready the files are here, and its next move takes them on.
            if self.ivars().out.get() != Out::Ready {
                self.ivars().out.set(Out::No);
            }
            // Not while game controls are on: Control may be a game's key, and the click its fire. Nor on
            // the phone's own screen, where a finger with Control held is two.
            let control = event.modifierFlags().contains(NSEventModifierFlags::Control)
                && self.game_on().is_none()
                && self.stand().is_none();
            self.ivars().control_click.set(control);
            self.press(event, if control { BUTTON_SECONDARY } else { BUTTON_PRIMARY }, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            match self.ivars().out.get() {
                // Let go before the phone said what the drag carries.
                Out::Asked => self.ivars().out.set(Out::LetGo),
                // Let go before it moved again: what the phone handed over goes to Downloads.
                Out::Ready => {
                    self.ivars().out.set(Out::No);
                    let ready = self.ivars().ready.borrow_mut().take();
                    if let Some((offer, taking)) = ready {
                        into_downloads(taking, offer, self.noting());
                    }
                }
                _ => {}
            }
            let bit = if self.ivars().control_click.replace(false) { BUTTON_SECONDARY } else { BUTTON_PRIMARY };
            self.press(event, bit, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.press(event, BUTTON_SECONDARY, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.press(event, BUTTON_SECONDARY, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.other(event, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.other(event, false);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !self.carrying_out(event) {
                self.pointer(event);
            }
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            // Taken for looking around, the pointer never reaches the full-screen bar.
            if self.ivars().captured.get() {
                self.pointer(event);
                return;
            }
            if self.ivars().buttons.get() == 0 {
                let on_bar = self.track(self.convertPoint_fromView(event.locationInWindow(), None));
                if !on_bar {
                    self.pointer(event);
                }
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, event: &NSEvent) {
            // Out over the top of the screen (into the strip beside a camera
            // notch, or onto a screen above) is as good as touching it.
            self.track(self.convertPoint_fromView(event.locationInWindow(), None));
            if self.ivars().buttons.get() == 0 && self.game_on().is_none() && self.stand().is_none() {
                self.ivars().shared.link.send(wire::json(&json!({"t": "leave"})));
            }
        }

        /// A pinch on the trackpad: two fingers, on the phone's own screen.
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            self.pinch(event);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            if self.stand().is_some() && self.game_on().is_none() {
                return self.scroll_phone(event);
            }
            // A trackpad's and a Magic Mouse's are in points, a wheel's in
            // notches; the content-follows-fingers direction is the Mac's own.
            let (mut h, mut v) = (-event.scrollingDeltaX(), event.scrollingDeltaY());
            if event.hasPreciseScrollingDeltas() {
                h /= POINTS_PER_NOTCH;
                v /= POINTS_PER_NOTCH;
            }
            if h == 0.0 && v == 0.0 {
                return;
            }
            if self.game_wheel(v) {
                return;
            }
            let (dx, dy) = self.on_display(event);
            let meta = mods(event).meta();
            self.ivars().shared.link.send(wire::scroll(dx, dy, h as f32, v as f32, meta));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // F8, and while they are on the keys the game controls have, are theirs.
            if self.game_key_down(event) {
                return;
            }
            let kvk = event.keyCode();
            let ui = self.ivars();
            // Esc takes a full-screen window out of full screen, and does not
            // reach the app; nor do its repeats while it is held.
            if kvk == mk::ESCAPE {
                if event.isARepeat() && ui.esc_held.get() {
                    return;
                }
                let m = mods(event);
                let alone = !(m.shift || m.control || m.option || m.command);
                ui.esc_held.set(ui.full_screen.get() && alone);
                if ui.esc_held.get() {
                    if let Some(w) = self.window() {
                        w.toggleFullScreen(None);
                    }
                    return;
                }
            }
            let plain = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            match mk::press(kvk, &plain, mods(event)) {
                mk::Press::Key(code, meta) => {
                    if self.key(code, meta, event.isARepeat()) {
                        self.ivars().keys_down.borrow_mut().insert(kvk, code);
                    }
                }
                mk::Press::Text => self.interpretKeyEvents(&NSArray::from_slice(&[event])),
                mk::Press::Nothing => {}
            }
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            if self.game_key_up(event.keyCode()) {
                return;
            }
            if event.keyCode() == mk::ESCAPE {
                self.ivars().esc_held.set(false);
            }
            let code = self.ivars().keys_down.borrow_mut().remove(&event.keyCode());
            if let Some(code) = code {
                self.ivars().shared.link.send(wire::key(false, 0, code, mods(event).meta()));
            }
        }

        /// ⌘ with a key comes here before it is a key down, and the menus'
        /// shortcuts would take it next: the phone's, unless it is one that
        /// stays the Mac's. AppKit does not always send a view the key-up of a
        /// ⌘ shortcut, so it goes as a press and a release at once.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.shortcut(event)
        }

        /// Shift, Control and Option, which come to a view as a change of the
        /// modifiers and never as keys: a game control's key while they are on.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            if !self.game_flags(event) {
                let _: () = unsafe { msg_send![super(self), flagsChanged: event] };
            }
        }

        /// The title bar's Back, and the full-screen bar's.
        #[unsafe(method(goBack:))]
        fn go_back(&self, _sender: Option<&AnyObject>) {
            self.press_key(keys::code::BACK);
        }

        /// Home, on the phone's own screen.
        #[unsafe(method(goHome:))]
        fn go_home(&self, _sender: Option<&AnyObject>) {
            self.press_key(keys::code::HOME);
        }

        /// More's "Recent apps", on the phone's own screen.
        #[unsafe(method(showRecents:))]
        fn show_recents(&self, _sender: Option<&AnyObject>) {
            self.press_key(keys::code::RECENTS);
        }

        /// More's "Notifications", pulled down on the phone's own screen.
        #[unsafe(method(showNotifications:))]
        fn show_notifications(&self, _sender: Option<&AnyObject>) {
            self.pull_down(Panel::Notifications);
        }

        /// More's "Quick settings", likewise.
        #[unsafe(method(showQuickSettings:))]
        fn show_quick_settings(&self, _sender: Option<&AnyObject>) {
            self.pull_down(Panel::QuickSettings);
        }

        /// More's "Phone's own screen off", where the phone can be dark while its screen goes on here.
        #[unsafe(method(switchPanel:))]
        fn switch_panel_off_or_on(&self, _sender: Option<&AnyObject>) {
            self.switch_panel();
        }

        /// More's "Set up dragging files": this app puts the launcher on the
        /// phone. How far that is and how it went are notes under the title bar.
        #[unsafe(method(setUpFiles:))]
        fn set_up_files(&self, _sender: Option<&AnyObject>) {
            let shared = self.ivars().shared.clone();
            shared.link.host().set_up_files(shared.clone());
        }

        /// The title bar's speaker: where the phone's sound plays.
        #[unsafe(method(soundMenu:))]
        fn sound_menu(&self, sender: Option<&AnyObject>) {
            self.show_sound_menu(sender.and_then(|s| s.downcast_ref::<NSView>()));
        }

        /// A choice from that menu, by its item's tag.
        #[unsafe(method(pickSound:))]
        fn pick_sound(&self, sender: Option<&AnyObject>) {
            let Some(item) = sender.and_then(|s| s.downcast_ref::<NSMenuItem>()) else { return };
            let picked = self.ivars().sound.borrow().get(item.tag() as usize).cloned();
            if let Some(sound::Item::Choice { choice, enabled: true, .. }) = picked {
                let shared = self.ivars().shared.clone();
                shared.link.host().pick_sound(choice, shared.clone());
            }
        }

        /// More, in the title bar or the full-screen bar: its menu, under it.
        #[unsafe(method(showMore:))]
        fn show_more(&self, sender: Option<&AnyObject>) {
            if let Some(button) = sender.and_then(|s| s.downcast_ref::<NSView>()) {
                self.more(button);
            }
        }

        /// More's Copy: the app's own copy key, as ⌘C sends it. What the app
        /// copies comes to this Mac's clipboard — a picture or a file as a
        /// file — and the window says so, or that nothing was.
        #[unsafe(method(copyFromPhone:))]
        fn copy_from_phone(&self, _sender: Option<&AnyObject>) {
            self.copy();
        }

        /// More's Paste: this Mac's clipboard into the app, as ⌘V pastes it.
        #[unsafe(method(pasteToPhone:))]
        fn paste_to_phone(&self, _sender: Option<&AnyObject>) {
            self.paste();
        }

        // The menu bar's Edit, picked with the mouse: what ⌘ with each one's
        // key does, which comes to the view before it comes to a menu.

        #[unsafe(method(copy:))]
        fn edit_copy(&self, _sender: Option<&AnyObject>) {
            self.copy();
        }

        #[unsafe(method(paste:))]
        fn edit_paste(&self, _sender: Option<&AnyObject>) {
            self.paste();
        }

        #[unsafe(method(cut:))]
        fn edit_cut(&self, _sender: Option<&AnyObject>) {
            self.key_once(CUT, keys::meta::CTRL);
        }

        #[unsafe(method(selectAll:))]
        fn edit_select_all(&self, _sender: Option<&AnyObject>) {
            self.key_once(SELECT_ALL, keys::meta::CTRL);
        }

        #[unsafe(method(undo:))]
        fn edit_undo(&self, _sender: Option<&AnyObject>) {
            self.key_once(UNDO, keys::meta::CTRL);
        }

        #[unsafe(method(redo:))]
        fn edit_redo(&self, _sender: Option<&AnyObject>) {
            self.key_once(UNDO, keys::meta::CTRL | keys::meta::SHIFT);
        }

        /// More's Phone size: the window a phone's shape (shape.rs).
        #[unsafe(method(phoneSize:))]
        fn phone_size(&self, _sender: Option<&AnyObject>) {
            self.lay_out_as(shape::Layout::Phone);
        }

        /// More's Tablet size: the window a tablet's shape, or zoomed (shape.rs).
        #[unsafe(method(tabletSize:))]
        fn tablet_size(&self, _sender: Option<&AnyObject>) {
            self.lay_out_as(shape::Layout::Tablet);
        }

        /// More's "Use phone as touchpad": the phone's screen up as the touchpad
        /// of its windows here (apps/pad.rs). A note under the title bar says how it went.
        #[unsafe(method(usePhoneTouchpad:))]
        fn use_phone_touchpad(&self, _sender: Option<&AnyObject>) {
            let shared = self.ivars().shared.clone();
            shared.link.host().touchpad(shared.clone());
        }

        /// More's "Use phone as game controller": the phone's screen up as a game
        /// controller for its windows here (apps/controller.rs). A note under the title bar says how it went.
        #[unsafe(method(usePhoneController:))]
        fn use_phone_controller(&self, _sender: Option<&AnyObject>) {
            let shared = self.ivars().shared.clone();
            shared.link.host().controller(shared.clone());
        }

        /// More's "Game controls": on and off, as ⌘G and F8 (apps/game).
        #[unsafe(method(gameControls:))]
        fn game_controls(&self, _sender: Option<&AnyObject>) {
            if let Some(g) = &self.ivars().shared.game {
                g.toggle();
            }
        }

        /// More's "Set up game controls…": the editor (apps/game/editor.rs).
        #[unsafe(method(setUpGameControls:))]
        fn set_up_game_controls(&self, _sender: Option<&AnyObject>) {
            if let Some(g) = &self.ivars().shared.game {
                g.set_up();
            }
        }

        /// More's "Keep in Dock": the app as an application of its own in the
        /// Dock, which opens it here again from there, this app started for it
        /// if need be (apps/pin.rs). A note under the title bar says how it went.
        #[unsafe(method(keepInDock:))]
        fn keep_in_dock(&self, _sender: Option<&AnyObject>) {
            let shared = self.ivars().shared.clone();
            shared.link.host().keep_in_dock(shared.clone());
        }

        /// More's Full screen, and the full-screen bar's way out of it. Not
        /// `toggleFullScreen:`, which would take the menu bar's ⌃⌘F from the window.
        #[unsafe(method(switchFullScreen:))]
        fn switch_full_screen(&self, _sender: Option<&AnyObject>) {
            if let Some(w) = self.window() {
                w.toggleFullScreen(None);
            }
        }

        /// The full-screen bar's tab, clicked: the bar comes down.
        #[unsafe(method(showBar:))]
        fn show_bar(&self, _sender: Option<&AnyObject>) {
            self.bar_down(true);
        }

        /// The full-screen bar's ✕, as the title bar's.
        #[unsafe(method(closeWindow:))]
        fn close_window(&self, _sender: Option<&AnyObject>) {
            if let Some(w) = self.window() {
                w.performClose(None);
            }
        }
    }

    unsafe impl NSObjectProtocol for AppView {}

    /// Files from Finder, dropped on the window: to the phone.
    unsafe impl NSDraggingDestination for AppView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if dropped_paths(sender).is_empty() {
                NSDragOperation::None
            } else {
                NSDragOperation::Copy
            }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let paths = dropped_paths(sender);
            let taken = !paths.is_empty();
            if taken {
                let shared = self.ivars().shared.clone();
                // Let go on the picture: for the app there — not while game controls have the mouse: to Downloads.
                let p = self.convertPoint_fromView(sender.draggingLocation(), None);
                let on = (self.on_picture(p) && self.game_on().is_none()).then(|| {
                    let (x, y) = self.at_display(p);
                    drops::On { key: shared.link.key().to_string(), x, y }
                });
                shared.link.host().dropped(paths, on, shared.clone());
            }
            taken
        }
    }

    /// A drag of the app's, carried out of the window: this Mac's own from there.
    unsafe impl NSDraggingSource for AppView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operations(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_ended(&self, _session: &NSDraggingSession, at: NSPoint, operation: NSDragOperation) {
            self.drag_out_ended(at, operation);
        }
    }

    /// AppKit's text input: what the layout or an input method types reaches
    /// the phone as text. The composing happens here, the text goes when it is
    /// done; the phone's app has the caret, so there is no text to show here.
    unsafe impl NSTextInputClient for AppView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, _replacement: NSRange) {
            self.ivars().marked.borrow_mut().clear();
            self.type_text(&text_of(string));
        }

        /// The keys that do things went to the phone as keys already.
        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, _command: Sel) {}

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, _selected: NSRange, _replacement: NSRange) {
            *self.ivars().marked.borrow_mut() = text_of(string);
        }

        /// An input method's text is done as it stands: it is typed.
        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            let text = std::mem::take(&mut *self.ivars().marked.borrow_mut());
            self.type_text(&text);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            let marked = self.ivars().marked.borrow();
            if marked.is_empty() {
                NSRange::new(NSNotFound as NSUInteger, 0)
            } else {
                NSRange::new(0, marked.encode_utf16().count())
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            !self.ivars().marked.borrow().is_empty()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, _range: NSRange, _actual: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where an input method puts its candidates: by the last click, the
        /// nearest this computer knows to the phone's caret.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual: NSRangePointer) -> NSRect {
            let at = self.ivars().caret.get();
            let in_window = self.convertRect_toView(NSRect::new(at, NSSize::new(1.0, 20.0)), None);
            match self.window() {
                Some(w) => w.convertRectToScreen(in_window),
                None => in_window,
            }
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, _point: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }
    }

    unsafe impl NSWindowDelegate for AppView {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            self.may_close()
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            self.closed();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            self.front_again();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            // ⌘Tab, another window, the Dock: game controls let go of everything, the mouse comes back.
            self.front_lost();
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _notification: &NSNotification) {
            self.pulled();
            self.ivars().shared.ask_size();
            self.held_still();
        }

        /// Pulled at an edge: a window of the phone's screen grows no larger than its screen has room for.
        #[unsafe(method(windowWillResize:toSize:))]
        fn window_will_resize(&self, window: &NSWindow, frame: NSSize) -> NSSize {
            self.no_larger(window, frame)
        }

        /// Given another size by macOS (a tile, a smaller screen), rather than by a hand on its edge.
        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            if self.window().is_some_and(|w| !w.inLiveResize()) {
                self.pulled();
            }
        }

        /// As large as its screen lets it be, and back: AppKit's own way, but
        /// for a window of the phone's screen, which has a shape to keep.
        #[unsafe(method(windowShouldZoom:toFrame:))]
        fn window_should_zoom(&self, window: &NSWindow, _frame: NSRect) -> bool {
            let apps = self.stand().is_none();
            if !apps {
                self.switch_zoom(window);
            }
            apps
        }

        /// Moved (a tiling shortcut, Stage Manager, another screen): a taken pointer goes with the picture.
        #[unsafe(method(windowDidMove:))]
        fn window_did_move(&self, _notification: &NSNotification) {
            self.recentre();
            self.moved();
        }

        /// On another screen, which may show more pictures a second and have another size.
        #[unsafe(method(windowDidChangeScreen:))]
        fn window_did_change_screen(&self, _notification: &NSNotification) {
            self.moved();
        }

        /// macOS's full screen, with the menu bar kept away — and the title bar,
        /// which would come down with it: the window's own bar comes down instead.
        #[unsafe(method(window:willUseFullScreenPresentationOptions:))]
        fn full_screen_options(
            &self,
            _window: &NSWindow,
            _proposed: NSApplicationPresentationOptions,
        ) -> NSApplicationPresentationOptions {
            NSApplicationPresentationOptions::FullScreen
                | NSApplicationPresentationOptions::HideDock
                | NSApplicationPresentationOptions::HideMenuBar
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_will_enter_full_screen(&self, _notification: &NSNotification) {
            let ui = self.ivars();
            ui.zoomed_before.set(self.window().is_some_and(|w| w.isZoomed()));
            // A size asked for as an earlier full screen failed to end is no one's now.
            ui.layout_after.set(None);
            ui.full_screen.set(true);
            self.goes_full_screen();
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
            self.place_handle();
            self.place_note();
            if let Some(handle) = self.ivars().handle.borrow().as_ref() {
                handle.setHidden(false);
            }
            // Down for a moment, so the person sees where it is.
            self.bar_down(true);
            self.bar_up_soon(BAR_ON_ARRIVAL);
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _notification: &NSNotification) {
            self.leaves_full_screen(true);
            self.out_of_full_screen();
        }

        /// Out of full screen: a size picked there is given now — whatever size
        /// the window came back as, which may be that size already.
        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            if let (Some(layout), Some(window)) = (self.ivars().layout_after.take(), self.window()) {
                self.shape_to(&window, layout);
            }
            self.left_full_screen();
        }

        /// Full screen did not end: a size picked there waits for nothing.
        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn window_did_fail_to_exit_full_screen(&self, _window: &NSWindow) {
            self.ivars().layout_after.set(None);
            self.leaves_full_screen(false);
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn window_did_fail_to_enter_full_screen(&self, _window: &NSWindow) {
            self.out_of_full_screen();
            self.left_full_screen();
        }
    }
);

impl AppView {
    fn new(mtm: MainThreadMarker, frame: NSRect, shared: Arc<Shared>, stand: Option<screen::Stand>) -> Retained<Self> {
        let picture = video::new_layer();
        let clip = CALayer::new();
        clip.setMasksToBounds(true);
        clip.addSublayer(&picture);
        shared.feed.lock().unwrap().set_layer(Some(video::Layer(picture.clone())));
        let this = Self::alloc(mtm).set_ivars(Ui {
            shared,
            buttons: Cell::new(0),
            control_click: Cell::new(false),
            keys_down: RefCell::new(HashMap::new()),
            pastes: Cell::new(false),
            marked: RefCell::new(String::new()),
            caret: Cell::new(NSPoint::new(0.0, 0.0)),
            clip,
            picture: RefCell::new(picture),
            last_picture: RefCell::new(None),
            message: RefCell::new(None),
            note: RefCell::new(None),
            tracking: RefCell::new(None),
            sound: RefCell::new(Vec::new()),
            sound_buttons: RefCell::new(Vec::new()),
            full_screen: Cell::new(false),
            windowed: Cell::new(frame.size),
            zoomed_before: Cell::new(false),
            layout_after: Cell::new(None),
            bar: RefCell::new(None),
            handle: RefCell::new(None),
            bar_down: Cell::new(false),
            bar_leaving: Cell::new(false),
            bar_hide: Cell::new(0),
            menu: RefCell::new(None),
            esc_held: Cell::new(false),
            gone: Cell::new(false),
            closed: Cell::new(false),
            phone_drag: Cell::new(false),
            out: Cell::new(Out::No),
            ready: RefCell::new(None),
            game_keys: RefCell::new(HashMap::new()),
            reconciling: Cell::new(false),
            captured: Cell::new(false),
            captured_from: Cell::new(None),
            wheel: Cell::new(0.0),
            screen: stand,
        });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            view.ivars().clip.setFrame(layer.bounds());
            layer.addSublayer(&view.ivars().clip);
        }
        view.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        view
    }

    /// The speakers that open the sound menu, crossed out while the phone's
    /// sound is muted, and saying so to VoiceOver and in their tooltips.
    fn show_muted(&self, on: bool) {
        let (symbol, name, tip) = if on {
            ("speaker.slash", "Sound, muted", "Where the sound plays (muted)")
        } else {
            ("speaker.wave.2", "Sound", "Where the sound plays")
        };
        let Some(image) =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), Some(&NSString::from_str(name)))
        else {
            return;
        };
        for button in self.ivars().sound_buttons.borrow().iter() {
            button.setImage(Some(&image));
            button.setToolTip(Some(&NSString::from_str(tip)));
        }
    }

    /// The sound menu, under the button that asked for it: where the phone's
    /// sound plays. Picking from it is the app's to carry out, off the main
    /// thread; a note under the title bar says how it went.
    fn show_sound_menu(&self, anchor: Option<&NSView>) {
        let mtm = self.mtm();
        let items = self.ivars().shared.link.host().sound_menu();
        if items.is_empty() {
            return;
        }
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!(""));
        // Each item says whether it can be picked; AppKit is not to decide by its target.
        menu.setAutoenablesItems(false);
        let target: &AnyObject = self;
        for (i, item) in items.iter().enumerate() {
            match item {
                sound::Item::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
                sound::Item::Choice { label, checked, enabled, .. } => {
                    let m = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(label),
                            Some(sel!(pickSound:)),
                            ns_string!(""),
                        )
                    };
                    unsafe { m.setTarget(Some(target)) };
                    m.setTag(i as NSInteger);
                    if *checked {
                        m.setState(NSControlStateValueOn);
                    }
                    m.setEnabled(*enabled);
                    menu.addItem(&m);
                }
            }
        }
        *self.ivars().sound.borrow_mut() = items;
        let anchor: Retained<NSView> = match anchor {
            Some(v) => v.retain(),
            None => (*self).retain().into_super(),
        };
        self.pop_up(&menu, &anchor);
    }

    /// `menu` under `button`: its top left at the button's bottom left,
    /// whichever way the button counts. The full-screen bar stays while it is
    /// open, and goes back up after if the pointer has left it meanwhile.
    fn pop_up(&self, menu: &NSMenu, button: &NSView) {
        let ui = self.ivars();
        let b = button.bounds();
        let y = if button.isFlipped() { b.size.height + 4.0 } else { -4.0 };
        *ui.menu.borrow_mut() = Some(menu.retain());
        // Whatever the main thread is asked for meanwhile is done in there, the window's closing too (forget).
        menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, y), Some(button));
        ui.menu.take();
        if ui.closed.get() {
            return;
        }
        // The menu's loop had the keyboard: a game key let go meanwhile is let go now.
        self.after_menu();
        if let Some(w) = self.window() {
            self.track(self.convertPoint_fromView(w.mouseLocationOutsideOfEventStream(), None));
        }
    }

    /// The window is on its screen now, or will be there: its scale is that one's.
    fn placed(&self, window: &NSWindow) {
        self.ivars().shared.scale_milli.store((window.backingScaleFactor() * 1000.0) as u32, Ordering::SeqCst);
        self.resized(false);
    }

    /// The view changed size or scale: the picture follows at once, and the
    /// phone is asked for the new size once the window holds still — the
    /// phone makes a new encoder for each, and a drag passes through dozens.
    fn resized(&self, settle: bool) {
        let shared = self.ivars().shared.clone();
        let size = self.bounds().size;
        let scale = shared.scale();
        *shared.area.lock().unwrap() = ((size.width * scale).round() as u32, (size.height * scale).round() as u32);
        self.lay_out_picture();
        self.place_handle();
        self.place_note();
        // The picture moved under a taken pointer (F11, a zoom): the pointer back in its middle.
        self.recentre();
        self.reckon_room();
        self.name_fits();
        if !settle {
            return;
        }
        *shared.resized_at.lock().unwrap() = Instant::now();
        if let Ok(when) = DispatchTime::try_from(Duration::from_millis(130)) {
            let _ = DispatchQueue::main().after(when, move || {
                if shared.resized_at.lock().unwrap().elapsed() >= Duration::from_millis(120) {
                    shared.ask_size();
                    with_window(shared.id, |_, v| v.held_still());
                }
            });
        }
    }

    /// The app's part of the picture, as large as fits in the view and on whole
    /// pixels ([`shape::place`]) — the view's own shape once the phone has
    /// caught up with a resize. The phone pads what it codes to its encoder's
    /// alignment, at the right and the bottom; the clip is the app's part, and
    /// cuts the padding off.
    fn lay_out_picture(&self) {
        let ui = self.ivars();
        let bounds = self.bounds();
        let ((coded_w, coded_h), (app_w, app_h)) = *ui.shared.picture.lock().unwrap();
        let (clip, picture) = if app_w == 0 || app_h == 0 || coded_w < app_w || coded_h < app_h {
            (bounds, NSRect::new(NSPoint::new(0.0, 0.0), bounds.size))
        } else {
            let scale = ui.shared.scale();
            let px = |points: f64| (points * scale).round() as u32;
            let (view_w, view_h) = (px(bounds.size.width), px(bounds.size.height));
            let place = match self.shape_of_phone() {
                Some(phone) => screen::picture_in((app_w, app_h), phone, (view_w, view_h)),
                None => shape::place(app_w, app_h, view_w, view_h),
            };
            let (x, y, w, h) = (place.0 as f64, place.1 as f64, place.2 as f64, place.3 as f64);
            // From pixels to points; layers count from the bottom, and the app's corner is the top left.
            let rect = |x: f64, y: f64, w: f64, h: f64| {
                NSRect::new(NSPoint::new(x / scale, y / scale), NSSize::new(w / scale, h / scale))
            };
            let (pw, ph) = (coded_w as f64 * w / app_w as f64, coded_h as f64 * h / app_h as f64);
            (rect(x, view_h as f64 - y - h, w, h), rect(0.0, h - ph, pw, ph))
        };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        ui.clip.setFrame(clip);
        ui.picture.borrow().setFrame(picture);
        CATransaction::commit();
    }

    fn say(&self, text: Option<&str>) {
        if let Some(m) = self.ivars().message.borrow().as_ref() {
            match text {
                Some(t) => {
                    m.setStringValue(&NSString::from_str(t));
                    m.setHidden(false);
                }
                None => m.setHidden(true),
            }
        }
        // A picture that stopped is dimmed under what is said about it: the
        // line is unreadable over a light app's last frame otherwise. Over
        // black, as a phone's screen is, less of that does.
        let dimmed = if self.stand().is_some() { 0.35 } else { 0.15 };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.ivars().clip.setOpacity(if text.is_some() { dimmed } else { 1.0 });
        CATransaction::commit();
    }

    /// More's menu, under the button that opened it: Copy and Paste, which
    /// the keyboard does too, a phone's or a tablet's size for the app (a
    /// tick on the one the window is now), then full screen, with the Mac's
    /// own keys for each beside it, the phone as the touchpad, and the app
    /// kept in the Dock — a Mac pins applications, not windows. A window of the
    /// phone's own screen has what a phone's edges give instead (screen.rs).
    fn more(&self, button: &NSView) {
        let ui = self.ivars();
        let mtm = self.mtm();
        let target: &AnyObject = self;
        let edit = |title: &str, action: Sel, key: &str| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(key),
                )
            };
            unsafe { item.setTarget(Some(target)) };
            item
        };
        let copy = edit("Copy", sel!(copyFromPhone:), "c");
        let paste = edit("Paste", sel!(pasteToPhone:), "v");
        let (title, key, held) = if ui.full_screen.get() {
            ("Exit full screen", "\u{1b}", NSEventModifierFlags::empty())
        } else {
            ("Full screen", "f", NSEventModifierFlags::Control | NSEventModifierFlags::Command)
        };
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(sel!(switchFullScreen:)),
                &NSString::from_str(key),
            )
        };
        item.setKeyEquivalentModifierMask(held);
        unsafe { item.setTarget(Some(target)) };
        // The phone's own screen as the touchpad of its windows here (apps/pad.rs).
        let pad = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Use phone as touchpad"),
                Some(sel!(usePhoneTouchpad:)),
                ns_string!(""),
            )
        };
        unsafe { pad.setTarget(Some(target)) };
        let menu = NSMenu::new(mtm);
        // Game controls (apps/game): ⌘G is caught by the view itself, shown here — once the game
        // has controls set up; until then ⌘G is the app's.
        let game_items = |g: &game::Session| {
            let on = edit("Game controls", sel!(gameControls:), if g.shortcut_is_ours() { "g" } else { "" });
            if g.is_on() {
                on.setState(NSControlStateValueOn);
            }
            menu.addItem(&on);
            menu.addItem(&edit("Set up game controls…", sel!(setUpGameControls:), ""));
        };
        menu.addItem(&copy);
        menu.addItem(&paste);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        if self.stand().is_some() {
            for (title, action) in screen::entries() {
                menu.addItem(&edit(title, action, ""));
            }
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            menu.addItem(&item);
            if let Some(dark) = self.panel_dark() {
                let panel = edit("Phone's own screen off", sel!(switchPanel:), "");
                if dark {
                    panel.setState(NSControlStateValueOn);
                }
                menu.addItem(&panel);
            }
            // For the app that is in front there, while one is.
            if let Some(g) = ui.shared.game.as_ref().filter(|g| g.app().is_some()) {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                game_items(g);
            }
            if self.files_want_launcher() {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                menu.addItem(&edit("Set up dragging files", sel!(setUpFiles:), ""));
            }
            return self.pop_up(&menu, button);
        }
        // An Android app's: a Linux app's window is the size its app asks for.
        if !ui.shared.linux {
            let tablet = Surface::wanted(&*ui.shared).tablet();
            for (title, action, on) in [
                ("Phone size", sel!(phoneSize:), !tablet),
                ("Tablet size", sel!(tabletSize:), tablet),
            ] {
                let layout = edit(title, action, "");
                if on {
                    layout.setState(NSControlStateValueOn);
                }
                menu.addItem(&layout);
            }
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        menu.addItem(&item);
        menu.addItem(&pad);
        // An Android app's.
        if let Some(g) = &ui.shared.game {
            game_items(g);
            // The phone's own screen as a controller for its windows here (apps/controller.rs).
            menu.addItem(&edit("Use phone as game controller", sel!(usePhoneController:), ""));
        }
        // An Android app's: a Linux app is the phone's Linux, not an app of its
        // own. Not in the Mac App Store edition, which may not touch the Dock (store.rs).
        if !ui.shared.linux && !crate::store::sandboxed() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            menu.addItem(&edit("Keep in Dock", sel!(keepInDock:), ""));
        }
        self.pop_up(&menu, button);
    }

    /// More's Phone size or Tablet size, picked where the window is not that
    /// size already: the window made that shape ([`shape_to`](Self::shape_to)).
    /// Full screen, it leaves first and is shaped once out, whatever size the
    /// window it comes back as is — as on Windows.
    fn lay_out_as(&self, layout: shape::Layout) {
        let ui = self.ivars();
        let Some(window) = self.window() else { return };
        if Surface::wanted(&*ui.shared).tablet() == (layout == shape::Layout::Tablet) {
            return;
        }
        if ui.full_screen.get() {
            ui.layout_after.set(Some(layout));
            window.toggleFullScreen(None);
            return;
        }
        self.shape_to(&window, layout);
    }

    /// The window made the shape that gives its app `layout`'s size
    /// (shape.rs) — a phone's; a tablet's where that is a tablet's size on
    /// this screen, and zoomed where not — about where it was. A note under
    /// the title bar says which, and that its app's next window opens so; or
    /// that this screen has no room for a tablet's size.
    fn shape_to(&self, window: &NSWindow, layout: shape::Layout) {
        let ui = self.ivars();
        let Some(screen) = window.screen() else { return };
        let (visible, whole) = (screen.visibleFrame(), screen.frame());
        let now = window.frame();
        let bar = now.size.height - window.contentRectForFrameRect(now).size.height;
        let room = (visible.size.width, visible.size.height);
        let plan = shape::plan(layout, room, (whole.size.width, whole.size.height), bar);
        let label = ui.shared.label();
        log::info!("apps: {label}: {layout:?} size asked for: {plan:?}");
        let said = match layout {
            shape::Layout::Phone => "Phone size",
            shape::Layout::Tablet => "Tablet size",
        };
        let note = match plan {
            shape::Plan::Size(w, h) => {
                let size = NSSize::new(w.round(), h.round() + bar);
                // Centred where it was, and on its screen. AppKit counts up from the bottom.
                let right = visible.origin.x + visible.size.width - size.width;
                let top = visible.origin.y + visible.size.height - size.height;
                let x = (now.origin.x + (now.size.width - size.width) / 2.0).min(right).max(visible.origin.x);
                let y = (now.origin.y + (now.size.height - size.height) / 2.0).min(top).max(visible.origin.y);
                window.setFrame_display_animate(NSRect::new(NSPoint::new(x, y), size), true, true);
                format!("{said}. {label} opens like this next time")
            }
            shape::Plan::Maximize => {
                if !window.isZoomed() {
                    window.zoom(None);
                }
                format!("{said}. {label} opens like this next time")
            }
            shape::Plan::NoRoom { full_screen: true } => {
                "This screen has room for a tablet's size only in full screen (\u{2303}\u{2318}F)".to_string()
            }
            shape::Plan::NoRoom { full_screen: false } => "This screen has no room for a tablet's size".to_string(),
        };
        ui.shared.note(Some(note), false);
    }

    /// The window held still: neither zoomed nor full screen, its size is what
    /// it is zoomed back from, and what its app's next window opens at.
    fn held_still(&self) {
        let ui = self.ivars();
        if ui.full_screen.get() {
            return;
        }
        if let Some(w) = self.window() {
            if !w.isZoomed() {
                ui.windowed.set(self.bounds().size);
            }
        }
    }

    /// The window as it is, for its app's next (shape.rs): its content in
    /// points as it was before it was zoomed or made full screen, and whether
    /// it was zoomed.
    fn shape(&self, window: &NSWindow) -> shape::Shape {
        let ui = self.ivars();
        let (full, zoomed) = (ui.full_screen.get(), window.isZoomed());
        let size = if full || zoomed { ui.windowed.get() } else { self.bounds().size };
        let max = if full { ui.zoomed_before.get() } else { zoomed };
        shape::Shape { w: size.width, h: size.height, max }
    }

    // ── a drag of the app's, carried out of the window ──

    /// The pointer dragged with a button held: true if that carries a drag of
    /// the app's out of the window — the phone is asked to hand it over, and
    /// the app sees no more of the press.
    fn carrying_out(&self, event: &NSEvent) -> bool {
        let ui = self.ivars();
        // Game controls' fingers are never a drag carried out.
        if self.game_on().is_some() {
            return false;
        }
        match ui.out.get() {
            Out::Ready => {
                ui.out.set(Out::No);
                let ready = ui.ready.borrow_mut().take();
                if let Some((offer, taking)) = ready {
                    self.begin_drag(&offer, taking, event);
                }
                true
            }
            Out::Asked | Out::Dragging | Out::LetGo => true,
            Out::No
                if ui.phone_drag.get()
                    && ui.buttons.get() == BUTTON_PRIMARY
                    && !self.on_picture(self.convertPoint_fromView(event.locationInWindow(), None)) =>
            {
                ui.out.set(Out::Asked);
                ui.shared.link.send(wire::json(&json!({"t": "dragOut"})));
                true
            }
            _ => false,
        }
    }

    /// What the phone says the drag it handed over carries: its files start
    /// on their way here at once, and this Mac's own drag takes it on at the
    /// pointer's next move — or, the button let go before it could, the
    /// files go to Downloads.
    fn carry_out(&self, offer: Option<Offer>) {
        let ui = self.ivars();
        let was = ui.out.replace(Out::No);
        let Some(offer) = offer else {
            // Nothing to carry: the press goes on in the app, and is not handed over again.
            if was == Out::Asked {
                ui.out.set(Out::Refused);
            }
            return;
        };
        let say = self.noting();
        let taking = Taking::start(ui.shared.link.route(), &offer, "drag", Some(say.clone()));
        let label = ui.shared.label();
        if was == Out::Asked && NSEvent::pressedMouseButtons() & 1 != 0 {
            log::info!("apps: {label}: a drag of {} item(s) handed over, this Mac's own from the next move", offer.items.len());
            *ui.ready.borrow_mut() = Some((offer, taking));
            ui.out.set(Out::Ready);
        } else {
            log::info!("apps: {label}: a drag out of the window, let go of before this Mac's could start ({was:?})");
            into_downloads(taking, offer, say);
        }
    }

    /// The way to the phone went, and a drag there with it: no answer comes to
    /// what the phone was asked, and the pointer is the window's again. A drag
    /// that is this Mac's own already goes on.
    fn no_drag_of_the_phones(&self) {
        let ui = self.ivars();
        ui.phone_drag.set(false);
        if matches!(ui.out.get(), Out::Asked | Out::LetGo) {
            ui.out.set(Out::No);
        }
    }

    /// The window's note, as a taking of files says it.
    fn noting(&self) -> fetch::Note {
        let shared = self.ivars().shared.clone();
        Arc::new(move |text, busy| shared.note(text, busy))
    }

    /// This Mac's own drag of what the phone handed over, from `event` — a
    /// drag of the mouse, as AppKit wants one begun: each file a promise —
    /// Finder, Mail, Messages and the rest ask for it as it is dropped, and
    /// it is written there from the phone's copy in `taking`, on its way
    /// already — and text as text.
    fn begin_drag(&self, offer: &Offer, taking: Arc<Taking>, event: &NSEvent) {
        let ui = self.ivars();
        let say = self.noting();
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let mut items: Vec<Retained<NSDraggingItem>> = Vec::new();
        let mut promised = Vec::new();
        for (i, item) in offer.items.iter().enumerate() {
            let writer: Retained<ProtocolObject<dyn NSPasteboardWriting>> = if item.file {
                let file = PhoneFile::new(Promise { taking: taking.clone(), i, name: item.name.clone(), say: say.clone() });
                let provider = NSFilePromiseProvider::initWithFileType_delegate(
                    NSFilePromiseProvider::alloc(),
                    &NSString::from_str(file_type(&item.mime, &item.name)),
                    ProtocolObject::from_ref(&*file),
                );
                promised.push(file);
                ProtocolObject::from_retained(provider)
            } else if let Some(text) = &item.text {
                ProtocolObject::from_retained(NSString::from_str(text))
            } else {
                continue;
            };
            let dragging = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), &writer);
            // A small stack of icons under the pointer, as Finder shows several files.
            let k = items.len().min(4) as f64;
            let frame = NSRect::new(NSPoint::new(at.x - 24.0 + 6.0 * k, at.y - 24.0 - 6.0 * k), NSSize::new(48.0, 48.0));
            let icon = icon_of(item);
            unsafe { dragging.setDraggingFrame_contents(frame, Some(&icon)) };
            items.push(dragging);
        }
        if items.is_empty() {
            return;
        }
        log::info!("apps: {}: this Mac's drag of {} item(s) begins", ui.shared.label(), items.len());
        PROMISED.replace(promised);
        ui.out.set(Out::Dragging);
        let session =
            self.beginDraggingSessionWithItems_event_source(&NSArray::from_retained_slice(&items), event, ProtocolObject::from_ref(self));
        // Dropped nowhere, it does not fly back into the window it left.
        session.setAnimatesToStartingPositionsOnCancelOrFail(false);
    }

    /// This Mac's drag is over, wherever it went: the press it began as is
    /// let go of on the phone too, which takes the pointer again.
    fn drag_out_ended(&self, at: NSPoint, operation: NSDragOperation) {
        let ui = self.ivars();
        log::info!(
            "apps: {}: the drag out of the window ended{}",
            ui.shared.label(),
            if operation == NSDragOperation::None { ", taken by nothing" } else { ", dropped" }
        );
        ui.out.set(Out::No);
        ui.buttons.set(0);
        ui.control_click.set(false);
        let p = match self.window() {
            Some(w) => view_point(&w, self, at),
            None => NSPoint::new(0.0, 0.0),
        };
        let (x, y) = self.at_display(p);
        if self.game_on().is_none() {
            ui.shared.link.send(wire::pointer(0, x, y, 0));
        }
    }

    /// The pointer at `p` in a full-screen window: at the top of the screen
    /// it brings the bar down, and off the bar for a moment it sends it back
    /// up. True if it is on the bar, which the app then does not see.
    fn track(&self, p: NSPoint) -> bool {
        let ui = self.ivars();
        if !ui.full_screen.get() {
            return false;
        }
        let size = self.bounds().size;
        let middle = size.width / 2.0;
        let on_handle = (p.x - middle).abs() < HANDLE_W / 2.0 && p.y >= size.height - HANDLE_H;
        if on_handle || p.y >= size.height - TOP_EDGE {
            self.bar_down(true);
        }
        if !ui.bar_down.get() {
            return false;
        }
        let left = ((size.width - BAR_W) / 2.0).round();
        let on = |margin: f64| p.x >= left - margin && p.x < left + BAR_W + margin && p.y >= size.height - BAR_H - margin;
        if on(BAR_NEAR) {
            self.keep_bar();
        } else {
            self.bar_up_soon(BAR_STAYS);
        }
        on(0.0)
    }

    /// The bar slides down, or back up out of sight.
    fn bar_down(&self, down: bool) {
        let ui = self.ivars();
        self.keep_bar();
        if ui.bar_down.replace(down) == down {
            return;
        }
        let Some(bar) = ui.bar.borrow().as_ref().map(|b| b.view.clone()) else { return };
        let size = self.bounds().size;
        let x = ((size.width - BAR_W) / 2.0).round();
        let up = NSPoint::new(x, size.height + 2.0);
        if down {
            bar.setFrameOrigin(up);
            bar.setHidden(false);
        }
        NSAnimationContext::beginGrouping();
        NSAnimationContext::currentContext().setDuration(0.15);
        // Its rounded top above the screen: only its lower corners show.
        bar.animator().setFrameOrigin(if down { NSPoint::new(x, size.height - BAR_H) } else { up });
        NSAnimationContext::endGrouping();
    }

    /// Whatever was to send the bar back up, does not.
    fn keep_bar(&self) {
        let ui = self.ivars();
        ui.bar_hide.set(ui.bar_hide.get() + 1);
        ui.bar_leaving.set(false);
    }

    /// The bar goes back up `after` this long, unless that is called off first.
    fn bar_up_soon(&self, after: Duration) {
        let ui = self.ivars();
        if !ui.bar_down.get() || ui.bar_leaving.replace(true) {
            return;
        }
        let (id, hide) = (ui.shared.id, ui.bar_hide.get());
        let Ok(when) = DispatchTime::try_from(after) else { return };
        let _ = DispatchQueue::main().after(when, move || {
            let Some(view) = OPEN.with(|o| o.borrow().get(&id).map(|p| p.view.clone())) else { return };
            let ui = view.ivars();
            if ui.bar_hide.get() != hide {
                return;
            }
            ui.bar_leaving.set(false);
            // Not from under an open menu: the bar is looked at again once it closes.
            if ui.menu.borrow().is_none() {
                view.bar_down(false);
            }
        });
    }

    /// The window is leaving full screen, or did not get there: the bar and its tab go at once.
    fn out_of_full_screen(&self) {
        let ui = self.ivars();
        ui.full_screen.set(false);
        self.keep_bar();
        ui.bar_down.set(false);
        if let Some(bar) = ui.bar.borrow().as_ref() {
            bar.view.setHidden(true);
        }
        if let Some(handle) = ui.handle.borrow().as_ref() {
            handle.setHidden(true);
        }
        self.place_note();
    }

    /// A note under the title bar, or none.
    fn show_note(&self, text: Option<&str>) {
        let ui = self.ivars();
        let shown = {
            let note = ui.note.borrow();
            let Some(note) = note.as_ref() else { return };
            if let Some(t) = text {
                note.text.setStringValue(&NSString::from_str(t));
            }
            note.view.setHidden(text.is_none());
            text.is_some()
        };
        if shown {
            self.place_note();
        }
    }

    /// The note's strip at the top, as tall as its lines — full screen, below
    /// where the bar comes down.
    fn place_note(&self) {
        let ui = self.ivars();
        let note = ui.note.borrow();
        let Some(note) = note.as_ref() else { return };
        if note.view.isHidden() {
            return;
        }
        let size = self.bounds().size;
        let w = (size.width - 2.0 * NOTE_PAD_X).max(40.0);
        note.text.setPreferredMaxLayoutWidth(w);
        let h = note.text.fittingSize().height.ceil();
        let strip_h = h + 2.0 * NOTE_PAD_Y;
        let below = if ui.full_screen.get() { BAR_H + 8.0 } else { 0.0 };
        note.view.setFrame(NSRect::new(NSPoint::new(0.0, size.height - below - strip_h), NSSize::new(size.width, strip_h)));
        note.text.setFrame(NSRect::new(NSPoint::new(NOTE_PAD_X, NOTE_PAD_Y), NSSize::new(w, h)));
    }

    /// The bar's tab, in the middle of the top, its rounded top above it.
    fn place_handle(&self) {
        if let Some(handle) = self.ivars().handle.borrow().as_ref() {
            let size = self.bounds().size;
            handle.setFrameOrigin(NSPoint::new(((size.width - HANDLE_W) / 2.0).round(), size.height - HANDLE_H));
        }
    }

    /// ⌘ with a key comes here before it is a key down, and the menus'
    /// shortcuts would take it next: the phone's, unless it is one that stays
    /// the Mac's. AppKit does not always send a view the key-up of a ⌘
    /// shortcut, so it goes as a press and a release at once.
    fn shortcut(&self, event: &NSEvent) -> bool {
        let Some(window) = self.window() else { return false };
        let mine = window.firstResponder().is_some_and(|r| std::ptr::eq(&*r, self.as_ref() as &NSResponder));
        let m = mods(event);
        if !window.isKeyWindow() || !mine || !m.command {
            return false;
        }
        let plain = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
        // ⌘G: game controls on and off, for an Android app that has them set up
        // (or has them on); elsewhere it goes to the app as Ctrl+G, as before. The key that
        // types g — by G's place only on a layout whose key there types no Latin letter.
        if let Some(g) = &self.ivars().shared.game {
            if game::keys::mac_is_g(&plain, event.keyCode()) && !(m.shift || m.option || m.control) && g.shortcut_is_ours() {
                if !event.isARepeat() {
                    g.toggle();
                }
                return true;
            }
        }
        if mk::stays_on_mac(&plain, m) {
            return false;
        }
        match mk::press(event.keyCode(), &plain, m) {
            mk::Press::Key(code, meta) => {
                if self.key(code, meta, event.isARepeat()) {
                    self.ivars().shared.link.send(wire::key(false, 0, code, meta));
                }
                true
            }
            _ => false,
        }
    }

    /// The ✕. A Linux window's asks the app, which may want to save first; the
    /// window goes when its X window does. A second ✕ soon after closes it
    /// here, for an app that does not answer.
    fn may_close(&self) -> bool {
        let shared = &self.ivars().shared;
        if shared.linux && !self.ivars().gone.get() {
            let mut asked = shared.asked_close.lock().unwrap();
            let again = asked.is_some_and(|at| at.elapsed() < Duration::from_secs(6));
            if !again {
                *asked = Some(Instant::now());
                shared.link.send(wire::json(&json!({"t": "close", "app": "ask"})));
                return false;
            }
        }
        true
    }

    /// The window is closing: its link goes, and so does everything it held.
    fn closed(&self) {
        let ui = self.ivars();
        if ui.closed.replace(true) {
            return;
        }
        // The mouse back from game controls, before anything else goes.
        self.capture(false);
        if self.stand().is_some() {
            gamepad::in_front(false);
        }
        let shared = &ui.shared;
        // An Android app's next window opens as this one closes.
        if let (false, Some(w)) = (shared.linux || self.stand().is_some(), self.window()) {
            shared.link.host().keep_shape(self.shape(&w));
        }
        shared.link.close(!ui.gone.get());
        // The layer is let go of here, on the main thread, not by the link's reader.
        drop(shared.feed.lock().unwrap().set_layer(None));
        if let Some(w) = self.window() {
            w.setDelegate(None);
        }
        // Closed from outside, with one of its menus open: that goes with it.
        if let Some(menu) = ui.menu.borrow().as_ref() {
            menu.cancelTrackingWithoutAnimation();
        }
        forget(shared.id);
        shared.link.event(Event::Closed);
    }

    /// Where an event is, on the phone's display.
    fn on_display(&self, event: &NSEvent) -> (u16, u16) {
        self.at_display(self.convertPoint_fromView(event.locationInWindow(), None))
    }

    /// A point in the view, on the phone's display.
    fn at_display(&self, p: NSPoint) -> (u16, u16) {
        let size = self.bounds().size;
        let shared = &self.ivars().shared;
        let s = shared.scale();
        if self.stand().is_some() {
            // The phone's own screen is where its picture is: full screen there is black beside that.
            let r = self.ivars().clip.frame();
            let area = ((r.size.width * s).round() as u32, (r.size.height * s).round() as u32);
            return shared.link.to_display((p.x - r.origin.x) * s, (r.origin.y + r.size.height - p.y) * s, area);
        }
        // A view counts from the bottom; the phone from the top.
        let area = *shared.area.lock().unwrap();
        shared.link.to_display(p.x * s, (size.height - p.y) * s, area)
    }

    /// The phone's touchpad's pointer at `p`, in the view, with `buttons` held (apps/pad.rs).
    fn pad_pointer(&self, p: NSPoint, buttons: u8) {
        let ui = self.ivars();
        if buttons != 0 && ui.buttons.get() == 0 {
            ui.caret.set(p);
        }
        let was = ui.buttons.replace(buttons);
        let (x, y) = self.at_display(p);
        // With game controls on, the pad's pointer is this Mac's: a tap on it is a finger where the pointer is.
        if let Some(g) = self.game_on() {
            if !g.captured() {
                g.event(GameEvent::Pointer { x, y });
                if (was ^ buttons) & BUTTON_PRIMARY != 0 {
                    g.event(GameEvent::Input { input: GameInput::Mouse(MouseButton::Left), down: buttons & BUTTON_PRIMARY != 0 });
                }
            }
            return;
        }
        ui.shared.link.send(wire::pointer(buttons, x, y, 0));
    }

    /// The phone's touchpad's wheel, at `p`.
    fn pad_scroll(&self, p: NSPoint, h: f64, v: f64) {
        if self.game_wheel(v) || self.game_on().is_some() {
            return;
        }
        let (x, y) = self.at_display(p);
        self.ivars().shared.link.send(wire::scroll(x, y, h as f32, v as f32, 0));
    }

    /// The phone's touchpad's pointer has left the picture.
    fn pad_leave(&self) {
        if self.ivars().buttons.get() == 0 && self.game_on().is_none() {
            self.ivars().shared.link.send(wire::json(&json!({"t": "leave"})));
        }
    }

    /// The phone's touchpad's Back.
    fn pad_back(&self) {
        let link = &self.ivars().shared.link;
        link.send(wire::key(true, 0, keys::code::BACK, 0));
        link.send(wire::key(false, 0, keys::code::BACK, 0));
    }

    /// Whether `p`, in the view, is on the picture.
    fn on_picture(&self, p: NSPoint) -> bool {
        if self.stand().is_some() {
            // Counted from the bottom, the top row is at the top edge.
            let r = self.ivars().clip.frame();
            return p.x >= r.origin.x
                && p.x < r.origin.x + r.size.width
                && p.y > r.origin.y
                && p.y <= r.origin.y + r.size.height;
        }
        let b = self.bounds();
        p.x >= 0.0 && p.y >= 0.0 && p.x < b.size.width && p.y < b.size.height
    }

    fn pointer(&self, event: &NSEvent) {
        // Game controls: the free pointer where it is, the taken one as how far it moved.
        if let Some(g) = self.game_on() {
            if self.ivars().captured.get() {
                g.event(GameEvent::Delta { dx: event.deltaX() as f32, dy: event.deltaY() as f32 });
            } else {
                let (x, y) = self.on_display(event);
                g.event(GameEvent::Pointer { x, y });
            }
            return;
        }
        if self.stand().is_some() {
            // A finger is there only while it is down.
            if self.finger_is_down() {
                self.finger(event);
            }
            return;
        }
        let (x, y) = self.on_display(event);
        let link = &self.ivars().shared.link;
        link.send(wire::pointer(self.ivars().buttons.get(), x, y, mods(event).meta()));
    }

    fn press(&self, event: &NSEvent, bit: u8, down: bool) {
        if self.is_for_phone(bit, down) {
            return self.touch(event, bit, down);
        }
        let ui = self.ivars();
        if down {
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            ui.caret.set(p);
            ui.buttons.set(ui.buttons.get() | bit);
        } else {
            if ui.buttons.get() & bit == 0 {
                return;
            }
            ui.buttons.set(ui.buttons.get() & !bit);
        }
        if let Some(g) = self.game_on() {
            let button = match bit {
                BUTTON_PRIMARY => MouseButton::Left,
                BUTTON_SECONDARY => MouseButton::Right,
                _ => MouseButton::Middle,
            };
            // A click with the pointer free is a finger where it is: full screen that may be on the
            // black beside the phone's picture, where it touches nothing.
            let beside = self.stand().is_some() && !g.captured() && !self.on_picture(self.convertPoint_fromView(event.locationInWindow(), None));
            if !(down && beside && button == MouseButton::Left) {
                self.game_button(&g, button, down, Some(event));
            }
            return;
        }
        // Pressed for controls that have gone off since, the phone's own screen never heard of it.
        if self.stand().is_none() {
            self.pointer(event);
        }
    }

    /// A mouse button for game controls: a left click with the pointer free is
    /// a finger where it is; any other button, or any while the pointer is
    /// taken, its control's if it has one, else nothing.
    fn game_button(&self, g: &game::Session, button: MouseButton, down: bool, event: Option<&NSEvent>) {
        let input = GameInput::Mouse(button);
        if button == MouseButton::Left && !g.captured() {
            if let Some(e) = event {
                let (x, y) = self.on_display(e);
                g.event(GameEvent::Pointer { x, y });
            }
            g.event(GameEvent::Input { input, down });
        } else if g.captured() || g.takes(input) {
            g.event(GameEvent::Input { input, down });
        }
    }

    /// A mouse's third button is its middle one; its side buttons are Back and
    /// Forward, as a real mouse's are on Android.
    fn other(&self, event: &NSEvent, down: bool) {
        if let (Some(g), 3 | 4) = (self.game_on(), event.buttonNumber()) {
            let button = if event.buttonNumber() == 3 { MouseButton::Back } else { MouseButton::Forward };
            self.game_button(&g, button, down, None);
            return;
        }
        match event.buttonNumber() {
            2 => self.press(event, BUTTON_TERTIARY, down),
            3 => self.side_button(BUTTON_KEYS + 3, keys::code::BACK, down),
            4 => self.side_button(BUTTON_KEYS + 4, keys::code::FORWARD, down),
            _ => {}
        }
    }

    /// One of a mouse's side buttons as the key it is, held with the keyboard's and let go with them.
    fn side_button(&self, button: u16, code: u16, down: bool) {
        let held = &self.ivars().keys_down;
        if down {
            if self.key(code, 0, false) {
                held.borrow_mut().insert(button, code);
            }
        } else if held.borrow_mut().remove(&button).is_some() {
            self.ivars().shared.link.send(wire::key(false, 0, code, 0));
        }
    }

    /// A key down on the phone. False if it does not go there, and nor may its release.
    fn key(&self, code: u16, meta: u32, repeat: bool) -> bool {
        if !self.answers() {
            return false;
        }
        let ui = self.ivars();
        let link = &ui.shared.link;
        if code == keys::code::V && meta & keys::meta::CTRL != 0 {
            // ⌘V: what this Mac copied reaches the phone first. Where that does not go to a
            // phone the window says so, and neither the key nor its repeats do.
            if !repeat {
                ui.pastes.set(link.hand_clipboard_over());
            }
            if !ui.pastes.get() {
                return false;
            }
        }
        link.send(wire::key(true, repeat as u8, code, meta));
        true
    }

    /// A key of the phone's pressed and let go: what a menu does.
    fn key_once(&self, code: u16, meta: u32) {
        if self.key(code, meta, false) {
            self.ivars().shared.link.send(wire::key(false, 0, code, meta));
        }
    }

    /// What the app copies now comes to this Mac's clipboard, and the window says so.
    fn copy(&self) {
        if self.answers() {
            let shared = self.ivars().shared.clone();
            shared.link.host().copying(shared.clone());
            self.key_once(keys::code::C, keys::meta::CTRL);
        }
    }

    fn paste(&self) {
        self.key_once(keys::code::V, keys::meta::CTRL);
    }

    fn type_text(&self, text: &str) {
        // Not control characters, nor the private ones AppKit names keys by
        // (F13, Clear…), which no layout types.
        let text: String = text.chars().filter(|c| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c)).collect();
        if !text.is_empty() && self.answers() {
            self.ivars().shared.link.send(wire::text(&text));
        }
    }

    // ── in front, and not ──

    /// The window is the one the person uses again. The phone hears so before
    /// `front` is set, which is what lets a game controller's report go to it
    /// (gamepad.rs): a report never comes to the phone ahead of the window's focus.
    fn front_again(&self) {
        let shared = &self.ivars().shared;
        // Key behind the lock screen is in front of nobody: the unlock brings it back (front_maybe_again).
        if shared.front.load(Ordering::SeqCst) || SCREEN_LOCKED.load(Ordering::SeqCst) {
            return;
        }
        shared.link.in_front();
        shared.link.send(wire::json(&json!({"t": "focus"})));
        shared.front.store(true, Ordering::SeqCst);
        // Game controllers are read for an app's window while it is open; for the phone's screen only in front.
        if self.stand().is_some() {
            gamepad::in_front(true);
        }
    }

    /// The window is not the one the person uses — another has the keyboard,
    /// the screen locked, the Mac went to sleep: everything held is let go on
    /// the phone, game controls' fingers and controllers included, and the mouse
    /// is given back.
    fn front_lost(&self) {
        let ui = self.ivars();
        ui.shared.front.store(false, Ordering::SeqCst);
        if self.stand().is_some() {
            gamepad::in_front(false);
        }
        self.capture(false);
        ui.game_keys.borrow_mut().clear();
        if let Some(g) = &ui.shared.game {
            g.blur();
        }
        self.let_go_of_pinch();
        let link = &ui.shared.link;
        for (_, code) in ui.keys_down.borrow_mut().drain() {
            link.send(wire::key(false, 0, code, 0));
        }
        link.send(wire::json(&json!({"t": "blur"})));
    }

    /// The screen was unlocked, the Mac woke, this app is active again: in front
    /// again if the window still has the keyboard.
    fn front_maybe_again(&self) {
        let mtm = self.mtm();
        // Awake behind the lock screen, the window is key and the app active, in front of nobody.
        if SCREEN_LOCKED.load(Ordering::SeqCst) {
            return;
        }
        if self.window().is_some_and(|w| w.isKeyWindow()) && NSApplication::sharedApplication(mtm).isActive() {
            self.front_again();
        }
    }

    // ── game controls (apps/game) ──

    /// The window's game controls, while they are on.
    fn game_on(&self) -> Option<Arc<game::Session>> {
        self.ivars().shared.game.as_ref().filter(|g| g.is_on()).cloned()
    }

    /// The controls' held keys checked against the keyboard's own state, a few
    /// times a second while any is held: a key whose release went elsewhere — to
    /// the lock screen, to a menu — is let go. A key the keyboard's state never
    /// showed down is left to its own release.
    fn reconcile(&self) {
        let ui = self.ivars();
        ui.reconciling.set(false);
        let up = game::released(&mut *ui.game_keys.borrow_mut(), |k| Some(key_is_down(k)));
        for kvk in up {
            log::info!("game: {}: a held key's release never came; it is let go", ui.shared.label());
            self.game_let_go(kvk);
        }
        self.reconcile_soon();
    }

    /// The next look at the keyboard's state, if a key is held and none is due.
    fn reconcile_soon(&self) {
        let ui = self.ivars();
        if ui.game_keys.borrow().is_empty() || ui.reconciling.replace(true) {
            return;
        }
        let id = ui.shared.id;
        if let Ok(when) = DispatchTime::try_from(game::RECONCILE_EVERY) {
            let _ = DispatchQueue::main().after(when, move || with_window(id, |_, v| v.reconcile()));
        }
    }

    /// A menu of the window's own closed: its loop had the keyboard. Keys let go
    /// meanwhile are let go now; those the keyboard's state cannot speak for, too.
    fn after_menu(&self) {
        let ui = self.ivars();
        let mut up = game::released(&mut *ui.game_keys.borrow_mut(), |k| Some(key_is_down(k)));
        let unknown: Vec<u16> = ui.game_keys.borrow().iter().filter(|(_, seen)| !**seen).map(|(k, _)| *k).collect();
        for k in &unknown {
            ui.game_keys.borrow_mut().remove(k);
        }
        up.extend(unknown);
        for kvk in up {
            self.game_let_go(kvk);
        }
    }

    /// A game key's let-go, to the controls, its press having been theirs.
    fn game_let_go(&self, kvk: u16) {
        if let (Some(g), Some(k)) = (&self.ivars().shared.game, game::keys::from_mac(kvk)) {
            g.event(GameEvent::Input { input: GameInput::Key(k), down: false });
        }
    }

    /// A key down for game controls: F8 alone turns them on and off; while
    /// they are on, Esc gives back a taken mouse, and a key a control has is
    /// that control's, once however long it is held. True if it was theirs.
    fn game_key_down(&self, event: &NSEvent) -> bool {
        let ui = self.ivars();
        let Some(g) = ui.shared.game.clone() else { return false };
        let kvk = event.keyCode();
        if ui.game_keys.borrow().contains_key(&kvk) {
            return true; // its repeat
        }
        let m = mods(event);
        if m.command {
            return false; // ⌘ is never a game key
        }
        // F8 is the controls' only where this game has them set up (else the app's), and then never reaches the app.
        if kvk == MAC_F8 && g.shortcut_is_ours() {
            if !event.isARepeat() {
                g.toggle();
            }
            return true;
        }
        // A key that went to the phone before the controls came on lets go there too.
        if !g.is_on() || ui.keys_down.borrow().contains_key(&kvk) {
            return false;
        }
        let Some(k) = game::keys::from_mac(kvk) else { return false };
        let input = GameInput::Key(k);
        if (k == game::keys::ESCAPE && g.captured()) || g.takes(input) {
            ui.game_keys.borrow_mut().insert(kvk, key_is_down(kvk));
            self.reconcile_soon();
            if !event.isARepeat() {
                g.event(GameEvent::Input { input, down: true });
            }
            return true;
        }
        false
    }

    /// A key's let-go: the game controls', if its press was.
    fn game_key_up(&self, kvk: u16) -> bool {
        if self.ivars().game_keys.borrow_mut().remove(&kvk).is_none() {
            return false;
        }
        self.game_let_go(kvk);
        true
    }

    /// Shift, Control or Option went down or up: which one is the event's key
    /// code, and whether it is down now the modifiers' device bits. A game
    /// control's, while they are on. ⌘ never is.
    fn game_flags(&self, event: &NSEvent) -> bool {
        let ui = self.ivars();
        let Some(g) = ui.shared.game.clone() else { return false };
        let kvk = event.keyCode();
        // NX_DEVICE*KEYMASK: which of the two keys of each kind is held.
        let mask: NSUInteger = match kvk {
            0x38 => 0x02,   // left Shift
            0x3C => 0x04,   // right Shift
            0x3B => 0x01,   // left Control
            0x3E => 0x2000, // right Control
            0x3A => 0x20,   // left Option
            0x3D => 0x40,   // right Option
            _ => return false,
        };
        let down = event.modifierFlags().0 & mask != 0;
        if !down {
            return self.game_key_up(kvk);
        }
        let Some(k) = game::keys::from_mac(kvk) else { return false };
        if !g.takes(GameInput::Key(k)) || ui.game_keys.borrow().contains_key(&kvk) {
            return false;
        }
        ui.game_keys.borrow_mut().insert(kvk, key_is_down(kvk));
        self.reconcile_soon();
        g.event(GameEvent::Input { input: GameInput::Key(k), down: true });
        true
    }

    /// The wheel, `v` notches up (fractions for a trackpad), while game
    /// controls are on: a control's tap for each whole notch, if one has the
    /// wheel; nothing reaches the app either way. False while they are off.
    fn game_wheel(&self, v: f64) -> bool {
        let Some(g) = self.game_on() else { return false };
        let ui = self.ivars();
        let mut acc = ui.wheel.get() + v;
        while acc.abs() >= 1.0 {
            let way = if acc > 0.0 { WheelWay::Up } else { WheelWay::Down };
            acc -= acc.signum();
            let input = GameInput::Wheel(way);
            if g.takes(input) {
                g.event(GameEvent::Input { input, down: true });
                g.event(GameEvent::Input { input, down: false });
            }
        }
        ui.wheel.set(acc);
        true
    }

    /// The pointer taken for looking around — hidden, held in the middle of
    /// the picture, its movement coming as deltas — or given back where it
    /// was. Once each way: hiding and showing the cursor are counted.
    /// A taken pointer held in the middle of the picture, where the window is
    /// now: a window moved or resized under it would leave it — hidden — over
    /// whatever is there, and a click would land there. Nothing while not taken.
    fn recentre(&self) {
        let ui = self.ivars();
        if !ui.captured.get() {
            return;
        }
        if let Some(w) = self.window() {
            let c = ui.clip.frame();
            let mid = NSPoint::new(c.origin.x + c.size.width / 2.0, c.origin.y + c.size.height / 2.0);
            warp(w.convertPointToScreen(self.convertPoint_toView(mid, None)), self.mtm());
        }
    }

    fn capture(&self, on: bool) {
        let ui = self.ivars();
        // A taking that was on its way as the window closed: never a pointer hidden by a window that is gone.
        if on && ui.closed.get() {
            return;
        }
        // Only for the window that has the keyboard, in the app that is active:
        // anywhere else Esc could not reach it. A right press on a window
        // behind reaches its view without making it key.
        let mtm = self.mtm();
        if on && !(self.window().is_some_and(|w| w.isKeyWindow()) && NSApplication::sharedApplication(mtm).isActive()) {
            log::info!(
                "game: {}: the mouse is not taken: this window is not the one in use (key window {}, app active {})",
                ui.shared.label(),
                self.window().is_some_and(|w| w.isKeyWindow()),
                NSApplication::sharedApplication(mtm).isActive()
            );
            if let Some(g) = &ui.shared.game {
                g.blur();
            }
            return;
        }
        if ui.captured.replace(on) == on {
            return;
        }
        if on {
            ui.captured_from.set(Some(NSEvent::mouseLocation()));
            self.recentre();
            let _ = objc2_core_graphics::CGAssociateMouseAndMouseCursorPosition(false);
            NSCursor::hide();
            log::info!("game: {}: the mouse is taken for looking around", ui.shared.label());
        } else {
            // Put back first, then joined to the mouse again, as SDL and GLFW
            // do: the other way round leaves the pointer still for a moment.
            if let Some(p) = ui.captured_from.take() {
                warp(p, mtm);
            }
            let _ = objc2_core_graphics::CGAssociateMouseAndMouseCursorPosition(true);
            NSCursor::unhide();
            log::info!("game: {}: the mouse is given back", ui.shared.label());
        }
    }
}

/// Carbon's kVK_F8: game controls on and off.
const MAC_F8: u16 = 0x64;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// Whether `key` is down now in the state `source` names.
    fn CGEventSourceKeyState(source: i32, key: u16) -> bool;
    /// This login session's own description (a CFDictionary, ours to release), or null outside one.
    fn CGSessionCopyCurrentDictionary() -> *const std::ffi::c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const std::ffi::c_void);
}

/// Whether this session's screen is locked now, as the session itself says
/// (`CGSSessionScreenIsLocked`): what an app started behind a locked screen
/// knows before any lock or unlock is said.
fn screen_locked_now() -> bool {
    unsafe {
        let d = CGSessionCopyCurrentDictionary();
        if d.is_null() {
            return false;
        }
        // A CFDictionary is an NSDictionary.
        let dict = &*(d as *const AnyObject);
        let v: Option<Retained<AnyObject>> = msg_send![dict, objectForKey: ns_string!("CGSSessionScreenIsLocked")];
        let locked = v.is_some_and(|v| {
            let b: bool = msg_send![&*v, boolValue];
            b
        });
        CFRelease(d);
        locked
    }
}

/// Whether a key is down now, as the keyboard itself has it
/// (kCGEventSourceStateHIDSystemState): not as the app's events say, which
/// miss a release that went to the lock screen or a menu.
fn key_is_down(kvk: u16) -> bool {
    const HID_SYSTEM_STATE: i32 = 1;
    unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, kvk) }
}

/// The screen is locked (com.apple.screenIsLocked, until screenIsUnlocked): no
/// window is in front of anyone, though one may be key behind the lock screen
/// after the Mac wakes.
static SCREEN_LOCKED: AtomicBool = AtomicBool::new(false);

/// The screen locking, the Mac going to sleep, another user's session, this
/// app no longer active: as the window losing the keyboard, for every phone
/// window that has it; and the other way when they end. Watched once, for the
/// app's life (doc/game-mode.md, "When a key's release never comes").
fn watch_the_session() {
    use block2::RcBlock;
    use objc2_foundation::NSOperationQueue;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Locked already, before any lock was said: nobody is in front until the unlock.
        if screen_locked_now() {
            SCREEN_LOCKED.store(true, Ordering::SeqCst);
            log::info!("apps: the screen is locked; the windows are in front of nobody until it is unlocked");
        }
        // `lock`: the screen's own lock and unlock, which also say whether anyone is in front at all.
        let each = |lost: bool, lock: bool| {
            move |_: std::ptr::NonNull<NSNotification>| {
                if lock {
                    SCREEN_LOCKED.store(lost, Ordering::SeqCst);
                }
                let views: Vec<Retained<AppView>> = OPEN.with(|o| o.borrow().values().map(|p| p.view.clone()).collect());
                for v in views {
                    if lost {
                        if v.ivars().shared.front.load(Ordering::SeqCst) {
                            v.front_lost();
                        }
                    } else {
                        v.front_maybe_again();
                    }
                }
            }
        };
        let watch = |center: &AnyObject, name: &NSString, lost: bool| {
            let lock = name.to_string().starts_with("com.apple.screenIs");
            let block = RcBlock::new(each(lost, lock));
            let queue = NSOperationQueue::mainQueue();
            let token: Option<Retained<AnyObject>> = unsafe {
                msg_send![center, addObserverForName: name, object: std::ptr::null::<AnyObject>(), queue: &*queue, usingBlock: &*block]
            };
            // Kept for the app's life: the center holds the block until the token is removed.
            std::mem::forget(token);
        };
        unsafe {
            let distributed: Retained<AnyObject> = msg_send![objc2::class!(NSDistributedNotificationCenter), defaultCenter];
            watch(&distributed, ns_string!("com.apple.screenIsLocked"), true);
            watch(&distributed, ns_string!("com.apple.screenIsUnlocked"), false);
            let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
            watch(&workspace, objc2_app_kit::NSWorkspaceWillSleepNotification, true);
            watch(&workspace, objc2_app_kit::NSWorkspaceDidWakeNotification, false);
            watch(&workspace, objc2_app_kit::NSWorkspaceScreensDidSleepNotification, true);
            watch(&workspace, objc2_app_kit::NSWorkspaceScreensDidWakeNotification, false);
            watch(&workspace, objc2_app_kit::NSWorkspaceSessionDidResignActiveNotification, true);
            watch(&workspace, objc2_app_kit::NSWorkspaceSessionDidBecomeActiveNotification, false);
            let app: Retained<AnyObject> = msg_send![objc2::class!(NSNotificationCenter), defaultCenter];
            watch(&app, objc2_app_kit::NSApplicationDidResignActiveNotification, true);
            watch(&app, objc2_app_kit::NSApplicationDidBecomeActiveNotification, false);
        }
    });
}

/// A drag let go of before this Mac's own could carry it: its files into
/// Downloads, off the main thread, and the window says where.
fn into_downloads(taking: Arc<Taking>, offer: Offer, say: fetch::Note) {
    if offer.files().next().is_none() {
        return;
    }
    std::thread::spawn(move || {
        let said = fetch::into_downloads(&taking, &offer);
        say(Some(said), false);
    });
}

/// One file of a drag carried out of a window: promised to whatever it is
/// dropped on, and written there from the phone's copy as that arrives.
struct Promise {
    taking: Arc<Taking>,
    i: usize,
    name: String,
    say: fetch::Note,
}

thread_local! {
    /// What the last drag carried out promised its files with: a receiver holds
    /// them weakly, and asks for each as it is dropped, when the window it came
    /// from may be closed already. Main thread only.
    static PROMISED: RefCell<Vec<Retained<PhoneFile>>> = const { RefCell::new(Vec::new()) };

    /// Where promised files are written as they are dropped: a queue of
    /// their own, off the main thread, since a write waits for the phone.
    static PROMISES: Retained<NSOperationQueue> = {
        let q = NSOperationQueue::new();
        q.setQualityOfService(NSQualityOfService::UserInitiated);
        q
    };
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass that this breaks; a promise has no Drop of its own.
    #[unsafe(super(NSObject))]
    #[name = "OpenAndroidDeXPhoneFile"]
    #[ivars = Promise]
    struct PhoneFile;

    unsafe impl NSObjectProtocol for PhoneFile {}

    unsafe impl NSFilePromiseProviderDelegate for PhoneFile {
        #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
        fn file_name(&self, _provider: &NSFilePromiseProvider, _file_type: &NSString) -> Retained<NSString> {
            NSString::from_str(&fetch::safe_name(&self.ivars().name))
        }

        /// On the promises' own queue: it waits for the file to come from the phone.
        #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
        fn write_promise(
            &self,
            _provider: &NSFilePromiseProvider,
            url: &NSURL,
            done: &block2::DynBlock<dyn Fn(*mut NSError)>,
        ) {
            let p = self.ivars();
            // Until it is all there: the window may be closed before.
            let way = underway::begin();
            let written = match url.path() {
                None => Err("there was nowhere to write it".to_string()),
                Some(to) => p
                    .taking
                    .wait(p.i, Duration::from_secs(600))
                    .and_then(|from| put_there(&from, Path::new(&to.to_string()), &way).map_err(|e| e.to_string())),
            };
            match written {
                Ok(()) => {
                    // Never by its name: the log is not for a person's files.
                    log::info!("apps: a file dragged out of its window, written where it was dropped");
                    done.call((std::ptr::null_mut(),))
                }
                Err(e) => {
                    log::warn!("apps: a file dragged out of its window: {e}");
                    let said = format!("{} couldn't be copied: {e}", fetch::short(&p.name));
                    way.went(&said);
                    (p.say)(Some(said), false);
                    let err = unsafe { NSError::errorWithDomain_code_userInfo(ns_string!("OpenAndroidDeX"), 1, None) };
                    done.call((Retained::as_ptr(&err) as *mut NSError,));
                }
            }
        }

        #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
        fn operation_queue(&self, _provider: &NSFilePromiseProvider) -> Retained<NSOperationQueue> {
            PROMISES.with(|q| q.clone())
        }
    }
);

impl PhoneFile {
    fn new(promise: Promise) -> Retained<Self> {
        let this = Self::alloc().set_ivars(promise);
        unsafe { msg_send![super(this), init] }
    }
}

/// The phone's file to where it was dropped. That is another disk perhaps,
/// where it takes minutes: as long as it grows there it is on its way.
fn put_there(from: &Path, to: &Path, way: &Underway) -> std::io::Result<()> {
    let (copying, copied) = mpsc::channel::<()>();
    std::thread::scope(|s| {
        s.spawn(move || {
            let mut size = 0;
            while copied.recv_timeout(Duration::from_secs(1)) == Err(mpsc::RecvTimeoutError::Timeout) {
                let now = std::fs::metadata(to).map_or(0, |m| m.len());
                if now != size {
                    size = now;
                    way.moved();
                }
            }
        });
        let done = std::fs::copy(from, to).map(|_| ());
        drop(copying);
        done
    })
}

/// A file's type as a Mac names it, for those whose receivers care — Photos
/// takes pictures and films only; anything else is data.
fn file_type(mime: &str, name: &str) -> &'static str {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match (mime, ext.as_str()) {
        ("image/jpeg", _) | (_, "jpg" | "jpeg") => "public.jpeg",
        ("image/png", _) | (_, "png") => "public.png",
        ("image/heic" | "image/heif", _) | (_, "heic" | "heif") => "public.heic",
        ("image/gif", _) | (_, "gif") => "com.compuserve.gif",
        ("image/webp", _) | (_, "webp") => "org.webmproject.webp",
        ("video/mp4", _) | (_, "mp4") => "public.mpeg-4",
        ("video/quicktime", _) | (_, "mov") => "com.apple.quicktime-movie",
        ("video/3gpp", _) | (_, "3gp") => "public.3gpp",
        ("audio/mpeg", _) | (_, "mp3") => "public.mp3",
        ("audio/mp4" | "audio/aac", _) | (_, "m4a") => "public.mpeg-4-audio",
        ("application/pdf", _) | (_, "pdf") => "com.adobe.pdf",
        ("application/zip", _) | (_, "zip") => "public.zip-archive",
        ("text/plain", _) | (_, "txt") => "public.plain-text",
        (m, _) if m.starts_with("image/") => "public.image",
        (m, _) if m.starts_with("video/") => "public.movie",
        (m, _) if m.starts_with("audio/") => "public.audio",
        _ => "public.data",
    }
}

/// What an item looks like while it is dragged: the Mac's own icon for its kind.
fn icon_of(item: &fetch::Item) -> Retained<NSImage> {
    let ext = if item.file {
        Path::new(&item.name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        "txt".into()
    };
    // iconForContentType: wants UniformTypeIdentifiers' types; this gives the same icons.
    #[allow(deprecated)]
    NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(&ext))
}

/// The files a drag carries, as paths. Finder hands over references to them
/// (file:///.file/id=…), which are made paths again here.
fn dropped_paths(sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    let board = sender.draggingPasteboard();
    let Some(items) = board.pasteboardItems() else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let url = item.stringForType(unsafe { NSPasteboardTypeFileURL })?;
            let path = NSURL::URLWithString(&url)?.filePathURL()?.path()?;
            Some(PathBuf::from(path.to_string()))
        })
        .collect()
}

/// What AppKit's text input hands over: an NSString or an NSAttributedString.
fn text_of(string: &AnyObject) -> String {
    if let Some(s) = string.downcast_ref::<NSAttributedString>() {
        return s.string().to_string();
    }
    string.downcast_ref::<NSString>().map(|s| s.to_string()).unwrap_or_default()
}

fn mods(event: &NSEvent) -> mk::Mods {
    let f = event.modifierFlags();
    mk::Mods {
        shift: f.contains(NSEventModifierFlags::Shift),
        control: f.contains(NSEventModifierFlags::Control),
        option: f.contains(NSEventModifierFlags::Option),
        command: f.contains(NSEventModifierFlags::Command),
        caps: f.contains(NSEventModifierFlags::CapsLock),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_session_says_whether_its_screen_is_locked() {
        // Whatever it says: read without a fault, its dictionary released (objc2 checks the types in a debug build).
        let _ = super::screen_locked_now();
    }
}
