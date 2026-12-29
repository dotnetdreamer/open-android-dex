//! What stays when the window is closed: a small program of its own beside adb
//! (openandroiddex-tray), with an icon by the clock and each phone's files in
//! Explorer. This app is a browser engine and some 200 MB; that one is 3. So
//! closing the window starts that one and ends this one, and its "Open the
//! app" starts this one again (doc/tray-and-files.md).
//!
//! It stays, and says so itself each time, until the person says otherwise in
//! its menu or in this window's. Both programs keep that answer in one file.
//! Only the Mac App Store edition asks first, when the window is closed for the
//! first time ([`unsaid`], ClosePrompt.tsx).
//!
//! On a Mac it is an app of its own inside this one, with its icon in the menu
//! bar and the files in Finder (openandroiddex-tray/mac).
//!
//! That program also shows a phone's own screen in a window (doc/phone-screen.md):
//! asked for here, by the icon or on the phone's desktop, it is one window.
//!
//! A build without the program — Linux, or one that was not staged — closes
//! as it always did, and offers no Files button. The phone's screen it shows itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Manager};

#[cfg(windows)]
pub const PROGRAM: &str = "openandroiddex-tray.exe";
#[cfg(target_os = "macos")]
pub const PROGRAM: &str = "OpenAndroidDeXBar.app/Contents/MacOS/OpenAndroidDeXBar";
#[cfg(not(any(windows, target_os = "macos")))]
pub const PROGRAM: &str = "openandroiddex-tray";

/// What closing the window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnClose {
    /// The person is asked which of the two it is ([`unsaid`]).
    Ask,
    /// The icon stays.
    Tray,
    /// Everything ends.
    Quit,
}

/// Where this build has it: beside adb.
#[cfg(not(target_os = "macos"))]
fn folder(app: &AppHandle) -> Option<PathBuf> {
    crate::adb::bin_dir(app).ok()
}

/// Where this build has it: an app inside an app lies in its Contents/Helpers.
/// Before macOS 13 Finder could not be told to keep its own files (.DS_Store)
/// to itself, and would leave them all over the phone.
#[cfg(target_os = "macos")]
fn folder(_app: &AppHandle) -> Option<PathBuf> {
    if !objc2::available!(macos = 13.0) {
        return None;
    }
    // Open Android DeX.app/Contents/MacOS/<this program>
    Some(std::env::current_exe().ok()?.parent()?.parent()?.join("Helpers"))
}

/// The program, when this build has it.
fn program(app: &AppHandle) -> Option<PathBuf> {
    folder(app).map(|d| d.join(PROGRAM)).filter(|p| p.is_file())
}

pub fn here(app: &AppHandle) -> bool {
    program(app).is_some()
}

/// The file both programs keep the answer in; the tray writes it too (tray.rs there).
fn file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("tray.json"))
}

/// What the person has said, if anything.
fn read(file: &Path) -> Option<OnClose> {
    let said: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    match said["onClose"].as_str()? {
        "tray" => Some(OnClose::Tray),
        "quit" => Some(OnClose::Quit),
        _ => None,
    }
}

/// What closing does as long as nobody has said anything: the icon stays. From
/// the App Store nothing may go on running after an app has quit without the
/// person's consent (App Review guideline 2.4.5), so there they are asked.
fn unsaid() -> OnClose {
    if crate::store::sandboxed() {
        OnClose::Ask
    } else {
        OnClose::Tray
    }
}

fn write(file: &Path, how: OnClose) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, serde_json::to_vec_pretty(&serde_json::json!({ "onClose": how }))?)
}

pub fn on_close(app: &AppHandle) -> OnClose {
    if !here(app) {
        return OnClose::Quit;
    }
    file(app).and_then(|f| read(&f)).unwrap_or_else(unsaid)
}

pub fn set_on_close(app: &AppHandle, how: OnClose) {
    let r = file(app).ok_or_else(|| "no settings folder".to_string()).and_then(|f| write(&f, how).map_err(|e| e.to_string()));
    if let Err(e) = r {
        log::warn!("tray: the answer could not be kept: {e}");
    }
}

