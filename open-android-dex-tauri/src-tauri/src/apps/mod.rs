//! The phone's apps, each in a window of its own on this computer — no
//! desktop around them (doc/apps-on-pc.md).
//!
//! The Apps page lists what the phone's own launcher lists, with real names
//! and icons; a click opens that app in a native window here, sized like a
//! phone, sharp at this screen's scale, its picture decoded by this
//! computer's graphics hardware. On the phone each window is a virtual
//! display of its own, the app started on it and encoded on the phone's
//! hardware encoder: only the app's own pixels are encoded, sent and decoded,
//! and an app that is still costs nothing at all. Closing the window hands the
//! app back to the phone.
//!
//! - `host`: the phone's half, started once per phone and kept running.
//! - `link`: one window's own connection to it, whatever draws the window.
//! - `win`: the window on Windows (Win32, D3D11, Media Foundation).
//! - `mac`: the window on a Mac (AppKit, and a display layer macOS decodes into).
//! - `sound`: where the phone's sound plays, the windows' title-bar menu.
//! - `shape`: phone or tablet — the size a window's shape gives its app, a
//!   phone's or a tablet's, and each app's window kept as it closed.
//! - `drops`: files dropped on a window, to the phone.
//! - `fetch`: what the phone hands this computer — a drag carried out of a
//!   window, a picture or file it copied.
//! - `pin`: an app pinned to the taskbar or the Dock, opened from there again —
//!   this app started for it if it is not running, wherever this app now is.
//! - `copied`: what is copied on either side, and said in a window.
//! - `icons`, `clipboard`, `keys`, `h264`, `wire`, `adbsock`: what those share.
//! - `around`: what all of those need of the program they run in, which is this
//!   app or the small one of `screen`.
//! - `screen`: that one: a phone's own screen in a window, and nothing else.
//! - `place`: where that window stands.
//!
//! A Linux computer has no window of ours yet: an Android app opens in
//! scrcpy's window there, and the phone's Linux apps are not listed.

/// Also the Internet tab's way to the phone's relay (tether/phone.rs).
pub(crate) mod adbsock;
mod around;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) mod clipboard;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod controller;
#[cfg(any(windows, target_os = "macos"))]
mod copied;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod drops;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod fetch;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) mod game;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod gamepad;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod h264;
pub(crate) mod host;
pub(crate) mod icons;
mod keys;
mod link;
#[cfg(target_os = "macos")]
mod mac;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod pad;
pub(crate) mod pin;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod place;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) mod screen;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod shape;
pub(crate) mod shared;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod sound;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod underway;
#[cfg(windows)]
mod win;
mod wire;

/// The window this computer draws a phone app in.
#[cfg(target_os = "macos")]
use mac as native;
#[cfg(windows)]
use win as native;

/// A phone app's identity on Windows: its windows' taskbar button, and its notifications here.
#[cfg(windows)]
pub(crate) use win::app_user_model_id;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
#[cfg(any(windows, target_os = "macos"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{Emitter, Manager};

/// This app, around its windows.
struct App(tauri::AppHandle);

impl From<&tauri::AppHandle> for around::Program {
    fn from(app: &tauri::AppHandle) -> around::Program {
        around::Program::new(App(app.clone()))
    }
}

impl around::Around for App {
    fn bin(&self) -> Result<PathBuf, String> {
        crate::adb::bin_dir(&self.0)
    }

    fn start_adb(&self) -> Result<(), String> {
        crate::adb::run_adb(&self.0, &["start-server"]).map(|_| ())
    }

    fn settings(&self) -> Option<PathBuf> {
        self.0.path().app_config_dir().ok()
    }

    fn sound(&self) -> (bool, bool) {
        crate::scrcpy::audio_forwarding(&self.0)
    }

    fn set_sound(&self, serial: &str, forward: bool, duplicate: bool) {
        crate::scrcpy::set_audio_forwarding(&self.0, serial, forward, duplicate);
    }

    /// Asked for here, or lifted by the phone itself when its last window
    /// closed: its companion stops or starts, and the windows' speakers show it.
    fn muted_changed(&self, serial: &str) {
        crate::scrcpy::sound_muted_changed(&self.0, serial);
        #[cfg(any(windows, target_os = "macos"))]
        show_muted();
    }

    /// The phone's notifications are asked for on the new connection, now.
    fn reached_again(&self) {
        crate::notifications::look_again();
    }

    fn copied_text(&self, phone: &str, text: &str, fresh: bool) {
        if fresh {
            #[cfg(any(windows, target_os = "macos"))]
            clipboard::set(text);
            #[cfg(not(any(windows, target_os = "macos")))]
            from_phone_clipboard(&self.0, phone, text);
        }
        #[cfg(any(windows, target_os = "macos"))]
        copied::text(phone, text);
    }

    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_variables))]
    fn copied_files(&self, serial: &str, phone: &str, said: &serde_json::Value) {
        #[cfg(any(windows, target_os = "macos"))]
        copied::files(serial, phone, said, || {
            front_of(phone).map(|w| Arc::new(move |text, busy| note(&w, text, busy)) as fetch::Note)
        });
    }

    fn said(&self, serial: &str, phone: &str, v: &serde_json::Value) {
        match v["t"].as_str() {
            Some("linux") => linux_event(&self.0, serial, v),
            Some("notifs" | "notif" | "notifDone") => crate::notifications::phone_said(serial, phone, v),
            Some("pad" | "padOn") => pad::said(serial, phone, v),
            Some("controller" | "controllerOn") => controller::said(serial, phone, v),
            _ => {}
        }
    }

    fn edit_controls(&self, session: Arc<game::Session>) {
        game::editor::open(&self.0, session);
    }

    fn controls_closed(&self, id: u64) {
        game::editor::closed(&self.0, id);
    }
}

/// Whether this computer has a window of ours for a phone app, rather than scrcpy's.
const NATIVE_WINDOWS: bool = cfg!(any(windows, target_os = "macos"));

/// One app the phone can open, as the Apps page shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneApp {
    pub pkg: String,
    pub label: String,
    /// Came with the phone, rather than installed by its owner.
    pub system: bool,
    /// "android", or "linux" for one of the phone's Linux apps (its `pkg` is "linux:<id>").
    pub kind: &'static str,
    /// A Linux app that fills the screen of a Linux without a desktop, and has no window of its
    /// own. The page opens it with "Open Messages" (`phonelink_open`), and not with `apps_open`.
    pub screen: bool,
    /// A `data:` URL, when this computer already has the icon; else it follows as an `apps:icon` event.
    pub icon: Option<String>,
}

/// A window that is open, for the page's dot under its icon.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWindow {
    pub id: u64,
    pub serial: String,
    /// The phone's `ro.serialno`: the page's phone may be the same one another way.
    pub phone: String,
    pub pkg: String,
    pub label: String,
}

/// What the last list said about each app, for opening one.
#[derive(Clone)]
struct Row {
    label: String,
    activity: String,
    updated: u64,
    /// A Linux app's WM_CLASS, which its windows are known by.
    class: String,
}

/// The cache key of a Linux app's icon: they have no version to key it by.
const LINUX_ICON_VERSION: u64 = 1;

fn rows() -> &'static Mutex<HashMap<String, HashMap<String, Row>>> {
    static R: OnceLock<Mutex<HashMap<String, HashMap<String, Row>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

#[cfg(any(windows, target_os = "macos"))]
fn windows() -> &'static Mutex<HashMap<u64, Arc<native::Window>>> {
    static W: OnceLock<Mutex<HashMap<u64, Arc<native::Window>>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Windows on their way to a first picture, per phone. A phone as slow as a
/// Galaxy A13 does one thing at a time well: the list the Apps page asks for
/// as it appears, with a window opening at start, put that window's first
/// picture a second later. So a list waits for them.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn opening() -> &'static (Mutex<HashMap<String, usize>>, Condvar) {
    static O: OnceLock<(Mutex<HashMap<String, usize>>, Condvar)> = OnceLock::new();
    O.get_or_init(Default::default)
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn opening_changed(serial: &str, up: bool) {
    let (m, cv) = opening();
    let mut all = m.lock().unwrap();
    let n = all.entry(serial.to_string()).or_insert(0);
    *n = if up { *n + 1 } else { n.saturating_sub(1) };
    cv.notify_all();
}

/// One window counted as opening, from before its phone's server is even up
/// (a list asked for meanwhile waits behind it) until its window says how it
/// went — or until this is dropped, if it never got that far.
#[cfg(any(windows, target_os = "macos"))]
struct Opening {
    serial: String,
    armed: bool,
}

#[cfg(any(windows, target_os = "macos"))]
impl Opening {
    fn new(serial: &str) -> Self {
        opening_changed(serial, true);
        Opening { serial: serial.to_string(), armed: true }
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl Drop for Opening {
    fn drop(&mut self) {
        if self.armed {
            opening_changed(&self.serial, false);
        }
    }
}

/// Wait, up to `most`, for `serial`'s windows to have their first pictures.
fn wait_for_opening(serial: &str, most: Duration) {
    let (m, cv) = opening();
    let until = Instant::now() + most;
    let mut all = m.lock().unwrap();
    while all.get(serial).copied().unwrap_or(0) > 0 {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        all = cv.wait_timeout(all, left).unwrap().0;
    }
}

/// When this run of the app started: what a window opened at start is timed from.
fn process_start() -> Instant {
    static T: OnceLock<Instant> = OnceLock::new();
    *T.get_or_init(Instant::now)
}

/// Note the moment this run started — called first thing, before Tauri is up.
pub fn note_start() {
    let _ = process_start();
}

/// A phone on the cable, by its serial: adb names a Wi-Fi one by its address
/// (`ip:port`) or its mDNS service. On a cable the link never falls behind, so
/// its windows' pictures skip the pacing a Wi-Fi link needs, and its GPU copy.
pub fn on_cable(serial: &str) -> bool {
    !serial.contains(':') && !serial.contains("._adb-tls-connect.")
}

// ── which way to the phone ──

/// How long the cable must have stayed in before windows move onto it: a
/// Samsung phone restarts adbd about 5 s after it is plugged in (its MTP
/// switch), ending everything adb started.
pub(crate) const CABLE_SETTLE: Duration = Duration::from_secs(10);

/// How long a window whose connection went keeps looking for its phone — the
/// cable pulled with Wi-Fi still there, a Samsung phone's adbd restarting.
/// Later, the phone may be in its owner's hand, and the app is theirs until
/// they open it here again. The phone's server waits as long (AppWindow.AWAY_MS).
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const RECONNECT_FOR: Duration = Duration::from_secs(30);

/// How often the keeper looks at the open windows, and how often while one
/// waits for its phone.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const KEEP_EVERY: Duration = Duration::from_secs(2);
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const KEEP_LOST_EVERY: Duration = Duration::from_millis(700);

/// How often a window waiting for its phone has the phone's Wi-Fi link made
/// again: nothing else brings one back once a Samsung phone's adbd restarted.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const WIFI_AGAIN_EVERY: Duration = Duration::from_secs(5);

/// How soon a Wi-Fi link made beside the cable is made again once it has gone
/// — adbd restarting on the phone, its Wi-Fi dropping — and how soon a try
/// that came to nothing is tried again.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const WIFI_GONE_AGAIN: Duration = Duration::from_secs(5);
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const WIFI_RETRY: Duration = Duration::from_secs(30);

/// How long a phone's windows ask its owner to tap Allow on it, or switch
/// Wireless debugging on — the phone may be locked, face down — and how often
/// the phone is looked at meanwhile, for their answer.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const ASK_FOR: Duration = Duration::from_secs(60);
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const ASKED_EVERY: Duration = Duration::from_secs(2);

/// What a window on the cable says while its phone asks whether to allow
/// Wireless debugging on this network; where the phone would not let this
/// computer switch it on, and its owner must; and once it is on.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const ASK_ALLOW: &str = "Tap Allow on your phone, so this window carries on over Wi\u{2011}Fi when you unplug";
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const ASK_TURN_ON: &str = "To carry on over Wi\u{2011}Fi when you unplug, turn on Wireless debugging on your phone";
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const ALLOWED: &str = "Ready to carry on over Wi\u{2011}Fi when you unplug";

/// When `phone`'s next try at a Wi-Fi link beside its cable comes, after one
/// that came to `last` — none after `Never`. `asking`: its windows are still
/// asking its owner to allow it, or switch it on.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn wifi_again_in(last: &crate::wireless::WifiReady, asking: bool) -> Option<Duration> {
    use crate::wireless::WifiReady::*;
    match last {
        Never => None,
        Yes(_) => Some(WIFI_GONE_AGAIN),
        Asking | Off | Refused if asking => Some(ASKED_EVERY),
        _ => Some(WIFI_RETRY),
    }
}

/// What a window's title bar says about how it reaches its phone.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn via(serial: &str) -> &'static str {
    if on_cable(serial) {
        "USB"
    } else {
        "Wi\u{2011}Fi"
    }
}

