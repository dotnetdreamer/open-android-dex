//! The phone's half of the app windows, kept running: its process, and the
//! one connection that is the phone's as a whole (doc/apps-on-pc.md).
//!
//! One server per phone, started once — the window daemon's dex under
//! `app_process` as the shell, `AppServer` — and told to stop when this app
//! is done with it, every app on its displays going back to the phone. The
//! shell that started it closing is not that: the cable may have been
//! pulled with Wi-Fi still there, and the server waits for this computer to
//! come back another way — its control connection made again over Wi-Fi
//! ([`ensure`] adopts it), its windows taken back by their keys (link.rs). It
//! is started as soon as the Apps page is looked at, so the JVM it is (over a
//! second to start on a Galaxy A13) is up before anyone clicks; opening an app
//! after that costs a display, a launch and an encoder.
//!
//! The small program that shows a phone's own screen has a server of its own
//! beside this app's, by the same code ([`Program`] is whichever of the two
//! this runs in): each knows only the windows it opened.
//!
//! The control connection carries the list of apps, their icons, the
//! clipboard, where the phone's sound plays, the phone's clock, and its
//! notifications while this computer shows them (notifications/mod.rs) —
//! for which a server is started on its own, without the warm-up a window
//! wants ([`ensure_quietly`]), and stopped again when they go off unless the
//! Apps page has used it meanwhile ([`retire`]) or "Send to computer" and the
//! photos hold it (send/mod.rs, [`release_send`]). The phone listens for the
//! connection that asked, and stops when it goes: a connection made again is
//! a new one ([`Server::connection`]), asked again. Requests on it are one at a time.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::around::Program;
use super::sound::{self, Output, PhoneSound};
use super::{adbsock, wire};

/// Where the dex runs from on the phone: a name of its own, never the window
/// daemon's `wmd.dex`, which a running daemon has open; and with what is in it
/// for a last name ([`phone_dex`]), so that one glance says whether the phone
/// has this build's already, and a server still running keeps the copy it
/// started with.
const PHONE_DEX: &str = "/data/local/tmp/oadx-apps";
/// What the phone says when it does not have it yet.
const NO_DEX: &str = "oadx: not here yet";
/// What the server gets to come up: its JVM, cold, on a slow phone.
const READY_TIMEOUT: Duration = Duration::from_secs(12);
/// A request on the control connection that gets no answer in this long has none coming.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
/// What opening a Linux app waits to hear: the launcher answers within its main thread's 5 s.
const LINUX_RUN_TIMEOUT: Duration = Duration::from_secs(8);
/// Pinning the phone's sound is one call to its audio service.
const ROUTE_TIMEOUT: Duration = Duration::from_secs(5);
/// So is muting it; an unmute that waits for the capture answers before it waits.
const MUTE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the phone said about itself.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub sdk: u32,
    pub release: String,
    pub model: String,
    pub manufacturer: String,
    /// Whether a window's display can hold the keyboard before it is clicked.
    pub trusted: bool,
    /// Each window keeps its own focus (Android 14): two windows typed into in turn both keep theirs.
    pub own_focus: bool,
}

enum Answer {
    Apps(Vec<Value>),
    Linux(Value),
    LinuxRan(Value),
    Icon(String, Vec<u8>),
    IconsDone,
    Routed(Value),
    Muted(Value),
}

pub struct Server {
    pub socket: String,
    pub hello: Hello,
    /// The phone it runs on, by its `ro.serialno`: whichever way it is reached.
    pub phone: String,
    /// Every adb serial this computer has reached it by: what [`running`] finds it by.
    ways: Mutex<HashSet<String>>,
    /// The shell it runs in: "stop" said there is this computer done with the server.
    shell: Mutex<Option<TcpStream>>,
    control: Mutex<TcpStream>,
    answers: Mutex<Receiver<Answer>>,
    /// What a control connection made again hands the answers it reads to.
    answer_tx: Mutex<Sender<Answer>>,
    /// One request at a time on the control connection.
    asking: Mutex<()>,
    /// Its control connection is up.
    alive: Arc<AtomicBool>,
    /// Which control connection is the server's: the reader of one replaced
    /// ends quietly. Changed only with `control` held, so what is sent there
    /// and which connection took it agree.
    control_gen: Arc<AtomicU64>,
    /// The phone's text last handed over either way, so neither side gets its own back.
    pub clip_last: Arc<Mutex<String>>,
    /// What the phone last said of its sound outputs: it says so as they come and go.
    sound: Arc<Mutex<Option<PhoneSound>>>,
    /// The windows' Mute is on for the phone (sound.rs), as the phone last
    /// said it — in an answer, or in a word of its sound, for it lifts the
    /// Mute by itself. Written by the control connection's reader alone.
    muted: Arc<AtomicBool>,
    /// The Apps page or a window has used it, not only the phone's
    /// notifications: what the phone copies comes to this computer only then,
    /// as it did before notifications started a server of their own.
    for_apps: Arc<AtomicBool>,
    /// "Send to computer" or the phone's photos have it (send/mod.rs): one more
    /// reason beside the Apps page's and the notifications' to keep it running.
    for_send: Arc<AtomicBool>,
}

impl Server {
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Used by the Apps page or a window, not only by the phone's notifications.
    pub fn for_apps(&self) -> bool {
        self.for_apps.load(Ordering::SeqCst)
    }

    /// Kept for "Send to computer" and the photos, or no longer.
    pub fn hold_for_send(&self, on: bool) {
        self.for_send.store(on, Ordering::SeqCst);
    }

    pub fn for_send(&self) -> bool {
        self.for_send.load(Ordering::SeqCst)
    }

    /// Which of its control connections is up now: the first is 0, and each
    /// made again (the cable pulled, Wi-Fi still there) is one more.
    pub fn connection(&self) -> u64 {
        self.control_gen.load(Ordering::SeqCst)
    }

