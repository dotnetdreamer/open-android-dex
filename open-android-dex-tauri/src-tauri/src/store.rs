//! The Mac App Store edition: this app inside Apple's App Sandbox.
//!
//! No build flag makes the store edition. macOS sets `APP_SANDBOX_CONTAINER_ID`
//! in every sandboxed process, so the few features the sandbox cannot carry
//! ask `sandboxed()` and stand down:
//!
//! * Keep in Dock (apps/pin.rs) writes the Dock's own settings and restarts
//!   the Dock, which no sandboxed app may do.
//! * Terminal and VS Code for a paired phone (remote.rs) rest on the `Host`
//!   block pairing writes to `~/.ssh/config`. Inside the sandbox `~` is the
//!   app's container, so no terminal and no VS Code ever reads that block.
//! * Change… under Keep a copy (send/keep.rs): a folder chosen in the dialog is
//!   the app's to open only until it quits, so the photos stay in Pictures.
//! * The phone's File transfer window (files.rs) opens only the folders the
//!   entitlements name: Downloads, Pictures and Movies.
//! * scrcpy runs straight from the app (scrcpy.rs), never from a copy outside it.
//!
//! The store also says what may keep running once the app has quit: nothing
//! (App Review guideline 2.4.5). adb's server is a daemon that outlives whoever
//! started it, so in this edition every adb watches the app and ends with it
//! (`tie_adb_to_this_app`, appstore/adb-unwind/adbunwind.c). A server that another
//! app started stays. One that this app started and another app uses ends too,
//! with that app's command: its next one starts a server again.
//!
//! Everywhere else, and in every other build, `sandboxed()` is false.

use std::sync::OnceLock;

/// True in the Mac App Store edition, false everywhere else.
pub fn sandboxed() -> bool {
    static SANDBOXED: OnceLock<bool> = OnceLock::new();
    *SANDBOXED.get_or_init(|| {
        cfg!(target_os = "macos") && std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some()
    })
}

/// Tells every window, before its first script runs, whether this is the store
/// edition (`SANDBOXED` in src/lib/host.ts). Before, not by `invoke`, so a
/// button this edition leaves out is never drawn and then taken away.
pub fn plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("oadx-store")
        .js_init_script(format!("window.__OADX_SANDBOXED__ = {};", sandboxed()))
        .build()
}

/// Every adb this app starts ends with it, however the app ends. Called first,
/// while there is one thread: the environment is read by all of them.
pub fn tie_adb_to_this_app() {
    if sandboxed() {
        std::env::set_var("OADX_ENDS_WITH", std::process::id().to_string());
    }
}