/// What a window says when it goes on over another way to its phone.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn now_over(serial: &str) -> &'static str {
    if on_cable(serial) {
        "Now connected by cable"
    } else {
        "Now connected over Wi\u{2011}Fi"
    }
}

/// One phone, whichever way it is attached: its `ro.serialno`.
pub(crate) fn phone_id(d: &crate::adb::DeviceInfo) -> String {
    d.hardware_serial.clone().unwrap_or_else(|| d.serial.clone())
}

/// What a phone is called, for a person — as the page calls it (deviceName in
/// features/desktop/model.ts): its own name, else its maker and model.
pub(crate) fn device_name(d: &crate::adb::DeviceInfo) -> String {
    if let Some(name) = d.name.as_ref().filter(|n| !n.is_empty()) {
        return name.clone();
    }
    let brand: String = d.brand.as_deref().unwrap_or("").chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }).collect();
    let named = [brand.as_str(), d.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
    if named.is_empty() {
        "Your phone".into()
    } else {
        named
    }
}

/// The phone `serial` is a way to. One the list does not have — a pinned
/// button's, its phone not attached that way now — is read from its name: a
/// cable's serial is the phone's own, and an mDNS name carries it
/// ("adb-<serial>-<suffix>._adb-tls-connect._tcp").
fn phone_of(devices: &[crate::adb::DeviceInfo], serial: &str) -> String {
    if let Some(d) = devices.iter().find(|d| d.serial == serial) {
        return phone_id(d);
    }
    serial
        .strip_prefix("adb-")
        .and_then(|rest| rest.split("._adb-tls-connect.").next())
        .and_then(|name| name.rsplit_once('-').map(|(serial, _)| serial.to_string()))
        .unwrap_or_else(|| serial.to_string())
}

/// The way to open `phone`'s windows over: the cable once it has settled —
/// faster, and drawn straight into the encoder — else Wi-Fi, else a cable not
/// settled yet. None when the phone is not there at all.
pub(crate) fn best_serial(devices: &[crate::adb::DeviceInfo], phone: &str) -> Option<String> {
    best_serial_by(devices, phone, |serial| crate::adb::attached_for(serial).is_some_and(|t| t >= CABLE_SETTLE))
}

/// [`best_serial`], `settled` saying whether a cable has been in long enough.
fn best_serial_by(devices: &[crate::adb::DeviceInfo], phone: &str, settled: impl Fn(&str) -> bool) -> Option<String> {
    let ready: Vec<&crate::adb::DeviceInfo> =
        devices.iter().filter(|d| d.state == "device" && phone_id(d) == phone).collect();
    ready
        .iter()
        .find(|d| on_cable(&d.serial) && settled(&d.serial))
        .or_else(|| ready.iter().find(|d| !on_cable(&d.serial)))
        .or_else(|| ready.first())
        .map(|d| d.serial.clone())
}

/// Which way to reach the phone `serial` names, now.
struct Way {
    serial: String,
    phone: String,
    /// What the phone is called, for a title bar whose caller did not say.
    name: String,
}

fn way_to(app: &tauri::AppHandle, serial: &str) -> Way {
    let devices = crate::adb::recent_devices(app, Duration::from_secs(3));
    let phone = phone_of(&devices, serial);
    let serial = best_serial(&devices, &phone).unwrap_or_else(|| serial.to_string());
    let name = devices
        .iter()
        .find(|d| d.serial == serial)
        .and_then(|d| d.name.clone().or_else(|| (!d.model.is_empty()).then(|| d.model.clone())))
        .unwrap_or_default();
    Way { serial, phone, name }
}

/// The phone's app server, started now if it is not running — what the Apps
/// page asks for as soon as it is looked at, so the first click finds it up.
/// Over the cable when the phone is on one, as its windows will be.
#[tauri::command(async)]
pub fn apps_prepare(app: tauri::AppHandle, serial: String) -> Result<host::Hello, String> {
    let way = way_to(&app, &serial);
    Ok(host::ensure(&app, &way.serial, &way.phone)?.hello.clone())
}

/// Files dropped on this app's main window, for the phone it shows: into its
/// Download folder, an APK installed — what a drop on an app window's title
/// bar does (doc/apps-on-pc.md, "Dropping files"). `events` hears how it
/// goes, line by line, as a paste's does.
#[tauri::command(async)]
pub fn apps_drop(app: tauri::AppHandle, serial: String, paths: Vec<String>, events: Channel<Note>) -> Result<(), String> {
    to_download(&app, &serial, paths.into_iter().map(PathBuf::from).collect(), events)
}

/// `paths` to `serial`'s phone, into its Download folder, an APK installed
/// instead: a drop on the main window, or a paste. `events` hears how it goes.
fn to_download(app: &tauri::AppHandle, serial: &str, paths: Vec<PathBuf>, events: Channel<Note>) -> Result<(), String> {
    let way = way_to(app, serial);
    let server = host::ensure(app, &way.serial, &way.phone)?;
    drops::send(way.serial, server.socket.clone(), paths, None, String::new(), None, move |note| {
        let _ = events.send(note);
    });
    Ok(())
}

/// One of the phone's Linux apps, as the phone's launcher names it (its AppsProvider's `linux.apps`).
#[derive(Debug, PartialEq)]
struct LinuxApp {
    id: String,
    label: String,
    class: String,
    /// See [`PhoneApp::screen`]. A launcher from before there was such an app says nothing about it.
    screen: bool,
}

/// Those of them that this computer can open. `own`: it has windows of ours for the app's.
fn linux_apps_of(v: &serde_json::Value, own: bool) -> Vec<LinuxApp> {
    if v["installed"].as_bool() != Some(true) {
        return Vec::new();
    }
    let all = v["list"].as_array().map(Vec::as_slice).unwrap_or_default().iter();
    all.filter_map(|a| {
        let id = a["id"].as_str().filter(|id| !id.is_empty())?;
        let screen = a["screen"].as_bool() == Some(true);
        (own || screen).then(|| LinuxApp {
            id: id.to_string(),
            label: a["name"].as_str().unwrap_or(id).to_string(),
            class: a["cls"].as_str().unwrap_or("").to_string(),
            screen,
        })
    })
    .collect()
}

/// The phone's apps, in its own launcher's names, A to Z. Icons this
/// computer already has come with them; the rest follow as `apps:icon`, for
/// the `serial` the page asked with.
#[tauri::command(async)]
pub fn apps_list(app: tauri::AppHandle, serial: String) -> Result<Vec<PhoneApp>, String> {
    let way = way_to(&app, &serial);
    let server = host::ensure(&app, &way.serial, &way.phone)?;
    wait_for_opening(&way.serial, Duration::from_secs(4));
    // The page is looked at: the first window is likely now. A server started
    // earlier for the phone's notifications alone skipped the warm-up, and
    // this is where it is asked for — once only, on the phone.
    server.warm();
    let phone = way.phone;
    let list = server.apps()?;
    let mut out = Vec::new();
    let mut table = HashMap::new();
    let mut missing = Vec::new();
    for a in &list {
        let pkg = a["pkg"].as_str().unwrap_or("").to_string();
        if pkg.is_empty() {
            continue;
        }
        let row = Row {
            label: a["label"].as_str().unwrap_or(&pkg).to_string(),
            activity: a["activity"].as_str().unwrap_or("").to_string(),
            updated: a["updated"].as_u64().unwrap_or(0),
            class: String::new(),
        };
        let icon = icons::cached(&app, &phone, &pkg, row.updated);
        if icon.is_none() {
            missing.push(pkg.clone());
        }
        out.push(PhoneApp {
            pkg: pkg.clone(),
            label: row.label.clone(),
            system: a["system"].as_bool().unwrap_or(false),
            kind: "android",
            screen: false,
            icon: icon.map(|png| icons::data_url(&png)),
        });
        table.insert(pkg, row);
    }
    // The phone's Linux apps, beside its Android ones, when it has Linux. One with windows of
    // its own needs a window of ours to show them in, which scrcpy's cannot be: a computer that
    // has none lists only the one that fills Linux's screen, for the Linux tab's window shows
    // that on every computer.
    let mut missing_linux = Vec::new();
    match server.linux_apps() {
        Ok(v) => {
            for LinuxApp { id, label, class, screen } in linux_apps_of(&v, NATIVE_WINDOWS) {
                let pkg = format!("linux:{id}");
                let row = Row { label, activity: String::new(), updated: LINUX_ICON_VERSION, class };
                let icon = icons::cached(&app, &phone, &pkg, LINUX_ICON_VERSION);
                if icon.is_none() {
                    missing_linux.push(id.clone());
                }
                out.push(PhoneApp {
                    pkg: pkg.clone(),
                    label: row.label.clone(),
                    system: false,
                    kind: "linux",
                    screen,
                    icon: icon.map(|png| icons::data_url(&png)),
                });
                table.insert(pkg, row);
            }
        }
        Err(e) => log::info!("apps [{serial}] no Linux apps: {e}"),
    }
    out.sort_by_key(|a| a.label.to_lowercase());
    rows().lock().unwrap().insert(phone.clone(), table.clone());
    if !missing.is_empty() || !missing_linux.is_empty() {
        let (app, serial) = (app.clone(), serial.clone());
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let n = missing.len() + missing_linux.len();
            let mut got = |pkg: String, png: Vec<u8>| {
                let updated = table.get(&pkg).map(|r| r.updated).unwrap_or(0);
                icons::store(&app, &phone, &pkg, updated, &png);
                let _ = app.emit(
                    "apps:icon",
                    serde_json::json!({"serial": serial, "pkg": pkg, "icon": icons::data_url(&png)}),
                );
            };
            let r = server
                .icons(&missing, icons::PX, &mut got)
                .and_then(|()| server.linux_icons(&missing_linux, icons::PX, &mut got));
            match r {
                Ok(()) => log::info!("apps [{serial}] {n} icons in {}ms", t0.elapsed().as_millis()),
                Err(e) => log::warn!("apps [{serial}] icons: {e}"),
            }
        });
    }
    Ok(out)
}