    /// The server is reached by `serial` too: a window's connection goes that way.
    pub fn reached_by(&self, serial: &str) {
        self.ways.lock().unwrap().insert(serial.to_string());
    }

    fn reaches(&self, serial: &str) -> bool {
        self.ways.lock().unwrap().contains(serial)
    }

    /// The windows' Mute is on for the phone.
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }

    /// The control connection made again, over `serial`: the server outlived
    /// the way its last one took (the cable pulled) and waits for this computer.
    fn reconnect_control(&self, program: &Program, serial: &str) -> Result<(), String> {
        let mut control = adbsock::connect(serial, &self.socket)?;
        control
            .write_all(&wire::json(&json!({"t": "control"})))
            .map_err(|e| format!("the phone's app server: {e}"))?;
        let _ = control.set_read_timeout(Some(Duration::from_secs(5)));
        match wire::read(&mut control) {
            Ok(Some(m)) if m.kind == wire::JSON => {}
            _ => return Err("the phone's app server did not say hello".into()),
        }
        let _ = control.set_read_timeout(None);
        let reader = control.try_clone().map_err(|e| e.to_string())?;
        let generation = {
            let mut held = self.control.lock().unwrap();
            *held = control;
            self.control_gen.fetch_add(1, Ordering::SeqCst) + 1
        };
        self.reached_by(serial);
        self.forget_clipboard();
        self.alive.store(true, Ordering::SeqCst);
        spawn_control_reader(
            program.clone(),
            serial.to_string(),
            self.phone.clone(),
            reader,
            self.answer_tx.lock().unwrap().clone(),
            self.alive.clone(),
            self.control_gen.clone(),
            generation,
            self.clip_last.clone(),
            self.sound.clone(),
            self.muted.clone(),
            self.for_apps.clone(),
        );
        Ok(())
    }

    /// The warm-up a server started for notifications alone skipped: the Apps
    /// page asks for it as it is looked at. The phone runs it once at most.
    pub fn warm(&self) {
        let _ = self.send(&json!({"t": "warm"}));
    }

    /// The phone's notifications to this computer, or no longer. It answers
    /// with `notifs` — whether it may listen — and then a snapshot of what it
    /// has; it listens for the connection this went on, which is said
    /// ([`connection`](Self::connection)'s number), and stops when that goes.
    pub fn notifications(&self, on: bool) -> Result<u64, String> {
        let control = self.control.lock().unwrap();
        (&*control)
            .write_all(&wire::json(&json!({"t": "notifs", "on": on})))
            .map_err(|e| format!("the phone's app server: {e}"))?;
        Ok(self.control_gen.load(Ordering::SeqCst))
    }

    /// Open what notification `key` is about: in the window the phone's server
    /// knows as `window`, or on display `display` (`freeform`, a desktop's),
    /// or on the phone's own screen with neither. The phone says how it went (`notifDone`).
    pub fn notif_open(&self, key: &str, window: Option<&str>, display: Option<i32>, freeform: bool) -> Result<(), String> {
        let mut ask = json!({"t": "notifOpen", "key": key, "freeform": freeform});
        place(&mut ask, window, display);
        self.send(&ask)
    }

    /// One of the notification's own buttons, by its index and what it said;
    /// one that opens something opens it where [`notif_open`](Self::notif_open) would.
    pub fn notif_action(&self, key: &str, i: i64, label: &str, window: Option<&str>, display: Option<i32>) -> Result<(), String> {
        let mut ask = json!({"t": "notifAction", "key": key, "i": i, "label": label, "freeform": display.is_some()});
        place(&mut ask, window, display);
        self.send(&ask)
    }

    /// A reply typed here, into the notification's reply button `i`.
    pub fn notif_reply(&self, key: &str, i: i64, label: &str, text: &str) -> Result<(), String> {
        self.send(&json!({"t": "notifReply", "key": key, "i": i, "label": label, "text": text}))
    }

    /// Dismissed here, and so on the phone.
    pub fn notif_dismiss(&self, key: &str) -> Result<(), String> {
        self.send(&json!({"t": "notifDismiss", "key": key}))
    }

    /// A ringing call, answered or declined from here by CallStyle's own intents.
    pub fn notif_call(&self, key: &str, answer: bool) -> Result<(), String> {
        self.send(&json!({"t": "notifCall", "key": key, "answer": answer}))
    }

    /// One of a ringing call's own buttons — a dialer from before CallStyle's
    /// — by its index, if it still says `label`: fired on the phone, where a call is taken.
    pub fn notif_call_button(&self, key: &str, i: i64, label: &str) -> Result<(), String> {
        self.send(&json!({"t": "notifCall", "key": key, "i": i, "label": label}))
    }

    /// A notification from the phone, for a person to see one arrive.
    pub fn notif_test(&self, title: &str, text: &str) -> Result<(), String> {
        self.send(&json!({"t": "notifTest", "title": title, "text": text}))
    }

    /// The phone's screen as the touchpad of its windows here (apps/pad.rs):
    /// offered on the phone, or with `open`, up on it now. The phone answers
    /// `padOn` — how it went — and then sends what the fingers do (`pad`).
    pub fn pad_on(&self, open: bool) -> Result<(), String> {
        self.send(&json!({"t": "padOn", "open": open}))
    }

    /// The pad no longer offered: down on the phone, and its port closed.
    pub fn pad_off(&self) -> Result<(), String> {
        self.send(&json!({"t": "padOff"}))
    }

    /// The phone's screen as a game controller for its windows here
    /// (apps/controller.rs): offered on the phone, its notification up while
    /// `notice` (game mode), or with `open`, up on it now. The phone answers
    /// `controllerOn` — how it went — and says what the controller does
    /// (`controller`); its state stays on the phone.
    pub fn controller_on(&self, open: bool, notice: bool) -> Result<(), String> {
        self.send(&json!({"t": "controllerOn", "open": open, "notice": notice}))
    }

    /// The controller no longer offered: down on the phone, its notification too, and its port closed.
    pub fn controller_off(&self) -> Result<(), String> {
        self.send(&json!({"t": "controllerOff"}))
    }

    /// This computer's clipboard for the phone's next paste, on the phone's own
    /// connection, unless it is what either side last handed over. True if it went.
    pub fn give_clipboard(&self, text: &str) -> bool {
        {
            let mut last = self.clip_last.lock().unwrap();
            if *last == text {
                return false;
            }
            *last = text.to_string();
        }
        let went = self.send(&json!({"t": "clip", "text": text})).is_ok();
        if !went {
            self.forget_clipboard();
        }
        went
    }

    /// What was last handed over either way counts no more: this computer's
    /// clipboard no longer holds it, so whatever either side copies next is
    /// new. Or a connection to the phone was made again: what the last one was
    /// given may never have arrived. The phone ignores a text it has.
    pub fn forget_clipboard(&self) {
        self.clip_last.lock().unwrap().clear();
    }

    /// What the phone last said of where its sound can play.
    pub fn sound(&self) -> Option<PhoneSound> {
        self.sound.lock().unwrap().clone()
    }

    /// Ask the phone to say it again; what it says replaces the last, when it comes.
    pub fn ask_sound(&self) {
        let _ = self.send(&json!({"t": "audio"}));
    }

    /// Pin the phone's media to `to` — or, with None, let the phone choose again.
    pub fn route_audio(&self, to: Option<&Output>) -> Result<(), String> {
        let _one = self.asking.lock().unwrap();
        let ask = match to {
            Some(o) => json!({"t": "audioRoute", "type": o.kind, "address": o.address}),
            None => json!({"t": "audioRoute", "clear": true}),
        };
        self.send(&ask)?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + ROUTE_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::Routed(v)) if v["ok"].as_bool() == Some(true) => return Ok(()),
                Ok(Answer::Routed(v)) => {
                    return Err(v["message"].as_str().filter(|m| !m.is_empty()).unwrap_or("the phone refused").to_string())
                }
                Ok(_) => continue,
                Err(_) => return Err("the phone did not answer".into()),
            }
        }
    }

    /// The windows' Mute on the phone, or off (sound.rs): its media silenced,
    /// or playing again — with `after_capture`, only once this computer's
    /// capture of it is running. The phone answers at once, saying the Mute as
    /// it then is; the control connection's reader takes that in, in the
    /// order the phone said it, before this hears the answer — never this
    /// thread after it, which could set back a lift the phone said since.
    pub fn mute(&self, on: bool, after_capture: bool) -> Result<(), String> {
        let _one = self.asking.lock().unwrap();
        self.send(&json!({"t": "mute", "on": on, "afterCapture": after_capture}))?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + MUTE_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::Muted(v)) if v["ok"].as_bool() == Some(true) => return Ok(()),
                Ok(Answer::Muted(v)) => {
                    return Err(v["message"].as_str().filter(|m| !m.is_empty()).unwrap_or("the phone refused").to_string())
                }
                Ok(_) => continue,
                Err(_) => return Err("the phone did not answer".into()),
            }
        }
    }

    /// Tell the phone's launcher where this computer sent the sound, for its
    /// own record of the choice: the desktop's flyout then shows the same.
    pub fn tell_launcher_sound(&self, mode: sound::Mode, pick: Option<&Output>) {
        let _ = self.send(&sound::launcher_message(mode, pick));
    }

    /// Every app with a launcher entry, as the phone lists them.
    pub fn apps(&self) -> Result<Vec<Value>, String> {
        let _one = self.asking.lock().unwrap();
        self.send(&json!({"t": "apps"}))?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + ANSWER_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::Apps(list)) => return Ok(list),
                Ok(_) => continue,
                Err(_) => return Err("the phone did not list its apps".into()),
            }
        }
    }

    /// The phone's Linux apps, by way of the launcher: `{supported, installed, list}`.
    pub fn linux_apps(&self) -> Result<Value, String> {
        let _one = self.asking.lock().unwrap();
        self.send(&json!({"t": "linuxApps"}))?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + ANSWER_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::Linux(v)) => return Ok(v),
                Ok(_) => continue,
                Err(_) => return Err("the phone did not list its Linux apps".into()),
            }
        }
    }

    /// Open a Linux app; its windows arrive as `linux` events, each opened
    /// here. The phone says if it cannot — its own desktop has Linux's windows.
    pub fn linux_run(&self, id: &str, w: u32, h: u32, dpi: u32) -> Result<(), String> {
        let _one = self.asking.lock().unwrap();
        self.send(&json!({"t": "linuxRun", "id": id, "w": w, "h": h, "dpi": dpi}))?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + LINUX_RUN_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::LinuxRan(v)) if v["ok"].as_bool() == Some(false) => {
                    let message = v["message"].as_str().filter(|m| !m.is_empty());
                    return Err(message.unwrap_or("The phone could not open it.").to_string());
                }
                Ok(Answer::LinuxRan(_)) => return Ok(()),
                Ok(_) => continue,
                // Nothing said in time: its window may still come.
                Err(_) => return Ok(()),
            }
        }
    }

    /// Linux apps' icons, as `icons` gives Android's: named "linux:<id>".
    pub fn linux_icons(&self, ids: &[String], px: u32, got: impl FnMut(String, Vec<u8>)) -> Result<(), String> {
        self.icons_by("linuxIcons", "ids", ids, px, got)
    }

    /// The icons of `pkgs`, `px` square, as PNGs — each handed to `got` as it comes.
    pub fn icons(&self, pkgs: &[String], px: u32, got: impl FnMut(String, Vec<u8>)) -> Result<(), String> {
        self.icons_by("icons", "pkgs", pkgs, px, got)
    }

    fn icons_by(&self, kind: &str, key: &str, pkgs: &[String], px: u32, mut got: impl FnMut(String, Vec<u8>)) -> Result<(), String> {
        if pkgs.is_empty() {
            return Ok(());
        }
        let _one = self.asking.lock().unwrap();
        self.send(&json!({"t": kind, key: pkgs, "px": px}))?;
        let answers = self.answers.lock().unwrap();
        let until = Instant::now() + ANSWER_TIMEOUT;
        loop {
            match answers.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Answer::Icon(pkg, png)) => got(pkg, png),
                Ok(Answer::IconsDone) => return Ok(()),
                Ok(Answer::Apps(_)) | Ok(Answer::Linux(_)) | Ok(Answer::LinuxRan(_)) | Ok(Answer::Routed(_)) | Ok(Answer::Muted(_)) => {
                    continue
                }
                Err(_) => return Err("the phone did not send its icons".into()),
            }
        }
    }

    /// A game controller on this computer went: its pad goes from the phone (doc/game-mode.md).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub fn gamepad_gone(&self, slot: u8) {
        let _ = self.send(&json!({"t": "gamepad", "slot": slot, "on": false}));
    }

    fn send(&self, v: &Value) -> Result<(), String> {
        self.control
            .lock()
            .unwrap()
            .write_all(&wire::json(v))
            .map_err(|e| format!("the phone's app server: {e}"))
    }

    fn stop(&self) {
        // Said both ways it may still be heard: its shell, and the control
        // connection — which is the one left after the cable that started it went.
        let _ = self.send(&json!({"t": "stop"}));
        self.alive.store(false, Ordering::SeqCst);
        if let Some(mut shell) = self.shell.lock().unwrap().take() {
            let _ = shell.write_all(b"stop\n");
            // What it says as it ends is still heard; a shell that does not end is hung up on.
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(2));
                let _ = shell.shutdown(std::net::Shutdown::Both);
            });
        }
        let _ = self.control.lock().unwrap().shutdown(std::net::Shutdown::Both);
    }
}

