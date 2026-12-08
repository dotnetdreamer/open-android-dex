//! The phone's desktop on every monitor of this computer.
//!
//! One more display of the phone per monitor past the one the desktop is on,
//! each in a scrcpy window of its own filling that monitor, with another screen
//! of the launcher's desktop on it (openandroiddex-launcher, ScreenActivity):
//! its own wallpaper, taskbar and Start menu, the same apps, and windows that
//! move from screen to screen (a window's More, Move to screen). The computer's
//! own pointer goes from one window to the next as it goes between its
//! monitors, so nothing has to tell the phone how the monitors sit.
//!
//! Each display is made the way the desktop's is (scrcpy `--new-display`, a
//! trusted display of the shell's), at the desktop's own density, so a window
//! moved between screens keeps its size. Nothing else of the desktop's is
//! started for them: its sound, clipboard, enforcer, game controllers and log
//! stay with the desktop's own window.
//!
//! Opened once the launcher is up on the desktop's display (adb_start_launcher),
//! and again each time it is put back on a new one: these screens never
//! reconnect on their own, the desktop's reconnect brings them back. Closed
//! with the desktop (scrcpy::monitor), and with the app.
//!
//! On unless the stored settings say `screens: one`. No row in Settings for it
//! yet; a computer with one monitor never gets here.
//!
//! `OADX_EXTRA_SCREEN=WxH` (development) adds a monitor that is not there: a
//! window of that size on the desktop's own monitor, to try all of this with
//! one monitor.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::adb;
use crate::display::{self, Screen};
use crate::scrcpy::{self, MirrorOptions};

/// The desktop's options as it was last started, per phone: what its other
/// screens are made like.
fn desktops() -> &'static Mutex<HashMap<String, MirrorOptions>> {
    static DESKTOPS: OnceLock<Mutex<HashMap<String, MirrorOptions>>> = OnceLock::new();
    DESKTOPS.get_or_init(Default::default)
}

/// Called by start_mirror for the desktop itself.
pub fn desktop_started(opts: &MirrorOptions) {
    desktops().lock().unwrap().insert(opts.serial.clone(), opts.clone());
}

/// How long a new screen's display is waited for before its screen of the
/// desktop is given up on.
const DISPLAY_WAIT: Duration = Duration::from_secs(20);

/// The other screens' activity, started on each of their displays.
const SCREEN_COMPONENT: &str = "com.ccrstech.openandroiddex.launcher/.ScreenActivity";

/// Open the desktop's other screens, one per monitor past the desktop's own,
/// and put the launcher's screen back on each that is already open. Off the
/// caller's thread: the launcher's deploy is on the launch's critical path.
pub fn open(app: &AppHandle, serial: &str) {
    let (app, serial) = (app.clone(), serial.to_string());
    thread::spawn(move || open_now(&app, &serial));
}