/// Open `pkg` in a window of its own — or bring its window forward if it is open already.
#[tauri::command(async)]
pub fn apps_open(app: tauri::AppHandle, serial: String, pkg: String, device: Option<String>) -> Result<(), String> {
    // On its way by its pin already, waiting for its phone: that one opens it,
    // once — two at once would fight over the app (apps/pin.rs).
    if pin::is_pending(&way_to(&app, &serial).phone, &pkg) {
        return Ok(());
    }
    open(&app, &serial, &pkg, device.unwrap_or_default(), Instant::now(), "the click")
}

/// `since` says what `clicked` was, for the log: the click, or this run starting.
#[cfg(any(windows, target_os = "macos"))]
fn open(
    app: &tauri::AppHandle,
    serial: &str,
    pkg: &str,
    device: String,
    clicked: Instant,
    since: &'static str,
) -> Result<(), String> {
    if let Some(id) = pkg.strip_prefix("linux:") {
        return open_linux(app, serial, id);
    }
    let way = way_to(app, serial);
    let device = if device.is_empty() { way.name.clone() } else { device };
    // The app's window on this phone, whichever way it was opened.
    let phones: HashMap<u64, String> = kept().lock().unwrap().iter().map(|(id, k)| (*id, k.phone.clone())).collect();
    let existing = windows()
        .lock()
        .unwrap()
        .values()
        .find(|w| w.pkg == pkg && w.linux.is_none() && phones.get(&w.id) == Some(&way.phone))
        .cloned();
    if let Some(w) = existing {
        w.focus();
        revive(&w, &device);
        return Ok(());
    }
    open_new(app, &way, pkg, device, clicked, since, None)
}

/// A phone app's window for one of its notifications (notifications/mod.rs):
/// the app's window here brought forward, its key returned for the phone to
/// open the notification in — or, with none open, a new window that opens at
/// it (None). Over the cable when the phone is on one, as any window is.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn open_at_notification(app: &tauri::AppHandle, serial: &str, pkg: &str, key: &str) -> Result<Option<String>, String> {
    let way = way_to(app, serial);
    if let Some(w) = window_of(&way.phone, pkg) {
        w.focus();
        return Ok(Some(w.key()));
    }
    let device = way.name.clone();
    open_new(app, &way, pkg, device, Instant::now(), "the notification's click", Some(key.to_string())).map(|()| None)
}

/// The window of `pkg` from `phone`, if one is open.
#[cfg(any(windows, target_os = "macos"))]
fn window_of(phone: &str, pkg: &str) -> Option<Arc<native::Window>> {
    let phones: HashMap<u64, String> = kept().lock().unwrap().iter().map(|(id, k)| (*id, k.phone.clone())).collect();
    windows()
        .lock()
        .unwrap()
        .values()
        .find(|w| w.pkg == pkg && w.linux.is_none() && phones.get(&w.id).map(String::as_str) == Some(phone))
        .cloned()
}

/// Whether `pkg` from `phone` has a window here now.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn has_window(_app: &tauri::AppHandle, phone: &str, pkg: &str) -> bool {
    window_of(phone, pkg).is_some()
}

/// Whether `pkg` from `phone` has a window here now: scrcpy's, on Linux.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn has_window(app: &tauri::AppHandle, phone: &str, pkg: &str) -> bool {
    app_session(app, phone, pkg).is_some()
}

/// `pkg`'s scrcpy window from `phone`, if one is open, whichever way the phone was reached.
#[cfg(not(any(windows, target_os = "macos")))]
fn app_session(app: &tauri::AppHandle, phone: &str, pkg: &str) -> Option<crate::scrcpy::SessionInfo> {
    let devices = crate::adb::recent_devices(app, Duration::from_secs(3));
    crate::scrcpy::list_mirror_sessions(app.clone())
        .into_iter()
        .find(|s| s.app_package.as_deref() == Some(pkg) && phone_of(&devices, &s.serial) == phone)
}

/// The key of `pkg`'s window from `phone`, if one is open: where a button of
/// its notification that opens something should open it.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn window_key(phone: &str, pkg: &str) -> Option<String> {
    window_of(phone, pkg).map(|w| w.key())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn window_key(_phone: &str, _pkg: &str) -> Option<String> {
    None
}

/// The phone app whose window is the one in front, if one is: its phone and
/// its package. A notification of that app does not pop up over it — the
/// person is looking at it — and goes quietly into the notification center.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn front_app() -> Option<(String, String)> {
    let front = windows().lock().unwrap().values().find(|w| w.is_front()).cloned()?;
    let phone = kept().lock().unwrap().get(&front.id).map(|k| k.phone.clone())?;
    Some((phone, front.pkg.clone()))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn front_app() -> Option<(String, String)> {
    None
}

/// What a window's notes call its phone.
#[cfg(any(windows, target_os = "macos"))]
fn phone_name(device: &str) -> &str {
    if device.is_empty() {
        "your phone"
    } else {
        device
    }
}

/// `pkg` in a new window, over `way` — at one of its notifications (its key), if `notif` says.
#[cfg(any(windows, target_os = "macos"))]
fn open_new(
    app: &tauri::AppHandle,
    way: &Way,
    pkg: &str,
    device: String,
    clicked: Instant,
    since: &'static str,
    notif: Option<String>,
) -> Result<(), String> {
    let serial = way.serial.as_str();
    let phone = way.phone.as_str();
    let opening = Opening::new(serial);
    let server = host::ensure_for_window(app, serial, phone)?;
    let known = rows().lock().unwrap().get(phone).and_then(|t| t.get(pkg).cloned());
    let (row, mut icon) = match known {
        Some(r) => {
            let icon = icons::cached(app, phone, pkg, r.updated);
            (r, icon)
        }
        // Opened before the page listed anything (a pinned taskbar button, at
        // start): not worth waiting for the whole list. The phone names the app
        // as its window opens — until then, its pin does — and its icon here is
        // the last one this computer was given; the list follows for the page.
        None => {
            let (app2, serial2) = (app.clone(), serial.to_string());
            std::thread::spawn(move || {
                if let Err(e) = apps_list(app2, serial2.clone()) {
                    log::info!("apps [{serial2}] listing after an app opened at start: {e}");
                }
            });
            let (updated, icon) = match icons::newest(app, phone, pkg) {
                Some((updated, png)) => (updated, Some(png)),
                None => (0, None),
            };
            (Row { label: pin::label_of(app, pkg), activity: String::new(), updated, class: String::new() }, icon)
        }
    };
    if icon.is_none() {
        let _ = server.icons(&[pkg.to_string()], icons::PX, |_, png| icon = Some(png));
        if let Some(png) = &icon {
            icons::store(app, phone, pkg, row.updated, png);
        }
    }
    // The phone by its own serial, never by the way it is attached now: a
    // Wi-Fi address is another one next time (apps/pin.rs).
    let pinned = pin::Pin::new(phone, pkg);
    #[cfg(windows)]
    let (relaunch, relaunch_icon) = (
        pinned.as_ref().and_then(pin::relaunch_command),
        icon.as_ref()
            .and_then(|png| icons::ico_file(app, phone, pkg, row.updated, png))
            .map(|p| format!("{},0", p.display())),
    );
    // A Mac pins an app, not a window: there is no relaunch to give.
    #[cfg(not(windows))]
    let (relaunch, relaunch_icon) = (None, None);
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let cascade = windows().lock().unwrap().len() as u32;
    let spec = link::Spec {
        id,
        serial: serial.to_string(),
        socket: server.socket.clone(),
        pkg: pkg.to_string(),
        activity: (!row.activity.is_empty()).then(|| row.activity.clone()),
        label: row.label.clone(),
        device,
        icon_png: icon,
        relaunch,
        relaunch_icon,
        cascade,
        linux: None,
        size: None,
        // As its last window closed: a tablet stays one.
        shape: shape::kept(app, pkg),
        direct: on_cable(serial),
        via: via(serial),
        clicked,
        notif,
        game: Some(game::Session::new(app, id, pkg, &row.label)),
    };
    open_window(app, serial, phone, pkg, &row.label, spec, since, opening)?;
    // Its pin, if it has one, opens it from this phone from now on.
    if let Some(p) = &pinned {
        pin::opened(app, p);
    }
    Ok(())
}

/// What the keeper (`keep`) knows of each window.
#[derive(Clone)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
struct Kept {
    /// The phone it shows, whichever way that is attached.
    phone: String,
    /// What its title bar calls the phone.
    device: String,
    /// It has shown its app.
    live: bool,
    /// Its app could not be shown, or its phone did not come back in time.
    failed: Option<Instant>,
    /// When its connection went, while no other has its picture yet: the
    /// keeper makes one again, the fastest way there is.
    lost: Option<Instant>,
    /// It has said it waits for its phone, which no way reaches yet.
    said_waiting: bool,
    /// The person opened it again while it was lost or given up: its app is
    /// opened in it again even if the phone had it back.
    asked: bool,
    /// The keeper is moving it to another way to its phone now.
    busy: bool,
}

#[cfg(any(windows, target_os = "macos"))]
fn kept() -> &'static Mutex<HashMap<u64, Kept>> {
    static K: OnceLock<Mutex<HashMap<u64, Kept>>> = OnceLock::new();
    K.get_or_init(Default::default)
}

/// What wakes the keeper before its next look: a window's connection going, or opened again.
#[cfg(any(windows, target_os = "macos"))]
fn keeper_bell() -> &'static (Mutex<bool>, Condvar) {
    static B: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
    B.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

#[cfg(any(windows, target_os = "macos"))]
fn wake_keeper() {
    let (rung, bell) = keeper_bell();
    *rung.lock().unwrap() = true;
    bell.notify_all();
}