/// Where something a notification opens goes: a window's key, else a display.
fn place(ask: &mut Value, window: Option<&str>, display: Option<i32>) {
    if let Some(w) = window {
        ask["window"] = json!(w);
    } else if let Some(d) = display {
        ask["display"] = json!(d);
    }
}

/// Each phone's server, by the phone.
fn servers() -> &'static Mutex<HashMap<String, Arc<Server>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Server>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// One start at a time per phone: the page asking twice must not start two.
fn starting() -> &'static Mutex<()> {
    static S: OnceLock<Mutex<()>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// This app is exiting and every server has been stopped ([`stop_all`]): none
/// starts after that — the notifications' keeper may be in the middle of
/// starting one as the app goes, and it would outlive it on the phone.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// `phone`'s server, reached over `serial`: the one running — adopted over
/// `serial` if it lost its control connection with the way that took (the
/// cable pulled) — else one started now, and warmed up for the windows to come.
pub fn ensure(program: impl Into<Program>, serial: &str, phone: &str) -> Result<Arc<Server>, String> {
    ensure_with(program.into(), serial, phone, true, true)
}

/// [`ensure`] for a window that is waiting now: a server started for it
/// skips the warm-up, since the window pays for that itself.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn ensure_for_window(program: impl Into<Program>, serial: &str, phone: &str) -> Result<Arc<Server>, String> {
    ensure_with(program.into(), serial, phone, false, true)
}

