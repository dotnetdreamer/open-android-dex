//! Windows: the icon by the clock, and a phone as a folder in Explorer.

mod ahead;
mod bin;
mod cancelled;
mod canvas;
mod child;
mod clip;
mod cloud;
mod disk;
mod explorer;
mod files;
mod folders;
mod icon;
mod journal;
mod look;
mod menu;
mod names;
mod panel;
mod reg;
mod register;
mod sheet;
mod shell;
mod stream;
mod thumbs;
mod tray;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS};

/// The app's identifier, as in its tauri.conf.json: its folders go by it, and
/// the window it finds itself by. A build for a test beside somebody's own app
/// has another one, and so has the app it is tested with.
const APP_ID: &str = match option_env!("OADX_APP_ID") {
    Some(id) => id,
    None => "com.ccrstech.openandroiddex",
};

/// The app's folder for what is only of use on this computer: its logs, and this program's.
fn local() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(APP_ID)
}

pub fn main(args: &[String]) -> i32 {
    crate::log::to(local().join("logs").join("tray.log"));
    match short(args) {
        Some(Ok(())) => 0,
        Some(Err(e)) => {
            // Read by the one that started this run (shell.rs, `ourselves`).
            eprintln!("{e}");
            1
        }
        None => {
            // Its part of a copy is a few milliseconds for every megabyte, and an
            // Explorer waits for each of them: on a busy computer they come first.
            // SAFETY: this process, which may.
            unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) };
            tray::run(args)
        }
    }
}

/// The short runs, each for one thing that would leave much behind in memory.
/// `None`: this is none of them.
fn short(args: &[String]) -> Option<Result<(), String>> {
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    Some(match arg(0) {
        "--thumbs" => thumbs::serve().map_err(|e| e.to_string()),
        "--register" => register::add(arg(1), arg(2), arg(3), arg(4)).map_err(|e| e.to_string()),
        "--unregister" => register::remove(arg(1)).map_err(|e| e.to_string()),
        "--bin" => bin::run(),
        "--open" => explorer::show(arg(1), arg(2)).map_err(|e| e.to_string()),
        "--leave" => explorer::leave(arg(1)).map_err(|e| e.to_string()),
        _ => return None,
    })
}

/// Text as Windows takes it: UTF-16 with a 0 at the end.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// A path as Windows takes it, past its old limit of 260 characters where
/// that is needed. Not always: some calls (the Cloud Files ones for a folder)
/// want the ordinary form, which a short path keeps.
pub fn wide_path(p: &Path) -> Vec<u16> {
    let w = wide(p);
    if w.len() < 248 || w.starts_with(&[b'\\' as u16, b'\\' as u16]) {
        return w;
    }
    let mut long: Vec<u16> = OsStr::new(r"\\?\").encode_wide().collect();
    long.extend(w);
    long
}

/// Text out of Windows, up to its 0. `null` is "".
///
/// # Safety
/// `p` is null or points at text that ends with a 0.
pub unsafe fn text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

/// Text in a fixed array, up to its 0.
pub fn text_in(b: &[u16]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

/// Whether this Windows is that build of it or a later one: 19041 is
/// Windows 10 of May 2020, 22000 the first Windows 11.
pub fn windows_is_at_least(build: u32) -> bool {
    use windows_sys::Win32::System::SystemInformation::*;
    // SAFETY: the structure says its size. (`GetVersion` would answer with an older Windows.)
    unsafe {
        let mut v: OSVERSIONINFOEXW = std::mem::zeroed();
        v.dwOSVersionInfoSize = size_of::<OSVERSIONINFOEXW>() as u32;
        (v.dwMajorVersion, v.dwBuildNumber) = (10, build);
        const AT_LEAST: u8 = 3; // VER_GREATER_EQUAL
        let mask = VerSetConditionMask(0, VER_MAJORVERSION, AT_LEAST);
        let mask = VerSetConditionMask(mask, VER_BUILDNUMBER, AT_LEAST);
        VerifyVersionInfoW(&mut v, VER_MAJORVERSION | VER_BUILDNUMBER, mask) != 0
    }
}

/// What Windows says went wrong last, as a number: `ERROR_*`.
pub fn last_error() -> u32 {
    // SAFETY: no arguments, no conditions.
    unsafe { GetLastError() }
}

/// A handle that closes itself.
pub struct Handle(pub HANDLE);

impl Handle {
    /// `None` for either way Windows has of saying there is none.
    pub fn new(h: HANDLE) -> Option<Handle> {
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(Handle(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

// A handle is a number the whole process shares.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