/// While an app's window is open, every KEEP_EVERY — and every
/// KEEP_LOST_EVERY while one waits for its phone: a window whose connection
/// went is moved onto the fastest way to its phone there is now, the same
/// window, for RECONNECT_FOR; one on Wi-Fi moves onto the cable once the
/// cable has settled. Each move is a thread of its own, so one slow phone
/// holds up no other window, and none is ever replaced by another. A phone
/// whose windows go over the cable is made reachable over Wi-Fi as well
/// ([`wifi_beside`]), so that pulling the cable has somewhere to move them.
#[cfg(any(windows, target_os = "macos"))]
fn keep(app: tauri::AppHandle) {
    // When each phone's Wi-Fi link was last asked to be made again.
    let mut wifi_asked: HashMap<String, Instant> = HashMap::new();
    let mut waiting = false;
    loop {
        {
            let (rung, bell) = keeper_bell();
            let most = if waiting { KEEP_LOST_EVERY } else { KEEP_EVERY };
            let (mut rung, _) = bell.wait_timeout_while(rung.lock().unwrap(), most, |r| !*r).unwrap();
            *rung = false;
        }
        let open: Vec<(Arc<native::Window>, Kept)> = {
            let kept = kept().lock().unwrap().clone();
            windows()
                .lock()
                .unwrap()
                .values()
                .filter_map(|w| kept.get(&w.id).map(|k| (w.clone(), k.clone())))
                .collect()
        };
        waiting = open.iter().any(|(_, k)| k.lost.is_some());
        if open.is_empty() {
            continue;
        }
        // A fresh look: it is also what says how long the cable has been in.
        let Ok(devices) = crate::adb::adb_list_devices(app.clone()) else { continue };
        // Each phone whose windows show their apps over a cable that has settled.
        let mut on_the_cable: Vec<(String, String)> = Vec::new();
        for (w, k) in &open {
            let serial = w.serial();
            let settled = crate::adb::attached_for(&serial).is_some_and(|t| t >= CABLE_SETTLE);
            if k.live && k.lost.is_none() && k.failed.is_none() && !k.busy && on_cable(&serial) && settled
                && !on_the_cable.iter().any(|(phone, _)| *phone == k.phone)
            {
                on_the_cable.push((k.phone.clone(), serial));
            }
        }
        for (phone, cable) in &on_the_cable {
            wifi_beside(&app, phone, cable, &devices);
        }
        let mut phones: Vec<&str> = open.iter().map(|(_, k)| k.phone.as_str()).collect();
        phones.sort_unstable();
        phones.dedup();
        for phone in phones {
            crate::wireless::drop_stale(&app, phone, &devices);
        }
        for (w, k) in open {
            if k.busy {
                continue;
            }
            if let Some(since) = k.lost {
                // A phone that is coming back — a cable settling — is waited
                // for a while longer than one that is nowhere.
                let way = best_serial(&devices, &k.phone);
                let most = if way.is_some() { RECONNECT_FOR * 2 } else { RECONNECT_FOR };
                if since.elapsed() >= most {
                    give_up(&w);
                    continue;
                }
                match way {
                    Some(serial) => {
                        let why = if k.asked { Why::Asked } else { Why::Lost };
                        start_moving(&app, &w, &k, serial, why);
                    }
                    None => {
                        if !k.said_waiting {
                            if let Some(k) = kept().lock().unwrap().get_mut(&w.id) {
                                k.said_waiting = true;
                            }
                            let name = phone_name(&k.device);
                            note(&w, Some(format!("Waiting for {name} — plug it back in, or keep it on the same Wi\u{2011}Fi")), true);
                        }
                        if wifi_asked.get(&k.phone).is_none_or(|at| at.elapsed() >= WIFI_AGAIN_EVERY) {
                            wifi_asked.insert(k.phone.clone(), Instant::now());
                            let (app, phone) = (app.clone(), k.phone.clone());
                            std::thread::spawn(move || crate::wireless::reconnect_phone(&app, &phone));
                        }
                    }
                }
                continue;
            }
            if k.failed.is_some() || !k.live {
                continue;
            }
            if let Some(best) = best_serial(&devices, &k.phone) {
                if on_cable(&best) && !on_cable(&w.serial()) {
                    start_moving(&app, &w, &k, best, Why::Cable);
                }
            }
        }
    }
}

/// Each phone's tries at a Wi-Fi link beside its cable ([`wifi_beside`]).
#[derive(Default)]
#[cfg(any(windows, target_os = "macos"))]
struct WifiTry {
    /// A try is running now.
    busy: bool,
    /// When the last one ended, and what it came to.
    last: Option<(Instant, crate::wireless::WifiReady)>,
    /// Since when its windows ask its owner to do something on the phone, and what.
    asking: Option<(Instant, &'static str)>,
}

#[cfg(any(windows, target_os = "macos"))]
fn wifi_tries() -> &'static Mutex<HashMap<String, WifiTry>> {
    static T: OnceLock<Mutex<HashMap<String, WifiTry>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// `phone`, whose windows go over the cable `cable`, made reachable over Wi-Fi
/// as well when it is not (wireless::ready_wifi): pulling the cable then moves
/// its windows there, where with only the cable they could but wait for it.
/// On a thread of its own, as often as [`wifi_again_in`] says. Where the phone
/// asks its owner whether to allow it, or its owner must switch it on, its
/// windows say so, for ASK_FOR.
#[cfg(any(windows, target_os = "macos"))]
fn wifi_beside(app: &tauri::AppHandle, phone: &str, cable: &str, devices: &[crate::adb::DeviceInfo]) {
    let asked_enough = {
        let mut tries = wifi_tries().lock().unwrap();
        let t = tries.entry(phone.to_string()).or_default();
        match t.asking {
            Some((at, text)) if at.elapsed() >= ASK_FOR => {
                t.asking = None;
                Some(text)
            }
            _ => None,
        }
    };
    if let Some(text) = asked_enough {
        unsay(phone, text, None);
    }
    let mut tries = wifi_tries().lock().unwrap();
    let t = tries.entry(phone.to_string()).or_default();
    let has_wifi = devices.iter().any(|d| d.state == "device" && !on_cable(&d.serial) && phone_id(d) == phone);
    if has_wifi || t.busy {
        return;
    }
    if let Some((at, last)) = &t.last {
        match wifi_again_in(last, t.asking.is_some()) {
            Some(wait) if at.elapsed() >= wait => {}
            _ => return,
        }
    }
    t.busy = true;
    drop(tries);
    let (app, phone, cable) = (app.clone(), phone.to_string(), cable.to_string());
    let _ = std::thread::Builder::new().name("apps-wifi".into()).spawn(move || {
        use crate::wireless::WifiReady;
        let got = crate::wireless::ready_wifi(&app, &cable, &phone);
        let (ask, allowed) = {
            let mut tries = wifi_tries().lock().unwrap();
            let t = tries.entry(phone.clone()).or_default();
            let last = t.last.as_ref().map(|(_, r)| r);
            let said = match (last, &got) {
                // Asked, and not allowed yet: nothing new.
                (Some(WifiReady::Asking | WifiReady::Off), WifiReady::Off) => true,
                (last, got) => last == Some(got),
            };
            if !said {
                match &got {
                    WifiReady::Yes(serial) => {
                        log::info!("apps [{cable}] over Wi-Fi as well now, as {serial}: its windows go there if the cable is pulled")
                    }
                    WifiReady::Asking => log::info!("apps [{cable}] the phone asks its owner to allow Wireless debugging on this network"),
                    WifiReady::Refused => log::info!(
                        "apps [{cable}] the phone does not let this computer switch Wireless debugging on (on a Xiaomi phone, \
                         Developer options → USB debugging (Security settings)): its owner can, there"
                    ),
                    WifiReady::Off => log::info!("apps [{cable}] Wireless debugging is off on the phone: its windows wait for the cable if it is pulled"),
                    WifiReady::No(why) => log::info!("apps [{cable}] not over Wi-Fi as well: {why}"),
                    WifiReady::Never => {
                        log::info!("apps [{cable}] no Wireless debugging before Android 11: its windows wait for the cable if it is pulled")
                    }
                }
            }
            // Asked of its owner the first time it comes to that, and once a run.
            let ask = match got {
                WifiReady::Asking => Some(ASK_ALLOW),
                WifiReady::Refused if !said => Some(ASK_TURN_ON),
                _ => None,
            };
            if let Some(text) = ask {
                t.asking = Some((Instant::now(), text));
            }
            let allowed = if matches!(got, WifiReady::Yes(_)) { t.asking.take().map(|(_, text)| text) } else { None };
            t.last = Some((Instant::now(), got));
            t.busy = false;
            (ask, allowed)
        };
        if let Some(text) = ask {
            note_on_cable(&phone, text);
        }
        if let Some(text) = allowed {
            unsay(&phone, text, Some(ALLOWED.into()));
        }
    });
}

/// `text`, kept up, in each window of `phone` that goes over the cable.
#[cfg(any(windows, target_os = "macos"))]
fn note_on_cable(phone: &str, text: &str) {
    let ids: Vec<u64> = kept()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, k)| k.phone == phone && k.lost.is_none())
        .map(|(id, _)| *id)
        .collect();
    let all: Vec<Arc<native::Window>> = {
        let open = windows().lock().unwrap();
        ids.iter().filter_map(|id| open.get(id).cloned()).filter(|w| on_cable(&w.serial())).collect()
    };
    for w in all {
        note(&w, Some(text.to_string()), true);
    }
}

/// `text` taken down from `phone`'s windows where it is still what they say —
/// a window whose cable went says something else by now — and `then` put up,
/// to fade, in its place.
#[cfg(any(windows, target_os = "macos"))]
fn unsay(phone: &str, text: &str, then: Option<String>) {
    let ids: Vec<u64> = kept().lock().unwrap().iter().filter(|(_, k)| k.phone == phone).map(|(id, _)| *id).collect();
    let ids: Vec<u64> = {
        let said = said().lock().unwrap();
        ids.into_iter().filter(|id| said.get(id).map(String::as_str) == Some(text)).collect()
    };
    let all: Vec<Arc<native::Window>> = {
        let open = windows().lock().unwrap();
        ids.iter().filter_map(|id| open.get(id).cloned()).collect()
    };
    for w in all {
        note(&w, then.clone(), false);
    }
}

/// Why a window moves to another way to its phone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
enum Why {
    /// Its connection went.
    Lost,
    /// It is on Wi-Fi, and the cable is in and has settled.
    Cable,
    /// It was opened again on the Apps page, waiting or given up.
    Asked,
}

/// `w` moving to the way `serial` takes to its phone, on a thread of its own.
#[cfg(any(windows, target_os = "macos"))]
fn start_moving(app: &tauri::AppHandle, w: &Arc<native::Window>, k: &Kept, serial: String, why: Why) {
    match kept().lock().unwrap().get_mut(&w.id) {
        Some(k) if !k.busy => k.busy = true,
        _ => return,
    }
    let (app, w, phone, name) = (app.clone(), w.clone(), k.phone.clone(), k.device.clone());
    let _ = std::thread::Builder::new().name("apps-move".into()).spawn(move || {
        match move_window(&app, &w, &phone, &serial, why) {
            Ok(()) => {}
            // Waited for, not failed: the next look tries again.
            Err(e) if e == SETTLING => log::debug!("apps [{serial}] {}: {e}", w.pkg),
            Err(e) => {
                log::info!("apps [{serial}] {}: not over {} yet: {e}", w.pkg, via(&serial));
                // Still where it was, or still waiting: its note says which.
                match why {
                    Why::Cable => note(&w, None, false),
                    _ => note(&w, Some(format!("Reconnecting to {}…", phone_name(&name))), true),
                }
            }
        }
        if let Some(k) = kept().lock().unwrap().get_mut(&w.id) {
            k.busy = false;
        }
    });
}