/// [`ensure`] for the phone's notifications alone: no warm-up, which on a slow
/// phone would sit beside a desktop that may be starting; the Apps page asks
/// for it when it is looked at ([`Server::warm`]).
pub fn ensure_quietly(program: impl Into<Program>, serial: &str, phone: &str) -> Result<Arc<Server>, String> {
    ensure_with(program.into(), serial, phone, false, false)
}

/// [`ensure_for_window`] for a window that is made while the server still
/// starts: it already has `socket`, and waits there (`adbsock::expect`).
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn start_at(program: &Program, serial: &str, phone: &str, socket: String) -> Result<Arc<Server>, String> {
    let _one = starting().lock().unwrap();
    let s = Arc::new(start(program, serial, phone, socket, Start::Screen)?);
    s.for_apps.store(true, Ordering::SeqCst);
    servers().lock().unwrap().insert(phone.to_string(), s.clone());
    Ok(s)
}

fn ensure_with(program: Program, serial: &str, phone: &str, warm: bool, for_apps: bool) -> Result<Arc<Server>, String> {
    let s = reach_or_start(&program, serial, phone, warm)?;
    if for_apps {
        s.for_apps.store(true, Ordering::SeqCst);
    }
    Ok(s)
}

fn reach_or_start(program: &Program, serial: &str, phone: &str, warm: bool) -> Result<Arc<Server>, String> {
    if let Some(s) = adopt(program, serial, phone) {
        return Ok(s);
    }
    let _one = starting().lock().unwrap();
    // Started for another window meanwhile.
    if let Some(s) = servers().lock().unwrap().get(phone).filter(|s| s.alive()).cloned() {
        s.reached_by(serial);
        return Ok(s);
    }
    if STOPPED.load(Ordering::SeqCst) {
        return Err("Open Android DeX is closing.".into());
    }
    let s = Arc::new(start(program, serial, phone, new_socket(), if warm { Start::Warm } else { Start::Plain })?);
    {
        // Kept — unless every server was stopped while this one started.
        let mut servers = servers().lock().unwrap();
        if !STOPPED.load(Ordering::SeqCst) {
            servers.insert(phone.to_string(), s.clone());
            return Ok(s);
        }
    }
    s.stop();
    Err("Open Android DeX is closing.".into())
}

