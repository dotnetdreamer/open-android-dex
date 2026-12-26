//! The Mac's half of this: the parts that speak to a phone, as a library for
//! the Swift programs in mac/ (mac.rs). Windows' program is main.rs, and for
//! any other system this is empty.
#![cfg(target_os = "macos")]
// What only Windows' program uses of the shared parts.
#![allow(dead_code)]

mod adb;
mod hear;
mod json;
mod log;
mod mac;
mod phone;
mod phones;
// The app's own file, for its window and for this program's: they stand in the same place.
#[path = "../../open-android-dex-tauri/src-tauri/src/apps/place.rs"]
mod place;
mod screen;