/// `w` onto the way to its phone that `serial` takes: the same window on the
/// phone if its server is still up — the cable pulled, Wi-Fi still there —
/// else its app opened in it again on a new server, as when a Samsung
/// phone's adbd, restarting as the cable goes, takes the server with it.
/// Either way the same window here, where it was, as it was.
#[cfg(any(windows, target_os = "macos"))]
fn move_window(app: &tauri::AppHandle, w: &Arc<native::Window>, phone: &str, serial: &str, why: Why) -> Result<(), String> {
    let from = w.route();
    let to = via(serial);
    // A server started anew over a cable that has not settled would go with a
    // Samsung phone's adbd, restarting about 5 s after the plug went in; one
    // already running is only reached that way.
    let settled = crate::adb::attached_for(serial).is_some_and(|t| t >= CABLE_SETTLE);
    if on_cable(serial) && !settled && host::adopt(app, serial, phone).is_none() {
        return Err(SETTLING.into());
    }
    note(w, Some(format!("Switching to {to}…")), true);
    let server = host::ensure_for_window(app, serial, phone)?;
    let route = link::Route { serial: serial.to_string(), socket: server.socket.clone(), direct: on_cable(serial), via: to };
    let same = server.socket == from.socket;
    if !same && why == Why::Cable {
        // A window that is fine where it is moves only to the same window.
        return Err("the phone's app server on the cable is not the window's".into());
    }
    let mut done = if same { w.reconnect(route.clone(), false) } else { Err(link::Refused::Unknown) };
    // The window's server has gone, or has no such window: its app opened in
    // it again — unless the phone took the app back meanwhile (opened on the
    // phone), which only the person asking for it here again overrides.
    let again = w.linux.is_none()
        && match &done {
            Err(link::Refused::Unknown) => why != Why::Cable,
            Err(link::Refused::Gone) => why == Why::Asked,
            _ => false,
        };
    if again {
        done = w.reconnect(route, true);
    }
    match done {
        Ok(()) => {
            // Moved: the keeper waits for nothing more, whatever its picture's first frame takes.
            if let Some(k) = kept().lock().unwrap().get_mut(&w.id) {
                k.lost = None;
                k.asked = false;
                k.said_waiting = false;
            }
            server.forget_clipboard();
            // Reached this way: the phone as a whole (the clipboard, the sound) too.
            if !server.alive() {
                let _ = host::ensure_for_window(app, serial, phone);
            }
            log::info!(
                "apps [{serial}] {}: over {to} now, {} (was over {})",
                w.pkg,
                if again { "opened again" } else { "the same window on the phone" },
                from.via
            );
            // The sound's companion of the way it left, let go if no window takes it.
            if from.serial != serial && !windows().lock().unwrap().values().any(|x| x.serial() == from.serial) {
                crate::scrcpy::apps_audio(app, &from.serial, false);
            }
            note(w, Some(now_over(serial).into()), false);
            emit_windows(app);
            Ok(())
        }
        Err(link::Refused::Gone) => {
            log::info!("apps [{serial}] {}: opened on the phone while this computer was away; its window goes", w.pkg);
            w.gone();
            Ok(())
        }
        Err(link::Refused::Unknown) if w.linux.is_some() => {
            // A Linux window is its X window on the phone's server: with that
            // server gone there is nothing here to open again.
            give_up(w);
            Ok(())
        }
        Err(link::Refused::Unknown) => Err("the phone's app server no longer has this window".into()),
        Err(link::Refused::Failed(e)) => Err(e),
    }
}

/// What a move that waits for a cable to settle says: waited for, not failed.
#[cfg(any(windows, target_os = "macos"))]
const SETTLING: &str = "the cable has not settled yet";

/// A window's note — said once: a waiting note the window shows already is
/// not put up again by the next look, which would make its fading start over.
#[cfg(any(windows, target_os = "macos"))]
fn note(w: &native::Window, text: Option<String>, busy: bool) {
    let mut said = said().lock().unwrap();
    match (&text, busy) {
        (Some(t), true) if said.get(&w.id) == Some(t) => return,
        (Some(t), true) => {
            said.insert(w.id, t.clone());
        }
        _ => {
            said.remove(&w.id);
        }
    }
    drop(said);
    w.note(text, busy);
}

/// Each window's waiting note, as last put up.
#[cfg(any(windows, target_os = "macos"))]
fn said() -> &'static Mutex<HashMap<u64, String>> {
    static SAID: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
    SAID.get_or_init(Default::default)
}

/// A window whose phone did not come back in RECONNECT_FOR says so; its app
/// is the phone's again (its server hands it back) until it is opened here.
#[cfg(any(windows, target_os = "macos"))]
fn give_up(w: &native::Window) {
    if let Some(k) = kept().lock().unwrap().get_mut(&w.id) {
        k.lost = None;
        k.asked = false;
        k.failed = Some(Instant::now());
    }
    log::info!("apps [{}] {}: its phone did not come back", w.serial(), w.pkg);
    // On Windows a click on the window, or on its taskbar button — a pin's
    // click finds the window there, and never starts this app — is that.
    let text = if cfg!(windows) {
        "Your phone stopped answering. Click here to bring the app back."
    } else {
        "Your phone stopped answering. Open the app again to bring it back."
    };
    note(w, Some(text.into()), true);
    w.say(Some(text.into()));
}

/// A window waiting for its phone, or given up on it, asked for again: made
/// again from now — and its app taken back from the phone if need be. Nothing
/// for one showing its app.
#[cfg(any(windows, target_os = "macos"))]
fn revive(w: &native::Window, device: &str) {
    let stalled = match kept().lock().unwrap().get_mut(&w.id) {
        Some(k) if k.lost.is_some() || k.failed.is_some() => {
            k.lost = Some(Instant::now());
            k.failed = None;
            k.said_waiting = false;
            k.asked = true;
            true
        }
        _ => false,
    };
    if stalled {
        log::info!("apps [{}] {}: asked for again", w.serial(), w.pkg);
        w.say(None);
        note(w, Some(format!("Reconnecting to {}…", phone_name(device))), true);
        wake_keeper();
    }
}

/// A window for `spec`, kept in the list until it closes, with the app's sound following it here
/// once it shows.
#[cfg(any(windows, target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
fn open_window(
    app: &tauri::AppHandle,
    serial: &str,
    phone: &str,
    pkg: &str,
    label: &str,
    spec: link::Spec,
    since: &'static str,
    mut opening: Opening,
) -> Result<(), String> {
    let id = spec.id;
    let device = spec.device.clone();
    let host = Arc::new(WindowHost {
        app: app.clone(),
        id,
        opened_over: serial.to_string(),
        device: device.clone(),
        pkg: pkg.to_string(),
        label: label.to_string(),
        since,
        settled: AtomicBool::new(false),
        live: AtomicBool::new(false),
    });
    watch_clipboard();
    kept().lock().unwrap().insert(
        id,
        Kept {
            phone: phone.to_string(),
            device,
            live: false,
            failed: None,
            lost: None,
            said_waiting: false,
            asked: false,
            busy: false,
        },
    );
    let window = match native::open(spec, host) {
        Ok(w) => w,
        Err(e) => {
            kept().lock().unwrap().remove(&id);
            return Err(e);
        }
    };
    // The window says when it is no longer opening: its first event.
    opening.armed = false;
    // Opened while its phone is muted: it shows so, and its sound does not come.
    window.show_muted(host::sound_muted(serial));
    windows().lock().unwrap().insert(id, window);
    emit_windows(app);
    static KEEPER: std::sync::Once = std::sync::Once::new();
    let app = app.clone();
    KEEPER.call_once(move || {
        let _ = std::thread::Builder::new().name("apps-keeper".into()).spawn(move || keep(app));
    });
    // Game controllers, read while a phone window is open (doc/game-mode.md).
    gamepad::start();
    #[cfg(debug_assertions)]
    {
        static HOOK: std::sync::Once = std::sync::Once::new();
        HOOK.call_once(game::hook::start);
    }
    Ok(())
}