/// Runs the program with `args`. With one running already that one is told
/// instead, and with another version's, that one makes room.
fn run(app: &AppHandle, args: &[&str]) -> Result<(), String> {
    let program = program(app).ok_or("This build is missing the part of the app that stays by the clock (openandroiddex-tray).")?;
    let mut cmd = Command::new(&program);
    // Where "Open the app" finds this one: a portable copy may be anywhere.
    if let Ok(exe) = std::env::current_exe() {
        cmd.arg("--app").arg(exe);
    }
    // Not the folder this app was started in: Windows deletes none that a program sits in.
    if let Some(dir) = program.parent() {
        cmd.current_dir(dir);
    }
    // In a group of its own: when an app has ended, macOS ends what is left of its group.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut child = cmd.args(args).spawn().map_err(|e| format!("It could not be started: {e}"))?;
    log::info!("tray: started ({}) as {}", args.join(" "), child.id());
    // It opens Explorer's window for a click in this one: Windows lets it to the front for that.
    #[cfg(windows)]
    // SAFETY: a number.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    // One that only handed over what it was told ends at once, and stays in the
    // system's list for as long as nobody asks how it ended.
    #[cfg(unix)]
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The icon by the clock, there from now on. The window has just gone for it, so
/// it tells the person where everything is now.
pub fn stay(app: &AppHandle) -> Result<(), String> {
    run(app, &["--stay"])
}

/// This app has started. An icon that still runs out of another copy of it (the
/// portable version before this one, an earlier build) makes room for this one's:
/// until the window is closed here for the first time it would go on opening that
/// copy's programs. With none running nothing starts. Beside the start, which
/// waits for nothing here. On a Mac the first one stays, whichever copy it is of.
#[cfg(windows)]
pub fn renew(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if here(&app) {
            if let Err(e) = run(&app, &["--renew"]) {
                log::warn!("tray: {e}");
            }
        }
    });
}

/// Ends it, if one is running.
pub fn leave(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    if !running(app) {
        return;
    }
    if here(app) {
        if let Err(e) = run(app, &["--quit"]) {
            log::warn!("tray: {e}");
        }
    }
}

/// Whether the icon is in the menu bar. Where it never was, a quit starts
/// nothing only to have it end again.
#[cfg(target_os = "macos")]
fn running(app: &AppHandle) -> bool {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    let id = NSString::from_str(&format!("{}.bar", app.config().identifier));
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).is_empty()
}

/// "Quit" in the icon's menu is for this app too. On Windows the icon starts
/// this app once more, with `--quit` (lib.rs); a Mac app is not started twice,
/// so there it says so with a notification of the system's own, which carries
/// nothing but its name and is heard inside the App Store's sandbox as well.
#[cfg(target_os = "macos")]
pub fn hear_quit(app: &AppHandle) {
    use std::ffi::{c_char, c_int, CString};
    use std::io::Read;
    use std::os::fd::FromRawFd;
    extern "C" {
        /// <notify.h>, in the library every program has: `fd` gives four bytes each time `name` is posted.
        fn notify_register_file_descriptor(name: *const c_char, fd: *mut c_int, flags: c_int, token: *mut c_int) -> u32;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(name) = CString::new(format!("{}.quit", app.config().identifier)) else { return };
        let (mut fd, mut token) = (-1, 0);
        // SAFETY: the name outlives the call, and the two numbers are this thread's.
        let failed = unsafe { notify_register_file_descriptor(name.as_ptr(), &mut fd, 0, &mut token) };
        if failed != 0 || fd < 0 {
            return log::warn!("tray: Quit in the menu bar will not reach this app ({failed})");
        }
        // SAFETY: the system made it for this call, and nobody else has it.
        let mut said = unsafe { std::fs::File::from_raw_fd(fd) };
        while said.read_exact(&mut [0u8; 4]).is_ok() {
            crate::quit::asked_by_the_tray(&app);
        }
    });
}