/// `phone`'s server reached over `serial`, if there is one to reach: up, or
/// only without its control connection since the way that took went (the
/// cable pulled) — the same server, which keeps every window it has. Never
/// one started anew.
pub fn adopt(program: impl Into<Program>, serial: &str, phone: &str) -> Option<Arc<Server>> {
    let program = program.into();
    let _one = starting().lock().unwrap();
    let s = servers().lock().unwrap().get(phone).cloned()?;
    if s.alive() {
        s.reached_by(serial);
        return Some(s);
    }
    match s.reconnect_control(&program, serial) {
        Ok(()) => {
            log::info!("apps [{serial}] the phone's app server is reached this way now");
            program.reached_again();
            Some(s)
        }
        // Only a phone that is there can say so: one that went again meanwhile has it still, and the windows in it.
        Err(e) if adbsock::is_there(serial) => {
            log::info!("apps [{serial}] the phone's app server has gone ({e})");
            servers().lock().unwrap().remove(phone);
            None
        }
        Err(e) => {
            log::info!("apps [{serial}] the phone's app server is not reached ({e})");
            None
        }
    }
}

/// `phone`'s server spoken to over `serial` from now on, as the one window it
/// has came to be. The connection there was may be one that went without a
/// word, as Wi-Fi does, and what is said on such a one is lost. False: it is
/// not reached.
#[cfg(any(windows, target_os = "macos"))]
pub fn along(program: impl Into<Program>, serial: &str, phone: &str) -> bool {
    let program = program.into();
    let _one = starting().lock().unwrap();
    let Some(s) = servers().lock().unwrap().get(phone).cloned() else { return false };
    match s.reconnect_control(&program, serial) {
        Ok(()) => {
            log::info!("apps [{serial}] the phone's app server is spoken to this way now");
            program.reached_again();
            true
        }
        Err(e) => {
            log::info!("apps [{serial}] the phone's app server is not reached ({e})");
            false
        }
    }
}

/// The server that `serial` reaches, if it is up.
pub fn running(serial: &str) -> Option<Arc<Server>> {
    servers().lock().unwrap().values().find(|s| s.alive() && s.reaches(serial)).cloned()
}

/// The windows' Mute is on for the phone `serial` reaches — up, or only
/// waiting for this computer to come back another way (the cable pulled):
/// the phone holds the Mute meanwhile, and its sound is not to come here.
pub fn sound_muted(serial: &str) -> bool {
    servers().lock().unwrap().values().any(|s| s.reaches(serial) && s.muted())
}

/// Every phone's server that is up (a game controller's going is told to each).
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn all_running() -> Vec<Arc<Server>> {
    servers().lock().unwrap().values().filter(|s| s.alive()).cloned().collect()
}

/// `phone`'s server, if it is up: whichever way it is reached.
pub fn of_phone(phone: &str) -> Option<Arc<Server>> {
    servers().lock().unwrap().get(phone).filter(|s| s.alive()).cloned()
}

/// `phone`'s server stops if the phone's notifications were all it was for:
/// they are off now, and it would otherwise run until this app exits.
pub fn retire(phone: &str) {
    let _one = starting().lock().unwrap();
    let retired = {
        let mut servers = servers().lock().unwrap();
        match servers.get(phone) {
            Some(s) if !s.for_apps() && !s.for_send() => servers.remove(phone),
            _ => None,
        }
    };
    if let Some(s) = retired {
        log::info!("apps [{phone}] the phone's app server stops: notifications were all it was running for");
        s.stop();
    }
}

/// "Send to computer" and the photos no longer want `phone`'s server: it
/// stops if nothing else does — not the Apps page, not the notifications.
pub fn release_send(phone: &str) {
    let _one = starting().lock().unwrap();
    // Asked under the lock [`retire`] takes: the notifications turned off a moment before, and
    // their retire seeing this server still held for Send, must not leave it running until exit.
    let notifications_want = crate::notifications::wants_server();
    let retired = {
        let mut servers = servers().lock().unwrap();
        match servers.get(phone) {
            Some(s) if s.for_send() => {
                s.hold_for_send(false);
                if !s.for_apps() && !notifications_want {
                    servers.remove(phone)
                } else {
                    None
                }
            }
            _ => None,
        }
    };
    if let Some(s) = retired {
        log::info!("apps [{phone}] the phone's app server stops: Send to computer was all it was running for");
        s.stop();
    }
}

/// Every phone's server stops, and none starts after: this app is exiting.
pub fn stop_all() {
    let all: Vec<Arc<Server>> = {
        let mut servers = servers().lock().unwrap();
        STOPPED.store(true, Ordering::SeqCst);
        servers.drain().map(|(_, s)| s).collect()
    };
    for s in all {
        s.stop();
    }
}