/// This program's stdin, stdout and stderr are its own. Windows hands them on to
/// whatever is started from here, and some of that runs on: adb's server, a
/// webview's programs. Whoever reads them to their end would then never see it.
#[cfg(windows)]
pub(crate) fn keep_our_pipes() {
    use std::os::windows::io::AsRawHandle;
    use ::windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT};
    for pipe in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
        // SAFETY: a mark on a handle of our own. One that is not there says no.
        let _ = unsafe { SetHandleInformation(HANDLE(pipe), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

/// Every window's speaker as its phone's Mute stands (sound.rs): crossed out while it is on.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn show_muted() {
    let all: Vec<Arc<native::Window>> = windows().lock().unwrap().values().cloned().collect();
    for w in all {
        w.show_muted(host::sound_muted(&w.serial()));
    }
}

/// Whether an Android app's window is open (game controllers are read only then).
#[cfg(any(windows, target_os = "macos"))]
fn any_android_window() -> bool {
    windows().lock().unwrap().values().any(|w| w.linux.is_none())
}

/// The Android app's window in front, if one is: where game controllers go.
/// A debug build's hook may have the newest stand in (`OADX_GAME_HOOK_ANY=1`, game/hook.rs).
#[cfg(any(windows, target_os = "macos"))]
fn front_android_window() -> Option<Arc<native::Window>> {
    let all = windows().lock().unwrap();
    if cfg!(debug_assertions) && std::env::var("OADX_GAME_HOOK_ANY").as_deref() == Ok("1") {
        return all.values().filter(|w| w.linux.is_none()).max_by_key(|w| w.id).cloned();
    }
    all.values().find(|w| w.linux.is_none() && w.is_front()).cloned()
}

/// The game controls of the phone window in front — or, `any`, of the newest one (the debug hook's).
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn game_front(any: bool) -> Option<Arc<game::Session>> {
    let all = windows().lock().unwrap();
    let w = if any { all.values().filter(|w| w.game().is_some()).max_by_key(|w| w.id) } else { all.values().find(|w| w.is_front()) };
    w.and_then(|w| w.game())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn game_front(_any: bool) -> Option<Arc<game::Session>> {
    None
}

/// The debug hook's `reconnect`: the connection of the phone window in front
/// (or, `any`, the newest) made again the way it goes now — as a move between
/// the cable and Wi‑Fi makes it, without leaving the cable.
#[cfg(all(debug_assertions, any(windows, target_os = "macos")))]
pub(crate) fn reconnect_front(any: bool) -> Result<(), String> {
    let w = {
        let all = windows().lock().unwrap();
        let w = if any { all.values().filter(|w| w.game().is_some()).max_by_key(|w| w.id) } else { all.values().find(|w| w.is_front()) };
        w.cloned().ok_or("no phone window in front")?
    };
    let route = w.route();
    w.reconnect(route, false).map_err(|e| format!("{e:?}"))
}

#[cfg(all(debug_assertions, not(any(windows, target_os = "macos"))))]
pub(crate) fn reconnect_front(_any: bool) -> Result<(), String> {
    Err("no phone windows here".into())
}

/// The debug hook's `controller`: More's "Use phone as game controller" in
/// the phone window in front (or, `any`, the newest), as its menu item does it.
#[cfg(all(debug_assertions, any(windows, target_os = "macos")))]
pub(crate) fn controller_front(any: bool) -> Result<(), String> {
    let w = {
        let all = windows().lock().unwrap();
        let w = if any { all.values().filter(|w| w.game().is_some()).max_by_key(|w| w.id) } else { all.values().find(|w| w.is_front()) };
        w.cloned().ok_or("no phone window in front")?
    };
    w.use_phone_controller();
    Ok(())
}

#[cfg(all(debug_assertions, not(any(windows, target_os = "macos"))))]
pub(crate) fn controller_front(_any: bool) -> Result<(), String> {
    Err("no phone windows here".into())
}

/// What a window of this app asks of it: its news, the clipboard, its sound
/// menu, a drop. The way the window reaches its phone is the window's own,
/// and changes: it is asked of the window each time.
#[cfg(any(windows, target_os = "macos"))]
struct WindowHost {
    app: tauri::AppHandle,
    id: u64,
    /// The serial it opened over: what the page waits on while it opens.
    opened_over: String,
    /// What its title bar calls the phone.
    device: String,
    pkg: String,
    label: String,
    since: &'static str,
    /// Its first event says the window is no longer opening.
    settled: AtomicBool,
    /// It has shown its app.
    live: AtomicBool,
}

#[cfg(any(windows, target_os = "macos"))]
impl WindowHost {
    /// The window, while it is open.
    fn window(&self) -> Option<Arc<native::Window>> {
        windows().lock().unwrap().get(&self.id).cloned()
    }

    /// The way it reaches its phone now: its serial and the server's socket.
    fn route(&self) -> Option<link::Route> {
        self.window().map(|w| w.route())
    }

    fn serial(&self) -> String {
        self.route().map(|r| r.serial).unwrap_or_else(|| self.opened_over.clone())
    }

    /// The phone it shows, whichever way that is attached.
    fn phone(&self) -> Option<String> {
        kept().lock().unwrap().get(&self.id).map(|k| k.phone.clone())
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl link::Host for WindowHost {
    fn event(&self, e: link::Event) {
        let (app, pkg) = (&self.app, &self.pkg);
        if !self.settled.swap(true, Ordering::SeqCst) {
            opening_changed(&self.opened_over, false);
        }
        let serial = self.serial();
        match e {
            link::Event::Live(after) => {
                self.live.store(true, Ordering::SeqCst);
                if let Some(k) = kept().lock().unwrap().get_mut(&self.id) {
                    k.live = true;
                    // Opened again from the page, it is back.
                    k.lost = None;
                    k.failed = None;
                    k.asked = false;
                }
                // Over the cable, the phone is made reachable over Wi-Fi as
                // well: the sooner, the sooner the cable can be pulled.
                wake_keeper();
                log::info!("apps [{serial}] {pkg}: on screen {}ms after {}", after.as_millis(), self.since);
                let _ = app.emit("apps:live", serde_json::json!({"serial": serial, "pkg": pkg, "ms": after.as_millis() as u64}));
                // The app's sound comes here with it, as the desktop's does —
                // once its picture has: the sound's own server is a second
                // JVM starting on the phone, which slowed the window it came with.
                crate::scrcpy::apps_audio(app, &serial, true);
                // And the phone's screen is offered as its touchpad, and as a game controller.
                if let Some(phone) = self.phone() {
                    pad::showing(&serial, &phone);
                    controller::showing(&serial, &phone);
                }
                // Game controls come back on, if they were on when this game's window last had them.
                if let Some(g) = self.window().and_then(|w| w.game()) {
                    g.live();
                }
            }
            link::Event::Failed(message) => {
                log::warn!("apps [{serial}] {pkg}: {message}");
                if let Some(k) = kept().lock().unwrap().get_mut(&self.id) {
                    k.failed = Some(Instant::now());
                    k.lost = None;
                }
                // A window that was showing its app says so itself: the page
                // only hears of one that never got its app.
                if !self.live.load(Ordering::SeqCst) {
                    let _ = app.emit(
                        "apps:problem",
                        serde_json::json!({"serial": serial, "pkg": pkg, "label": self.label, "message": message}),
                    );
                }
            }
            link::Event::Lost => {
                if let Some(k) = kept().lock().unwrap().get_mut(&self.id) {
                    if k.lost.is_none() {
                        k.lost = Some(Instant::now());
                        k.said_waiting = false;
                    }
                }
                if let Some(w) = self.window() {
                    note(&w, Some(format!("Reconnecting to {}…", phone_name(&self.device))), true);
                    // Game controls let go of everything and give the mouse back over "Reconnecting…".
                    if let Some(g) = w.game() {
                        g.blur();
                    }
                }
                wake_keeper();
            }
            link::Event::Back(after) => {
                if let Some(k) = kept().lock().unwrap().get_mut(&self.id) {
                    k.lost = None;
                    k.failed = None;
                    k.asked = false;
                    k.said_waiting = false;
                }
                let route = self.route();
                let to = route.as_ref().map_or("", |r| r.via);
                log::info!("apps [{serial}] {pkg}: its picture is back over {to}, {}ms after the last connection went", after.as_millis());
                if let Some(w) = self.window() {
                    w.say(None);
                    // On a server started anew, its Mute is gone with the one before.
                    w.show_muted(host::sound_muted(&serial));
                }
                // The sound follows the window to the way it takes now.
                crate::scrcpy::apps_audio(app, &serial, true);
                // So do the touchpad and the game controller, on a server that may be a new one.
                if let Some(phone) = self.phone() {
                    pad::showing(&serial, &phone);
                    controller::showing(&serial, &phone);
                }
                // Game controls' fingers and controllers go again by themselves: each
                // follows the connection's generation (game/mod.rs, gamepad.rs).
            }
            link::Event::Closed => {
                let was = kept().lock().unwrap().remove(&self.id);
                said().lock().unwrap().remove(&self.id);
                let (window, last) = {
                    let mut all = windows().lock().unwrap();
                    let window = all.remove(&self.id);
                    (window, !all.values().any(|w| w.serial() == serial))
                };
                if let Some(g) = window.as_ref().and_then(|w| w.game()) {
                    g.closed();
                }
                if last {
                    crate::scrcpy::apps_audio(app, &serial, false);
                }
                // The phone's last window here: its screen is no longer offered as a touchpad, or a controller.
                if let Some(k) = &was {
                    if !kept().lock().unwrap().values().any(|o| o.phone == k.phone) {
                        pad::closed(&k.phone);
                        controller::closed(&k.phone);
                    }
                }
                // Closed while its connection was gone: its app waits for this
                // computer on the phone's server, and goes back to the phone —
                // or closes there, as its window asked — over whichever way
                // reaches the phone first, tried as the keeper tries until the
                // phone has been told or has stopped waiting (RECONNECT_FOR).
                if let (Some(k), Some(w)) = (was, window) {
                    if let Some(lost) = k.lost {
                        let app = app.clone();
                        std::thread::spawn(move || loop {
                            let devices = crate::adb::recent_devices(&app, Duration::from_secs(1));
                            if let Some(serial) = best_serial(&devices, &k.phone) {
                                if w.hand_back(&link::Route { serial, ..w.route() }) {
                                    return;
                                }
                            }
                            if lost.elapsed() >= RECONNECT_FOR {
                                log::info!("apps [{}] {}: closed while its phone was away, which did not come back; the phone gives the app back itself", w.serial(), w.pkg);
                                return;
                            }
                            std::thread::sleep(KEEP_LOST_EVERY);
                        });
                    }
                }
                emit_windows(app);
                // The last window of a run a pin started ends the run.
                pin::window_gone(app, false);
            }
        }
    }

    fn clip(&self, why: clipboard::For) -> Result<Option<clipboard::Clip>, String> {
        copied::for_phone(&self.serial(), why)
    }

    fn sound_menu(&self) -> Vec<sound::Item> {
        sound::menu_for(&(&self.app).into(), &self.serial())
    }

    fn pick_sound(&self, choice: sound::Choice, window: Arc<dyn link::Surface>) {
        sound::pick(&(&self.app).into(), &self.serial(), choice, window);
    }

    fn dropped(&self, paths: Vec<PathBuf>, on: Option<drops::On>, window: Arc<dyn link::Surface>) {
        let Some(route) = self.route() else { return };
        // A Linux app's window: its app is X's, which hears no Android drop. To Download.
        let on = on.filter(|_| !self.pkg.starts_with("linux:"));
        let app = self.label.clone();
        drops::send(route.serial, route.socket, paths, on, app, None, move |n| window.note(Some(n.text), n.busy));
    }

    fn touchpad(&self, window: Arc<dyn link::Surface>) {
        let Some(phone) = self.phone() else { return };
        pad::open_now(&self.app, &self.serial(), &phone, window);
    }

    fn controller(&self, window: Arc<dyn link::Surface>) {
        let Some(phone) = self.phone() else { return };
        controller::open_now(&self.app, &self.serial(), &phone, window);
    }

    fn activated(&self) {
        let Some(w) = self.window() else { return };
        let device = self.device.clone();
        // Off the window's thread, which the keeper waits on.
        std::thread::spawn(move || revive(&w, &device));
    }

    /// The app as an application of its own in the Dock (apps/pin.rs), with
    /// its icon at the Dock's size from the phone: the window's is a title bar's.
    #[cfg(target_os = "macos")]
    fn keep_in_dock(&self, window: Arc<dyn link::Surface>) {
        let Some(want) = self.phone().and_then(|phone| pin::Pin::new(&phone, &self.pkg)) else { return };
        let (app, serial) = (self.app.clone(), self.serial());
        std::thread::spawn(move || {
            let label = window.label();
            window.note(Some(format!("Putting {label} in the Dock\u{2026}")), true);
            let mut icon = None;
            if let Some(server) = host::running(&serial) {
                let _ = server.icons(std::slice::from_ref(&want.pkg), 256, |_, png| icon = Some(png));
            }
            let said = pin::keep_in_dock(&app, &want, &label, icon.as_deref()).unwrap_or_else(|e| e);
            window.note(Some(said), false);
        });
    }

    fn keep_shape(&self, kept: shape::Shape) {
        if self.pkg.starts_with("linux:") {
            return;
        }
        log::info!(
            "apps [{}] {}: closed at {:.0}×{:.0} points{}; its next window opens so",
            self.serial(),
            self.pkg,
            kept.w,
            kept.h,
            if kept.max { ", maximised" } else { "" },
        );
        shape::keep(&self.app, &self.pkg, kept);
    }

    fn copying(&self, window: Arc<dyn link::Surface>) {
        if let Some(phone) = self.phone() {
            copied::asked(&phone, window);
        }
    }
}

/// Text the phone sent ("Send to computer", send/inbox.rs), on this computer's
/// clipboard — what the control connection's reader does with the phone's
/// copied text, and with the same guard: the phone's server is told it is
/// that text, so the clipboard watcher does not hand it straight back.
pub(crate) fn from_phone_clipboard(app: &tauri::AppHandle, phone: &str, text: &str) -> bool {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    if let Some(server) = host::of_phone(phone) {
        *server.clip_last.lock().unwrap() = text.to_string();
    }
    if clipboard::left_alone() {
        return false;
    }
    // Whether it is there: "Copied" is said only when it is.
    match app.clipboard().write_text(text.to_string()) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("apps: cannot set this computer's clipboard: {e}");
            false
        }
    }
}

/// The window of `phone` in front, or else its first: where what happens to the phone as a whole is said.
#[cfg(any(windows, target_os = "macos"))]
fn front_of(phone: &str) -> Option<Arc<native::Window>> {
    let mut ids: Vec<u64> = kept().lock().unwrap().iter().filter(|(_, k)| k.phone == phone).map(|(id, _)| *id).collect();
    ids.sort();
    let open = windows().lock().unwrap();
    let mine: Vec<Arc<native::Window>> = ids.iter().filter_map(|id| open.get(id).cloned()).collect();
    mine.iter().find(|w| w.is_front()).or(mine.first()).cloned()
}

/// A three-finger gesture on the phone's touchpad, carried out over the
/// phone's windows here (apps/pad.rs): the next or the previous of them in
/// front, in the order they opened, or the one in front maximised or put back.
#[cfg(any(windows, target_os = "macos"))]
fn window_act(a: pad::Act) {
    let mut all: Vec<Arc<native::Window>> = windows().lock().unwrap().values().cloned().collect();
    all.sort_by_key(|w| w.id);
    let n = all.len();
    let front = all.iter().position(|w| w.is_front());
    match a {
        pad::Act::Maximize => {
            if let Some(i) = front {
                all[i].toggle_maximized();
            }
        }
        pad::Act::Next | pad::Act::Previous if n > 0 => {
            let at = match front {
                Some(i) if a == pad::Act::Next => (i + 1) % n,
                Some(i) => (i + n - 1) % n,
                None => 0,
            };
            all[at].focus();
        }
        _ => {}
    }
}

/// The phone window `id` shows, while it is open (apps/controller.rs).
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn phone_of_window(id: u64) -> Option<String> {
    kept().lock().unwrap().get(&id).map(|k| k.phone.clone())
}

/// No windows of ours on this computer: none shows a phone.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn phone_of_window(_id: u64) -> Option<String> {
    None
}

/// A note in every window of `phone` here — the touchpad or the game
/// controller kept off its screen, and back (apps/pad.rs, apps/controller.rs).
#[cfg(any(windows, target_os = "macos"))]
fn note_phone(phone: &str, text: Option<String>, busy: bool) {
    let ids: Vec<u64> = kept().lock().unwrap().iter().filter(|(_, k)| k.phone == phone).map(|(id, _)| *id).collect();
    let all: Vec<Arc<native::Window>> = {
        let open = windows().lock().unwrap();
        ids.iter().filter_map(|id| open.get(id).cloned()).collect()
    };
    for w in all {
        note(&w, text.clone(), busy);
    }
}

/// What is copied on this computer goes to every phone with a window here (copied.rs).
#[cfg(any(windows, target_os = "macos"))]
fn watch_clipboard() {
    copied::watch(|| {
        let mut serials: Vec<String> = windows().lock().unwrap().values().map(|w| w.serial()).collect();
        serials.sort();
        serials.dedup();
        serials
    });
}

/// Elsewhere, scrcpy's own window does it: a display of its own for the app,
/// which follows the window. The same phone and the same app, without this
/// computer's GPU path — and without the phone's Linux apps, which are not
/// Android packages scrcpy could start (they are not listed here).
#[cfg(not(any(windows, target_os = "macos")))]
fn open(
    app: &tauri::AppHandle,
    serial: &str,
    pkg: &str,
    _device: String,
    _clicked: Instant,
    _since: &'static str,
) -> Result<(), String> {
    if pkg.starts_with("linux:") {
        return Err("Linux apps open in windows of their own on Windows and Mac. Here, open Linux's desktop from the Linux tab.".into());
    }
    let way = way_to(app, serial);
    let row = rows().lock().unwrap().get(&way.phone).and_then(|t| t.get(pkg).cloned());
    let label = row.map(|r| r.label).unwrap_or_else(|| pin::label_of(app, pkg));
    // Its window open already, whichever way the phone was reached: brought
    // forward where this computer lets one app raise another's window. Linux
    // does not (embed::activate), and the person is told where it is instead
    // of nothing happening.
    if let Some(session) = app_session(app, &way.phone, pkg) {
        return crate::scrcpy::focus_session(app.clone(), session.session_key).map_err(|_| {
            format!("{label} is open already, in a window of its own. Switch to it from your dock, or with Alt+Tab")
        });
    }
    let mut options: crate::scrcpy::MirrorOptions = serde_json::from_value(serde_json::json!({
        "serial": way.serial,
        "appPackage": pkg,
        "newDisplay": "412x915/160",
        "vdNoDecorations": true,
        "windowTitle": label,
        "audio": false,
        "keepActive": true,
    }))
    .map_err(|e| e.to_string())?;
    // A desktop entry for the window, which a dock shows it as, by name and
    // icon, and pins: the window's app id is the entry's (apps/pin.rs).
    if let Some(p) = pin::Pin::new(&way.phone, pkg) {
        let entry = pin::entry(app, &p, &label);
        options.app_id = Some(entry.app_id);
        options.icon_dir = entry.icon_dir;
    }
    crate::scrcpy::start_mirror(app.clone(), options).map(|_| ())
}

/// The windows of this module that are open: those that end with this app.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn app_windows() -> Vec<OpenWindow> {
    let phones: HashMap<u64, String> = kept().lock().unwrap().iter().map(|(id, k)| (*id, k.phone.clone())).collect();
    windows()
        .lock()
        .unwrap()
        .values()
        .map(|w| OpenWindow {
            id: w.id,
            serial: w.serial(),
            phone: phones.get(&w.id).cloned().unwrap_or_else(|| w.serial()),
            pkg: w.pkg.clone(),
            label: w.label.clone(),
        })
        .collect()
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn app_windows() -> Vec<OpenWindow> {
    Vec::new()
}

/// Every window with an app of a phone in it: ours, and the one the Linux tab opens for a Linux
/// that has one program and no desktop (phonelink/mod.rs). That one is no window of this module,
/// and is here for the dot under the app's icon alone: its number is no window's.
fn open_windows(app: &tauri::AppHandle) -> Vec<OpenWindow> {
    let mut all = app_windows();
    all.extend(crate::phonelink::shown(app).into_iter().map(|phone| OpenWindow {
        id: 0,
        serial: phone.clone(),
        phone,
        pkg: format!("linux:{}", crate::phonelink::PROGRAM_ID),
        label: crate::phonelink::PROGRAM.to_string(),
    }));
    all
}

/// A window with a phone's app in it has come or gone.
pub(crate) fn emit_windows(app: &tauri::AppHandle) {
    let _ = app.emit("apps:windows", open_windows(app));
}

/// The app windows that are open.
#[tauri::command]
pub fn apps_windows(app: tauri::AppHandle) -> Vec<OpenWindow> {
    open_windows(&app)
}

/// Close a phone's app windows (every phone's, without one), each app back on its phone.
#[tauri::command]
pub fn apps_close(serial: Option<String>) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let all: Vec<Arc<native::Window>> = windows().lock().unwrap().values().cloned().collect();
        for w in all {
            if serial.as_deref().map_or(true, |s| s == w.serial()) {
                w.close();
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = serial;
}

/// A line about a paste, or a drop on the main window, while it goes, as a window's strip says it of a drop:
/// `busy` while more is coming, and `failed` when something did not land —
/// none of it, or not all of it.
#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub text: String,
    pub busy: bool,
    pub failed: bool,
}

/// How many files a paste would send: what this computer's clipboard holds.
/// 0 when it holds none — text alone is not a file, and the page greys Paste out.
#[tauri::command]
pub fn apps_clipboard_files() -> usize {
    clipboard::files().len()
}

/// Paste: the files on this computer's clipboard to the phone, exactly as
/// dropping them on a window sends them — into its Download folder, an APK
/// installed instead (doc/apps-on-pc.md, "Dropping files"). `events` hears
/// how it goes, line by line.
#[tauri::command(async)]
pub fn apps_paste(app: tauri::AppHandle, serial: String, events: Channel<Note>) -> Result<usize, String> {
    let paths = clipboard::files();
    if paths.is_empty() {
        return Err("Copy a file on this computer first".into());
    }
    let count = paths.len();
    to_download(&app, &serial, paths, events)?;
    Ok(count)
}

/// This app is exiting: every window closes, and every phone's server stops —
/// which puts every app back on its phone. Wireless debugging switched on for
/// the windows goes off again.
pub fn shutdown(app: &tauri::AppHandle) {
    apps_close(None);
    host::stop_all();
    crate::wireless::let_wifi_go(app);
}

/// An app asked for on the command line: `--phone-app <phone> <pkg>`, which
/// is what a phone app pinned to the taskbar or the Dock runs (apps/pin.rs).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupApp {
    /// The phone's `ro.serialno` — an older pin's adb serial.
    pub serial: String,
    pub pkg: String,
}