/// What the window needs to know: whether there is such a program, and what closing does.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrayState {
    here: bool,
    on_close: OnClose,
}

#[tauri::command]
pub fn tray_state(app: AppHandle) -> TrayState {
    TrayState { here: here(&app), on_close: on_close(&app) }
}

#[tauri::command]
pub fn tray_stays(app: AppHandle, stays: bool) {
    set_on_close(&app, if stays { OnClose::Tray } else { OnClose::Quit });
}

/// The phone's files, as a folder in Explorer or Finder.
#[tauri::command]
pub async fn tray_files(app: AppHandle, serial: String) -> Result<(), String> {
    run(&app, &["--files", &serial])
}

/// The phone's own screen in a window, beside the desktop when that is open. The
/// icon's program has the window, so asked for a second time, here or there, the
/// one that is open comes to the front.
pub fn show_screen(app: &AppHandle, serial: &str) -> Result<(), String> {
    if here(app) {
        run(app, &["--screen", serial])
    } else {
        crate::scrcpy::show_phone_screen(app, serial)
    }
}

/// The phones whose own screen was told to do without the sound, until it hears
/// that it is free again: what was never taken need not be given back.
static HUSHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The desktop's sound, or that of the phone's apps in their windows, is about
/// to come to this computer: an open window of the phone's own screen gives its
/// sound up for that, or everything would be heard twice.
pub fn hush_screen(app: &AppHandle, serial: &str) {
    let mut hushed = HUSHED.lock().unwrap_or_else(PoisonError::into_inner);
    if !hushed.iter().any(|s| s == serial) {
        hushed.push(serial.to_string());
    }
    drop(hushed);
    tell_the_window(app, "--hush", serial);
}

/// Nothing of the phone's is shown by this app any more, so that window may have
/// the sound again.
pub fn unhush_screen(app: &AppHandle, serial: &str) {
    let mut hushed = HUSHED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(i) = hushed.iter().position(|s| s == serial) else { return };
    hushed.swap_remove(i);
    drop(hushed);
    tell_the_window(app, "--unhush", serial);
}

/// The same for all of them, as this app ends.
pub fn unhush_screens(app: &AppHandle) {
    let all = HUSHED.lock().unwrap_or_else(PoisonError::into_inner).clone();
    all.iter().for_each(|serial| unhush_screen(app, serial));
}

/// A word for the window of a phone's own screen, which the icon passes on.
/// Without an icon there is none, and none is started for this.
fn tell_the_window(app: &AppHandle, word: &str, serial: &str) {
    #[cfg(target_os = "macos")]
    if !running(app) {
        return;
    }
    if here(app) {
        if let Err(e) = run(app, &[word, serial]) {
            log::warn!("tray: {e}");
        }
    }
}

#[tauri::command]
pub async fn phone_screen(app: AppHandle, serial: String) -> Result<(), String> {
    show_screen(&app, &serial)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_kept_as_the_tray_reads_it() {
        let dir = std::env::temp_dir().join(format!("oadx-tray-{}", std::process::id()));
        let f = dir.join("tray.json");
        assert_eq!(read(&f), None);
        for how in [OnClose::Tray, OnClose::Quit] {
            write(&f, how).unwrap();
            assert_eq!(read(&f), Some(how));
        }
        // The tray's own way to write it, and something nobody wrote.
        std::fs::write(&f, "{\n  \"onClose\": \"tray\"\n}").unwrap();
        assert_eq!(read(&f), Some(OnClose::Tray));
        for nothing in ["{ not json", "{}", "{ \"onClose\": 1 }"] {
            std::fs::write(&f, nothing).unwrap();
            assert_eq!(read(&f), None, "{nothing}");
        }
        std::fs::remove_dir_all(dir).unwrap();
        // Then the icon stays. (No test runs in the App Store's sandbox, where they are asked.)
        assert_eq!(unsaid(), OnClose::Tray);
    }
}
