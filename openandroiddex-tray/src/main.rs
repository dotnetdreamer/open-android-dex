//! Open Android DeX by the clock (doc/tray-and-files.md).
//!
//! The app is a webview and takes some 150 MB while it is open. This is what
//! stays when it is closed: an icon, a small panel with the phones, a phone's
//! files as a folder in Explorer or Finder, and its screen in a window of its
//! own (doc/phone-screen.md). Everything in it that needs much (WinRT, COM, a
//! copy window) runs in a short second process of this same program, so the
//! one that stays keeps to about 2 MB.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod adb;
mod json;
mod log;
mod phone;
mod phones;
// The app's own file, for its window and for this program's: they stand in the same place.
#[path = "../../open-android-dex-tauri/src-tauri/src/apps/place.rs"]
mod place;
mod screen;
#[cfg(windows)]
mod win;

fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    #[cfg(windows)]
    std::process::exit(win::main(&args));
    #[cfg(not(windows))]
    {
        let _ = args;
    }
}