fn startup() -> &'static Mutex<Option<StartupApp>> {
    static S: OnceLock<Mutex<Option<StartupApp>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// The app this run was started to open, if it was: the window asks before it
/// does anything else, and opens no desktop by itself when there is one.
#[tauri::command]
pub fn apps_startup() -> Option<StartupApp> {
    startup().lock().unwrap().clone()
}

/// This run was started for one phone app: open it as soon as its phone is
/// there — adb may still be starting, a Wi-Fi phone still on its way back.
pub fn open_at_startup(app: &tauri::AppHandle, argv: &[String]) {
    let Some(want) = pin::Pin::from_args(argv) else { return };
    *startup().lock().unwrap() = Some(StartupApp { serial: want.phone.clone(), pkg: want.pkg.clone() });
    pin::open(app, want, process_start(), "this run started");
}

/// `--phone-app` handed to the running app by a second start (a pinned
/// taskbar button clicked while the app is open). True if it was that.
pub fn open_from_args(app: &tauri::AppHandle, argv: &[String]) -> bool {
    let Some(want) = pin::Pin::from_args(argv) else { return false };
    pin::open(app, want, Instant::now(), "the taskbar click");
    true
}

/// URLs this app was asked to open (macOS): a phone app kept in the Dock,
/// clicked there while this app runs — or as it starts, beside the command
/// line that asks for the same app, which is then opened once. A URL only
/// says which of those apps: each opens from the phone it was kept for, and
/// one naming another phone is no Dock app's.
#[cfg(target_os = "macos")]
pub fn open_from_urls<'a>(app: &tauri::AppHandle, urls: impl IntoIterator<Item = &'a str>) {
    for url in urls {
        let asked = pin::Pin::from_url(url);
        match asked.as_ref().and_then(|a| pin::kept(app, &a.pkg).filter(|kept| kept == a)) {
            Some(want) => pin::open(app, want, Instant::now(), "the Dock click"),
            None => log::warn!("pin: {url} is not a phone app kept in the Dock, from the phone it was kept for; not opened"),
        }
    }
}

/// The pinned apps on their way to a window (apps/pin.rs): the page's
/// spinner, and the app it names while the phone is not here.
#[tauri::command]
pub fn apps_pending() -> Vec<pin::Pending> {
    pin::pending_now()
}

/// One app window with nothing else of the app around it — for trying the
/// window on a phone by hand (examples/app_window.rs), against a server the
/// caller started. Returns when the window closes.
#[cfg(windows)]
pub fn probe(serial: &str, socket: &str, pkg: &str, label: &str, icon_png: Option<Vec<u8>>) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let host = Arc::new(ProbeHost { serial: serial.to_string(), socket: socket.to_string(), closed: Mutex::new(tx) });
    let spec = link::Spec {
        id: 0,
        serial: serial.to_string(),
        socket: socket.to_string(),
        pkg: pkg.to_string(),
        activity: None,
        label: label.to_string(),
        device: "probe".into(),
        icon_png,
        relaunch: None,
        relaunch_icon: None,
        cascade: 0,
        linux: None,
        size: None,
        shape: None,
        direct: on_cable(serial),
        via: via(serial),
        clicked: Instant::now(),
        notif: None,
        game: None,
    };
    let _window = win::open(spec, host)?;
    let _ = rx.recv();
    Ok(())
}

/// The probe's window has no app around it: no clipboard and no sound menu
/// (both are the app's settings), but a drop reaches the phone as it would.
#[cfg(windows)]
struct ProbeHost {
    serial: String,
    socket: String,
    closed: Mutex<std::sync::mpsc::Sender<()>>,
}

#[cfg(windows)]
impl link::Host for ProbeHost {
    fn event(&self, e: link::Event) {
        match e {
            link::Event::Live(after) => log::info!("probe: on screen {}ms after opening", after.as_millis()),
            link::Event::Failed(m) => log::warn!("probe: {m}"),
            // The probe has no keeper: a window whose connection went stays as it is.
            link::Event::Lost => log::warn!("probe: the connection went"),
            link::Event::Back(after) => log::info!("probe: back {}ms after the connection went", after.as_millis()),
            link::Event::Closed => {
                let _ = self.closed.lock().unwrap().send(());
            }
        }
    }

    fn clip(&self, _why: clipboard::For) -> Result<Option<clipboard::Clip>, String> {
        Ok(None)
    }

    fn sound_menu(&self) -> Vec<sound::Item> {
        Vec::new()
    }