fn open_now(app: &AppHandle, serial: &str) {
    if scrcpy::config_value(app, "screens").as_deref() == Some("one") {
        log::info!("screens: {serial} keeps its desktop on one screen (setting)");
        return;
    }
    let Some(desktop) = desktops().lock().unwrap().get(serial).cloned() else {
        return;
    };
    let others = other_monitors(app, serial);
    if others.is_empty() {
        log::debug!("screens: no other monitor for {serial}'s desktop");
        return;
    }
    let Some(dpi) = scrcpy::desktop_density(app, serial) else {
        log::warn!("screens: {serial}'s desktop has no density yet — its other screens are left out");
        return;
    };
    let cap = display::video_cap(app, serial, desktop.video_codec.as_deref())
        .unwrap_or(display::MAX_LONG_SIDE)
        .min(display::MAX_LONG_SIDE);
    let open = scrcpy::session_keys(app, serial, "screen");
    for (i, screen) in others.iter().enumerate() {
        // Numbered as the launcher numbers them: the desktop is screen 1.
        let n = i as u32 + 2;
        let key = format!("{serial}|screen{n}");
        if open.contains(&key) {
            // A launcher started again (an update, a force-stop) left this
            // display empty: its screen goes back on. One already there is
            // kept, and the new one goes (ScreenActivity.onCreate).
            if let Some(d) = scrcpy::session_display_id(app, &key).filter(|d| *d > 0) {
                start_screen(app, serial, &key, d);
            }
            continue;
        }
        let Some(options) = options_for(&desktop, screen, n, dpi, cap) else {
            log::warn!("screens: monitor {n} is too small for a screen of the desktop — left out");
            continue;
        };
        match scrcpy::start_mirror(app.clone(), options) {
            Ok(info) => {
                log::info!("screens: screen {n} of {serial}'s desktop started (pid {})", info.pid);
                let (a2, s2) = (app.clone(), serial.to_string());
                thread::spawn(move || {
                    if let Some(d) = wait_for_display(&a2, &key) {
                        start_screen(&a2, &s2, &key, d);
                    }
                });
            }
            Err(e) => log::warn!("screens: screen {n} of {serial}'s desktop could not start: {e}"),
        }
    }
    // A monitor gone since: its screen goes with it.
    for key in open {
        let n: usize = key.rsplit("screen").next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if n < 2 || n - 2 >= others.len() {
            log::info!("screens: [{key}] its monitor is gone — closing it");
            let _ = scrcpy::stop_mirror(app.clone(), key);
        }
    }
}

/// Close every other screen of this phone's desktop, which is ending.
pub fn close_all(app: &AppHandle, serial: &str) {
    for key in scrcpy::session_keys(app, serial, "screen") {
        log::info!("screens: [{key}] closing with the desktop");
        let _ = scrcpy::stop_mirror(app.clone(), key);
    }
}

/// A screen's session, from the desktop's: the same phone, codec, encoder,
/// pointer and keys, its own display and window, and nothing of the desktop's
/// own (see the module's note).
fn options_for(desktop: &MirrorOptions, screen: &Screen, n: u32, dpi: i32, cap: u32) -> Option<MirrorOptions> {
    let g = display::geometry(screen, cap)?;
    // A monitor past the encoder's cap is made smaller and shown larger
    // (display::geometry): the density shrinks with it, so a window keeps its
    // size in dp on every screen.
    let k = f64::from(g.base_dpi) / (160.0 * screen.scale);
    let dpi = ((f64::from(dpi) * k.min(1.0)).round() as i32).clamp(80, 960);
    let mut o = desktop.clone();
    o.screen = n;
    o.new_display = Some(format!("{}x{}/{}", g.width, g.height, dpi));
    o.window = g.window;
    o.base_dpi = Some(dpi);
    o.fitted = true;
    o.flex = None;
    o.max_size = 0;
    o.audio = false;
    o.audio_playback = false;
    o.audio_only = false;
    o.stay_awake = false;
    o.keep_active = false;
    o.turn_screen_off = false;
    o.fullscreen = false;
    o.freeform = false;
    o.gamepad = false;
    o.clipboard_autosync = false;
    o.auto_reconnect = false;
    // The computer's own pointer: it is what goes from one monitor to the next.
    // Android's own (uhid) is held inside one window at a time.
    o.mouse_mode = None;
    o.app_package = None;
    o.app_id = None;
    o.icon_dir = None;
    o.window_title = match desktop.window_title.trim() {
        "" => format!("Open Android DeX ({n})"),
        t => format!("{t} ({n})"),
    };
    Some(o)
}

/// The display a new screen's session made, once it has.
fn wait_for_display(app: &AppHandle, key: &str) -> Option<i32> {
    let until = Instant::now() + DISPLAY_WAIT;
    while Instant::now() < until {
        match scrcpy::session_display_id(app, key) {
            Some(d) if d > 0 => return Some(d),
            _ => {}
        }
        // Gone: it ended before it had a display, which its own log says.
        if !scrcpy::session_keys(app, key.split('|').next().unwrap_or(""), "screen").iter().any(|k| k == key) {
            return None;
        }
        thread::sleep(Duration::from_millis(200));
    }
    log::warn!("screens: [{key}] no display after {}s", DISPLAY_WAIT.as_secs());
    None
}

