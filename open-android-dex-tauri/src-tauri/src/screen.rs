//! A phone's own screen in a window, without the app (src/apps/screen,
//! doc/phone-screen.md). The icon by the clock starts it (openandroiddex-tray).

// No console window beside the phone's, as the app has none (main.rs).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    open_android_dex_tauri_lib::screen()
}