/// A socket's name on the phone that nobody there can guess.
pub fn new_socket() -> String {
    let mut b = [0u8; 8];
    crate::wireless::fill_random(&mut b);
    format!("openandroiddex-apps-{}", hex(&b))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

/// Where a dex with `data` in it is on the phone.
fn phone_dex(data: &[u8]) -> String {
    use sha2::Digest;
    format!("{PHONE_DEX}-{}.dex", hex(&sha2::Sha256::digest(data)[..8]))
}

/// The phone's half of this build brought to the phone, in place of any other
/// build's: under another name first, so that a file by this name is whole.
/// One that was cut short on its way lies there by that other name. It goes
/// too, if it is no new one: another program may be bringing it just now.
fn bring(serial: &str, data: &[u8], to: &str) -> Result<(), String> {
    let new = format!("{to}.{}.new", std::process::id());
    adbsock::push(serial, &new, data)?;
    let done = adbsock::run(
        serial,
        &format!(
            "mv -f {new} {to} && for f in {PHONE_DEX}.dex {PHONE_DEX}-*.dex; do [ \"$f\" = {to} ] || rm -f \"$f\"; done; \
             for f in {PHONE_DEX}-*.new; do [ -f \"$f\" ] && [ $(($(date +%s) - $(stat -c %Z \"$f\"))) -gt 600 ] && rm -f \"$f\"; done; \
             [ -f {to} ] && echo done"
        ),
        ANSWER_TIMEOUT,
    )?;
    if done.trim() == "done" {
        Ok(())
    } else {
        Err(format!("the phone did not keep its half of the app: {}", done.trim()))
    }
}

/// What a server is started for, and so what it makes before anyone asks for it.
#[derive(Clone, Copy)]
enum Start {
    /// For the windows to come: all that the first of them would wait for.
    Warm,
    /// For one that is waiting already and makes its own, or for the phone's notifications alone.
    Plain,
    /// For a window of the phone's own screen: its encoder, while the rest of the server starts.
    Screen,
}

/// The server started on the phone, in a shell of its own.
///
/// SIGHUP ignored: when the link drops (the cable pulled, adbd restarting)
/// adbd hangs the server up, which would end it on the spot and leave its
/// apps on top of the phone's screen. Ignoring it, the server sees its stdin
/// close instead, and waits for this computer to come back another way; only
/// if it does not are the apps handed back behind what the phone shows.
fn launch(serial: &str, dex: &str, socket: &str, how: Start) -> Result<TcpStream, String> {
    adbsock::open(
        serial,
        &format!(
            "exec:[ -f {dex} ] || {{ echo '{NO_DEX}'; exit; }}; trap '' HUP; \
             CLASSPATH={dex} exec app_process / com.ccrstech.openandroiddex.wmd.AppServer {socket}{}",
            match how {
                Start::Warm => "",
                Start::Plain => " --no-warm-up",
                Start::Screen => " --screen",
            }
        ),
    )
}

/// How a start of the server went, as its shell says it.
#[derive(Debug, PartialEq, Eq)]
enum Started {
    Ready,
    /// The phone does not have this build's half yet.
    Without,
    Failed(String),
}

fn start(program: &Program, serial: &str, phone: &str, socket: String, how: Start) -> Result<Server, String> {
    let server = start_there(program, serial, phone, &socket, how);
    // Whoever waits there for it hears why there is none.
    if let Err(e) = &server {
        adbsock::arrived(&socket, Err(e.clone()));
    }
    server
}

fn start_there(program: &Program, serial: &str, phone: &str, socket: &str, how: Start) -> Result<Server, String> {
    let t0 = Instant::now();
    let data = std::fs::read(program.bin()?.join("openandroiddex-wmd.dex"))
        .map_err(|_| "This build is missing the part of the app that runs on the phone (openandroiddex-wmd.dex).")?;
    if !adbsock::is_up() {
        program.start_adb()?;
    }
    adbsock::serve_first();
    let dex = phone_dex(&data);
    let alive = Arc::new(AtomicBool::new(true));
    let mut brought = false;
    let shell = loop {
        let shell = launch(serial, &dex, socket, how)?;
        let started = listen(serial, &shell, alive.clone())?;
        match started.recv_timeout(READY_TIMEOUT).unwrap_or_else(|_| {
            Started::Failed(format!("the phone's app server did not start in {}s", READY_TIMEOUT.as_secs()))
        }) {
            Started::Ready => break shell,
            Started::Without if !brought => {
                bring(serial, &data, &dex)?;
                log::info!("apps [{serial}] the phone has this build's half now, {}ms", t0.elapsed().as_millis());
                brought = true;
            }
            Started::Without => return Err("the phone did not keep its half of the app".into()),
            Started::Failed(e) => {
                let _ = shell.shutdown(std::net::Shutdown::Both);
                return Err(e);
            }
        }
    };
    adbsock::arrived(socket, Ok(()));

    let mut control = adbsock::connect(serial, socket)?;
    control
        .write_all(&wire::json(&json!({"t": "control"})))
        .map_err(|e| format!("the phone's app server: {e}"))?;
    let _ = control.set_read_timeout(Some(Duration::from_secs(10)));
    let first = wire::read(&mut control).map_err(|e| format!("the phone's app server: {e}"))?;
    let _ = control.set_read_timeout(None);
    let hello: Value = match first {
        Some(m) if m.kind == wire::JSON => serde_json::from_slice(&m.data).unwrap_or(Value::Null),
        _ => return Err("the phone's app server did not say hello".into()),
    };
    let hello = Hello {
        sdk: hello["sdk"].as_u64().unwrap_or(0) as u32,
        release: hello["release"].as_str().unwrap_or("").to_string(),
        model: hello["model"].as_str().unwrap_or("").to_string(),
        manufacturer: hello["manufacturer"].as_str().unwrap_or("").to_string(),
        trusted: hello["trusted"].as_bool().unwrap_or(false),
        own_focus: hello["ownFocus"].as_bool().unwrap_or(false),
    };

    let (answer_tx, answer_rx) = mpsc::channel::<Answer>();
    let clip_last = Arc::new(Mutex::new(String::new()));
    let sound = Arc::new(Mutex::new(None));
    let muted = Arc::new(AtomicBool::new(false));
    let control_gen = Arc::new(AtomicU64::new(0));
    let for_apps = Arc::new(AtomicBool::new(false));
    let reader = control.try_clone().map_err(|e| e.to_string())?;
    spawn_control_reader(
        program.clone(),
        serial.to_string(),
        phone.to_string(),
        reader,
        answer_tx.clone(),
        alive.clone(),
        control_gen.clone(),
        0,
        clip_last.clone(),
        sound.clone(),
        muted.clone(),
        for_apps.clone(),
    );
    log::info!(
        "apps [{serial}] app server up in {}ms: Android {} (API {}), {} {}{}",
        t0.elapsed().as_millis(),
        hello.release,
        hello.sdk,
        hello.manufacturer,
        hello.model,
        if hello.trusted { "" } else { ", displays untrusted" }
    );
    Ok(Server {
        socket: socket.to_string(),
        hello,
        phone: phone.to_string(),
        ways: Mutex::new(HashSet::from([serial.to_string()])),
        shell: Mutex::new(Some(shell)),
        control: Mutex::new(control),
        answers: Mutex::new(answer_rx),
        answer_tx: Mutex::new(answer_tx),
        asking: Mutex::new(()),
        alive,
        control_gen,
        clip_last,
        sound,
        muted,
        for_apps,
        for_send: Arc::new(AtomicBool::new(false)),
    })
}

/// What the server's shell says goes into the log, to its end; how the start went comes back, once it is known.
fn listen(serial: &str, shell: &TcpStream, alive: Arc<AtomicBool>) -> Result<Receiver<Started>, String> {
    let (tx, rx) = mpsc::channel();
    let shell = shell.try_clone().map_err(|e| e.to_string())?;
    let serial = serial.to_string();
    thread::Builder::new()
        .name("apps-server-out".into())
        .spawn(move || {
            let mut told = Some(tx);
            let mut tell = |how: Started| {
                if let Some(tx) = told.take() {
                    let _ = tx.send(how);
                }
            };
            for line in BufReader::new(shell).lines().map_while(Result::ok) {
                let line = line.trim_end();
                if line.is_empty() {
                    continue;
                }
                if line == NO_DEX {
                    tell(Started::Without);
                    return;
                }
                log::info!("apps [{serial}] {line}");
                if line.contains("apps ready on") {
                    tell(Started::Ready);
                } else if line.starts_with("ERROR") {
                    tell(Started::Failed(line.trim_start_matches("ERROR:").trim().to_string()));
                }
            }
            // The way this shell took has gone — the server's own end, or only the
            // cable's: its control connection says which.
            log::info!("apps [{serial}] the shell that started the phone's app server has ended");
            if told.is_some() {
                alive.store(false, Ordering::SeqCst);
                if let Some(tx) = told.take() {
                    let _ = tx.send(Started::Failed("the phone's app server ended before it was ready".into()));
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(rx)
}

/// The Mute as the phone last said it, kept by the control connection's
/// reader alone, in the order the phone said it: when it changes, the
/// companion and the windows' speakers follow (sound.rs).
fn follow_mute(program: &Program, serial: &str, muted: &AtomicBool, now: bool) {
    if take_mute(muted, now) {
        log::info!("apps [{serial}] the windows' mute is {} on the phone", if now { "on" } else { "off" });
        program.muted_changed(serial);
    }
}

/// The reader's part of [`follow_mute`]: the Mute as the phone said it now,
/// and whether that changed it.
fn take_mute(muted: &AtomicBool, now: bool) -> bool {
    muted.swap(now, Ordering::SeqCst) != now
}

/// What the phone sends on its own: answers go to whoever asked, the
/// clipboard straight to this computer's (once the server is the Apps
/// page's, `for_apps`), word of its sound to the menus — and of the Mute,
/// which the phone lifts by itself, to the companion and the windows — and
/// all else to the program ([`Around::said`](super::around::Around::said)).
/// The server is no longer reached once this ends, unless a control
/// connection made again (generation after `generation`) has it.
#[allow(clippy::too_many_arguments)]
fn spawn_control_reader(
    program: Program,
    serial: String,
    phone: String,
    mut stream: TcpStream,
    answers: Sender<Answer>,
    alive: Arc<AtomicBool>,
    control_gen: Arc<AtomicU64>,
    generation: u64,
    clip_last: Arc<Mutex<String>>,
    sound: Arc<Mutex<Option<PhoneSound>>>,
    muted: Arc<AtomicBool>,
    for_apps: Arc<AtomicBool>,
) {
    let _ = thread::Builder::new().name("apps-control".into()).spawn(move || {
        loop {
            let m = match wire::read(&mut stream) {
                Ok(Some(m)) => m,
                _ => break,
            };
            match m.kind {
                wire::JSON => {
                    let Ok(v) = serde_json::from_slice::<Value>(&m.data) else { continue };
                    match v["t"].as_str() {
                        Some("apps") => {
                            let list = v["list"].as_array().cloned().unwrap_or_default();
                            let _ = answers.send(Answer::Apps(list));
                        }
                        Some("iconsDone") => {
                            let _ = answers.send(Answer::IconsDone);
                        }
                        Some("linuxApps") => {
                            let _ = answers.send(Answer::Linux(v));
                        }
                        Some("linuxRan") => {
                            let _ = answers.send(Answer::LinuxRan(v));
                        }
                        Some("audio") => {
                            let said = PhoneSound::parse(&v);
                            let now = said.muted;
                            *sound.lock().unwrap() = Some(said);
                            follow_mute(&program, &serial, &muted, now);
                        }
                        Some("audioRouted") => {
                            let _ = answers.send(Answer::Routed(v));
                        }
                        // The Mute as the phone has it after what was asked, taken in before whoever asked hears.
                        Some("muted") => {
                            if let Some(now) = v["muted"].as_bool() {
                                follow_mute(&program, &serial, &muted, now);
                            }
                            let _ = answers.send(Answer::Muted(v));
                        }
                        // The server's own log, once the shell it printed to has gone with its cable.
                        Some("log") => log::info!("apps [{serial}] {}", v["line"].as_str().unwrap_or("")),
                        Some("clip") => {
                            let text = v["text"].as_str().unwrap_or("").to_string();
                            if text.is_empty() || !for_apps.load(Ordering::SeqCst) {
                                continue;
                            }
                            let fresh = {
                                let mut last = clip_last.lock().unwrap();
                                let fresh = *last != text;
                                *last = text.clone();
                                fresh
                            };
                            program.copied_text(&phone, &text, fresh);
                        }
                        // A picture or a file copied on the phone: taken here, for this computer's clipboard.
                        Some("clipFiles") => {
                            if for_apps.load(Ordering::SeqCst) {
                                program.copied_files(&serial, &phone, &v);
                            }
                        }
                        _ => program.said(&serial, &phone, &v),
                    }
                }
                wire::ICON => {
                    let d = &m.data;
                    if d.is_empty() {
                        continue;
                    }
                    let n = d[0] as usize;
                    if d.len() < 1 + n {
                        continue;
                    }
                    let pkg = String::from_utf8_lossy(&d[1..1 + n]).into_owned();
                    let _ = answers.send(Answer::Icon(pkg, d[1 + n..].to_vec()));
                }
                _ => {}
            }
        }
        if control_gen.load(Ordering::SeqCst) == generation {
            alive.store(false, Ordering::SeqCst);
            log::info!("apps [{serial}] the control connection closed");
            program.left();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A server whose control connection ends in the test, which plays the
    /// phone and the control connection's reader.
    fn server() -> (Server, TcpStream, Sender<Answer>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (phone, _) = listener.accept().unwrap();
        let (answer_tx, answer_rx) = mpsc::channel::<Answer>();
        let server = Server {
            socket: "test".into(),
            hello: Hello::default(),
            phone: "phone".into(),
            ways: Mutex::new(HashSet::from(["serial".to_string()])),
            shell: Mutex::new(None),
            control: Mutex::new(ours),
            answers: Mutex::new(answer_rx),
            answer_tx: Mutex::new(answer_tx.clone()),
            asking: Mutex::new(()),
            alive: Arc::new(AtomicBool::new(true)),
            control_gen: Arc::new(AtomicU64::new(0)),
            clip_last: Arc::new(Mutex::new(String::new())),
            sound: Arc::new(Mutex::new(None)),
            muted: Arc::new(AtomicBool::new(false)),
            for_apps: Arc::new(AtomicBool::new(false)),
            for_send: Arc::new(AtomicBool::new(false)),
        };
        (server, phone, answer_tx)
    }

    /// The phone answers a mute, and its last window closing lifts it a moment
    /// later; the reader takes in both, in that order, before the thread that
    /// asked hears its answer. That answer must not then set the Mute back on:
    /// only the reader writes it.
    #[test]
    fn an_answer_heard_late_does_not_undo_a_lift_said_since() {
        let (s, mut phone, answers) = server();
        let muted = s.muted.clone();
        let reader = thread::spawn(move || {
            let asked = wire::read(&mut phone).unwrap().unwrap();
            let v: Value = serde_json::from_slice(&asked.data).unwrap();
            assert_eq!((v["t"].as_str(), v["on"].as_bool()), (Some("mute"), Some(true)));
            // The answer's Mute (on), then the phone's word after the lift (off), in order…
            assert!(take_mute(&muted, true));
            assert!(take_mute(&muted, false));
            // …and only then does the asker hear its answer.
            answers.send(Answer::Muted(json!({"t": "muted", "on": true, "muted": true, "ok": true}))).unwrap();
        });
        assert_eq!(s.mute(true, false), Ok(()));
        reader.join().unwrap();
        assert!(!s.muted(), "the late answer set the Mute back on over the lift the phone said since");
    }

    #[test]
    fn a_refusal_comes_back_in_the_phones_words() {
        let (s, mut phone, answers) = server();
        let reader = thread::spawn(move || {
            wire::read(&mut phone).unwrap().unwrap();
            let refused = json!({"t": "muted", "on": false, "muted": true, "ok": false, "message": "the phone kept its media muted"});
            answers.send(Answer::Muted(refused)).unwrap();
        });
        assert_eq!(s.mute(false, true), Err("the phone kept its media muted".to_string()));
        reader.join().unwrap();
    }

    #[test]
    fn a_text_goes_once_and_again_after_a_new_connection() {
        let (s, _phone, _) = server();
        assert!(s.give_clipboard("a"));
        assert!(!s.give_clipboard("a"), "either side has it");
        s.forget_clipboard();
        assert!(s.give_clipboard("a"), "nobody knows that it arrived");
    }

    /// The start as its shell tells it, line by line.
    fn told(lines: &str) -> (Option<Started>, bool) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut phone, _) = listener.accept().unwrap();
        let alive = Arc::new(AtomicBool::new(true));
        let rx = listen("serial", &ours, alive.clone()).unwrap();
        phone.write_all(lines.as_bytes()).unwrap();
        drop(phone);
        let how = rx.recv_timeout(Duration::from_secs(5)).ok();
        thread::sleep(Duration::from_millis(30));
        (how, alive.load(Ordering::SeqCst))
    }

    #[test]
    fn how_a_start_went() {
        assert_eq!(told("AppServer: apps ready on @openandroiddex-apps-1\n"), (Some(Started::Ready), true));
        assert_eq!(told(&format!("{NO_DEX}\n")), (Some(Started::Without), true), "this build's half is brought, and it is started again");
        assert_eq!(told("ERROR: no display\n"), (Some(Started::Failed("no display".into())), true));
        let (how, alive) = told("Error: could not find class\n");
        assert!(matches!(how, Some(Started::Failed(_))) && !alive, "an end before it was ready");
    }

    #[test]
    fn the_phones_half_is_known_by_what_is_in_it() {
        let (a, b) = (phone_dex(b"one build"), phone_dex(b"another"));
        assert!(a != b && a == phone_dex(b"one build"));
        assert!(a.starts_with("/data/local/tmp/oadx-apps-") && a.ends_with(".dex") && a.len() == 46, "{a}");
    }

    #[test]
    fn the_mute_changes_only_when_the_phone_says_otherwise() {
        let m = AtomicBool::new(false);
        assert!(!take_mute(&m, false));
        assert!(take_mute(&m, true));
        assert!(!take_mute(&m, true));
        assert!(take_mute(&m, false));
    }
}