/// Put the launcher's screen on display `d`: a task of its own (NEW_TASK and
/// MULTIPLE_TASK, or the screen already open on another display would be
/// brought here instead), held full screen as the desktop is.
fn start_screen(app: &AppHandle, serial: &str, key: &str, d: i32) {
    let cmd = format!("am start --display {d} --windowingMode 1 -f 0x18000000 -n {SCREEN_COMPONENT}");
    match adb::run_adb(app, &["-s", serial, "shell", &cmd]) {
        Ok(out) if out.contains("Error") || out.contains("Exception") => {
            log::warn!("screens: [{key}] the launcher's screen did not start on display {d}: {}", out.trim())
        }
        Ok(_) => log::info!("screens: [{key}] the launcher's screen is on display {d}"),
        Err(e) => log::warn!("screens: [{key}] could not start the launcher's screen on display {d}: {e}"),
    }
}

/// The computer's monitors other than the one the desktop's window is on, in
/// a fixed order (left to right, then top to bottom), as screens to fit.
fn other_monitors(app: &AppHandle, serial: &str) -> Vec<Screen> {
    let monitors = app.available_monitors().unwrap_or_default();
    let home = desktop_monitor(app, serial, &monitors);
    let mut others: Vec<&tauri::Monitor> = monitors
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != home)
        .map(|(_, m)| m)
        .collect();
    others.sort_by_key(|m| (m.position().x, m.position().y));
    let mut screens: Vec<Screen> = others.into_iter().map(display::screen_of).collect();
    if let Some(extra) = pretend_monitor(serial, &monitors, home) {
        screens.push(extra);
    }
    screens
}

/// Which of `monitors` the desktop's window is on: the one holding its middle,
/// else the main one.
fn desktop_monitor(app: &AppHandle, serial: &str, monitors: &[tauri::Monitor]) -> Option<usize> {
    let middle = scrcpy::session_pid(app, &format!("{serial}|desktop"))
        .and_then(|pid| crate::embed::window_state(app, pid))
        .map(|w| {
            (
                f64::from(w.x) + f64::from(w.width) / 2.0,
                f64::from(w.y) + f64::from(w.height) / 2.0,
            )
        });
    if let Some((cx, cy)) = middle {
        let found = monitors.iter().position(|m| {
            // Window coordinates are points on macOS, pixels elsewhere (display::Units).
            let s = if cfg!(target_os = "macos") { m.scale_factor() } else { 1.0 };
            let (mx, my) = (f64::from(m.position().x) / s, f64::from(m.position().y) / s);
            let (mw, mh) = (f64::from(m.size().width) / s, f64::from(m.size().height) / s);
            cx >= mx && cx < mx + mw && cy >= my && cy < my + mh
        });
        if found.is_some() {
            return found;
        }
    }
    let primary = app.primary_monitor().ok().flatten()?;
    monitors
        .iter()
        .position(|m| m.position() == primary.position() && m.size() == primary.size())
}

/// `OADX_EXTRA_SCREEN=WxH`: a monitor that is not there, for development on a
/// computer with one. A work area of that size near the top-left of the
/// desktop's own monitor, so its window opens over the desktop's.
fn pretend_monitor(serial: &str, monitors: &[tauri::Monitor], home: Option<usize>) -> Option<Screen> {
    let want = std::env::var("OADX_EXTRA_SCREEN").ok()?;
    let (w, h) = want.trim().split_once('x')?;
    let (w, h): (u32, u32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    let m = home.and_then(|i| monitors.get(i))?;
    let mut s = display::screen_of(m);
    s.work_x += 80;
    s.work_y += 80;
    s.work_w = w.min(s.work_w);
    s.work_h = h.min(s.work_h);
    log::info!("screens: {serial} gets a pretend monitor of {}x{} (OADX_EXTRA_SCREEN)", s.work_w, s.work_h);
    Some(s)
}