    fn pick_sound(&self, _choice: sound::Choice, _window: Arc<dyn link::Surface>) {}

    fn dropped(&self, paths: Vec<PathBuf>, on: Option<drops::On>, window: Arc<dyn link::Surface>) {
        let app = window.label();
        drops::send(self.serial.clone(), self.socket.clone(), paths, on, app, None, move |n| window.note(Some(n.text), n.busy));
    }

    fn touchpad(&self, window: Arc<dyn link::Surface>) {
        window.note(Some("The phone's touchpad needs the app around the window".into()), false);
    }

    fn controller(&self, window: Arc<dyn link::Surface>) {
        window.note(Some("The phone's game controller needs the app around the window".into()), false);
    }

    /// The copy key goes to the app all the same; with no clipboard here, nothing comes back.
    fn copying(&self, _window: Arc<dyn link::Surface>) {}
}

// ── the phone's Linux apps ──

/// A Linux app's window opens when the app maps it, so opening the app only
/// asks the phone to run it — at the size and density a window here would
/// have, which is what its X screen starts at.
#[cfg(any(windows, target_os = "macos"))]
fn open_linux(app: &tauri::AppHandle, serial: &str, id: &str) -> Result<(), String> {
    // Its windows come from the server that runs it: over the cable when there is one.
    let way = way_to(app, serial);
    let serial = way.serial.as_str();
    let server = host::ensure(app, serial, &way.phone)?;
    let scale = native::screen_scale();
    let (w, h) = ((1024.0 * scale) as u32, (720.0 * scale) as u32);
    let dpi = (96.0 * scale).round() as u32;
    log::info!("apps [{serial}] running Linux's {id} at {w}x{h}, {dpi} dpi");
    server.linux_run(id, w, h, dpi)
}

/// What a Linux app's windows did, from the phone: a window to open here, a
/// title, one gone.
pub(crate) fn linux_event(app: &tauri::AppHandle, serial: &str, v: &serde_json::Value) {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let xid = v["xid"].as_i64().unwrap_or(0) as i32;
        let title = v["title"].as_str().unwrap_or("").to_string();
        let socket = host::running(serial).map(|s| s.socket.clone()).unwrap_or_default();
        let mine = |w: &&Arc<native::Window>| w.linux == Some(xid) && w.route().socket == socket;
        match v["kind"].as_str() {
            Some("open") if xid != 0 => {
                let (app, serial, v) = (app.clone(), serial.to_string(), v.clone());
                let mapped = Instant::now();
                std::thread::spawn(move || open_linux_window(&app, &serial, xid, &title, &v, mapped));
            }
            Some("title") => {
                if let Some(w) = windows().lock().unwrap().values().find(mine) {
                    w.set_title(&title);
                }
            }
            Some("closed") => {
                if let Some(w) = windows().lock().unwrap().values().find(mine) {
                    w.gone();
                }
            }
            _ => {}
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, serial, v);
}

#[cfg(any(windows, target_os = "macos"))]
fn open_linux_window(app: &tauri::AppHandle, serial: &str, xid: i32, title: &str, v: &serde_json::Value, mapped: Instant) {
    let Some(server) = host::running(serial) else { return };
    if let Some(w) = windows().lock().unwrap().values().find(|w| w.linux == Some(xid) && w.route().socket == server.socket) {
        w.focus();
        return;
    }
    let devices = crate::adb::recent_devices(app, Duration::from_secs(3));
    let phone = phone_of(&devices, serial);
    let device = devices
        .iter()
        .find(|d| d.serial == serial)
        .and_then(|d| d.name.clone().or_else(|| (!d.model.is_empty()).then(|| d.model.clone())))
        .unwrap_or_default();
    // Its app, by window class: the icon on the window and its taskbar button.
    let class = v["cls"].as_str().unwrap_or("").to_lowercase();
    let instance = v["instance"].as_str().unwrap_or("").to_lowercase();
    let found = rows().lock().unwrap().get(&phone).and_then(|t| {
        t.iter()
            .filter(|(pkg, _)| pkg.starts_with("linux:"))
            .find(|(pkg, r)| {
                let id = pkg.trim_start_matches("linux:").to_lowercase();
                let c = r.class.to_lowercase();
                (!c.is_empty() && (c == class || c == instance)) || id == instance || id == class
            })
            .map(|(pkg, r)| (pkg.clone(), r.clone()))
    });
    let (app_pkg, app_label) = match &found {
        Some((pkg, r)) => (pkg.clone(), r.label.clone()),
        None => (format!("linux:{}", if instance.is_empty() { "app" } else { &instance }), "Linux".to_string()),
    };
    let icon = icons::cached(app, &phone, &app_pkg, LINUX_ICON_VERSION);
    let label = if title.is_empty() { app_label.clone() } else { title.to_string() };
    let w = v["w"].as_u64().unwrap_or(0) as u32;
    let h = v["h"].as_u64().unwrap_or(0) as u32;
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let cascade = windows().lock().unwrap().len() as u32;
    let spec = link::Spec {
        id,
        serial: serial.to_string(),
        socket: server.socket.clone(),
        pkg: app_pkg.clone(),
        activity: None,
        label: label.clone(),
        device,
        icon_png: icon,
        relaunch: None,
        relaunch_icon: None,
        cascade,
        linux: Some(xid),
        size: (w > 0 && h > 0).then_some((w, h)),
        shape: None,
        direct: on_cable(serial),
        via: via(serial),
        clicked: mapped,
        notif: None,
        game: None,
    };
    if let Err(e) = open_window(app, serial, &phone, &app_pkg, &label, spec, "Linux mapped it", Opening::new(serial)) {
        log::warn!("apps [{serial}] Linux window 0x{xid:x}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::DeviceInfo;

    #[test]
    fn a_linux_app_is_listed_where_it_can_be_opened() {
        let app = |id: &str, label: &str, class: &str, screen| LinuxApp { id: id.into(), label: label.into(), class: class.into(), screen };
        // A Linux with a desktop, and a launcher that does not say more yet.
        let desktop = serde_json::json!({"installed": true, "list": [
            {"id": "firefox", "name": "Firefox", "cls": "firefox-esr"},
            {"id": "", "name": "nothing"},
            {"id": "mousepad", "screen": false},
        ]});
        assert_eq!(linux_apps_of(&desktop, true), [app("firefox", "Firefox", "firefox-esr", false), app("mousepad", "mousepad", "", false)]);
        assert_eq!(linux_apps_of(&desktop, false), [], "scrcpy's window can show none of them");
        // One without: the Linux tab's window shows its app, on every computer.
        let small = serde_json::json!({"installed": true, "list": [{"id": "oadx-messages", "name": "Messages", "cls": "oadx-messages", "screen": true}]});
        for own in [true, false] {
            assert_eq!(linux_apps_of(&small, own), [app("oadx-messages", "Messages", "oadx-messages", true)]);
        }
        assert_eq!(linux_apps_of(&serde_json::json!({"installed": false, "list": small["list"]}), true), []);
        assert_eq!(linux_apps_of(&serde_json::json!({"supported": false}), true), []);
    }

    fn device(serial: &str, state: &str, hardware: &str) -> DeviceInfo {
        DeviceInfo {
            serial: serial.into(),
            state: state.into(),
            model: "SM-S938B".into(),
            product: String::new(),
            connection: if on_cable(serial) { "usb" } else { "wifi" }.into(),
            brand: None,
            android_version: None,
            hardware_serial: Some(hardware.into()),
            name: None,
        }
    }

    #[test]
    fn a_phone_is_known_whichever_way_it_is_attached() {
        let list = [device("192.168.1.20:5555", "device", "R5CT30ABC")];
        assert_eq!(phone_of(&list, "192.168.1.20:5555"), "R5CT30ABC");
        // Not in the list: a cable's serial is the phone's own, an mDNS name carries it.
        assert_eq!(phone_of(&list, "R5CT30ABC"), "R5CT30ABC");
        assert_eq!(phone_of(&[], "adb-R5CT30ABC-vWgJpq._adb-tls-connect._tcp"), "R5CT30ABC");
        assert_eq!(phone_of(&[], "adb-R5CT30ABC-vWgJpq (2)._adb-tls-connect._tcp"), "R5CT30ABC");
        assert_eq!(phone_of(&[], "10.0.0.7:41233"), "10.0.0.7:41233");
    }

    #[test]
    fn the_cable_is_taken_once_it_has_settled() {
        let both = [
            device("192.168.1.20:5555", "device", "R5CT30ABC"),
            device("R5CT30ABC", "device", "R5CT30ABC"),
            // Another phone, on the cable: not this one's way.
            device("ZY22OTHER", "device", "ZY22OTHER"),
        ];
        assert_eq!(best_serial_by(&both, "R5CT30ABC", |_| true).as_deref(), Some("R5CT30ABC"));
        // Just plugged in: Wi-Fi until the cable has stayed in.
        assert_eq!(best_serial_by(&both, "R5CT30ABC", |_| false).as_deref(), Some("192.168.1.20:5555"));
        // A cable that has not settled is still better than nothing.
        let cable = [device("R5CT30ABC", "device", "R5CT30ABC")];
        assert_eq!(best_serial_by(&cable, "R5CT30ABC", |_| false).as_deref(), Some("R5CT30ABC"));
        // Not ready (unauthorized, offline), or not there: no way.
        let asking = [device("R5CT30ABC", "unauthorized", "R5CT30ABC")];
        assert_eq!(best_serial_by(&asking, "R5CT30ABC", |_| true), None);
        assert_eq!(best_serial_by(&both, "NOTHERE", |_| true), None);
    }

    #[test]
    fn wifi_beside_the_cable_is_tried_again_as_its_last_try_says() {
        use crate::wireless::WifiReady;
        // Made, and gone since: made again soon.
        assert_eq!(wifi_again_in(&WifiReady::Yes("192.168.2.10:42761".into()), false), Some(WIFI_GONE_AGAIN));
        // While its windows ask the phone's owner, the phone is looked at for their answer…
        assert_eq!(wifi_again_in(&WifiReady::Asking, true), Some(ASKED_EVERY));
        assert_eq!(wifi_again_in(&WifiReady::Off, true), Some(ASKED_EVERY));
        assert_eq!(wifi_again_in(&WifiReady::Refused, true), Some(ASKED_EVERY));
        // …and after, seldom: they may still allow it or switch it on, or the phone join the Wi-Fi.
        assert_eq!(wifi_again_in(&WifiReady::Off, false), Some(WIFI_RETRY));
        assert_eq!(wifi_again_in(&WifiReady::Refused, false), Some(WIFI_RETRY));
        assert_eq!(wifi_again_in(&WifiReady::No("the phone is not on Wi-Fi".into()), false), Some(WIFI_RETRY));
        // Android 10 and older have no Wireless debugging.
        assert_eq!(wifi_again_in(&WifiReady::Never, false), None);
    }

    #[test]
    fn the_title_bar_says_how() {
        assert_eq!(via("R5CT30ABC"), "USB");
        assert_eq!(via("emulator-5554"), "USB");
        assert_eq!(via("192.168.1.20:5555"), "Wi\u{2011}Fi");
        assert_eq!(via("adb-R5CT30ABC-vWgJpq._adb-tls-connect._tcp"), "Wi\u{2011}Fi");
        assert_eq!(now_over("R5CT30ABC"), "Now connected by cable");
        assert_eq!(now_over("192.168.1.20:5555"), "Now connected over Wi\u{2011}Fi");
    }
}
