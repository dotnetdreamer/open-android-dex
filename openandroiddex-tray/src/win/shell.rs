//! What Explorer knows of a phone: its folder, its name and its picture in
//! the list at the left, and who draws the thumbnails.
//!
//! Telling it takes Windows' newer interfaces (WinRT), which would stay in
//! memory for good once this program had touched them. So this program starts
//! itself once more for that, for the half second it takes.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use super::{reg, text, wide_path, Handle};
use crate::log;

/// Whose folders these are, for Windows: a name it uses itself, as it does
/// "computer". With any other one Explorer first fetches all that is to be
/// copied onto this disk, one file after the other, and only then copies it
/// from there. (Seen in Windows 11 26200: windows.storage.dll,
/// IsBuiltInStorageProvider. A folder of 1.6 GB took 84 s that way.)
const PROVIDER: &str = "network";
/// And this is what ours are told by.
const OURS: &str = "OpenAndroidDeX-";
/// The thumbnail program's name for itself, in Windows' own form (thumbs.rs has it as a number).
pub const THUMBS: &str = "{6F4D2F0A-9B1C-4C52-8A57-0D1C5F0E7A11}";
/// Where Windows keeps the folders registered with it.
const ROOTS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager";
/// Where the thumbnail program finds the phones: this user's, until they sign out.
pub const PHONES: &str = r"Software\Open Android DeX\Files";
const OF_THE_APP: &str = r"Software\Open Android DeX";
const NO_WINDOW: u32 = 0x0800_0000;
/// Where Windows keeps how a folder looks.
pub const DRESS: &str = "desktop.ini";

/// This user, as Windows writes a user: "S-1-5-21-…".
fn user() -> String {
    // SAFETY: sizes are passed with their buffers, and what Windows allocates is freed.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return String::new();
        }
        let token = Handle(token);
        // Numbers of 8 bytes: the structure holds a pointer.
        let mut b = [0u64; 32];
        let mut n = 0;
        if GetTokenInformation(token.0, TokenUser, b.as_mut_ptr() as *mut _, size_of_val(&b) as u32, &mut n) == 0 {
            return String::new();
        }
        let mut s = null_mut();
        if ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s) == 0 {
            return String::new();
        }
        let t = text(s);
        LocalFree(s as _);
        t
    }
}

/// The folder's name for Windows: whose it is, for which user, which phone.
/// Windows wants the three parts, with a "!" between them and nowhere else.
pub fn root_id(phone: &str) -> String {
    let phone: String = phone.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    format!("{PROVIDER}!{}!{OURS}{phone}", user())
}

/// This program again, for one thing, with `input` to read.
fn ourselves(args: &[&std::ffi::OsStr], input: &[u8]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let run = Command::new(exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW)
        .spawn();
    let mut run = match run {
        Ok(run) => run,
        Err(e) => return parting(args).unwrap_or_else(|| Err(e.to_string())),
    };
    // Dropped at once: its end is what tells the other side that this is all.
    run.stdin.take().map(|mut s| s.write_all(input));
    let out = run.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// What there is to do when a phone's folder goes, in this process. Once the
/// Store's edition is being uninstalled, Windows starts nothing of it any more
/// ("currently updating"), and gives this program a moment to end. What the
/// calls leave in memory goes with it; the folder's entry in Explorer would
/// stay, for a phone that no program knows any longer.
fn parting(args: &[&std::ffi::OsStr]) -> Option<Result<(), String>> {
    let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if !matches!(args[0].as_str(), "--leave" | "--unregister") {
        return None;
    }
    // On a thread of its own: each sets Windows' COM up in another way.
    std::thread::spawn(move || super::short(&args)).join().ok().flatten()
}

/// Moves files into this computer's Recycle Bin.
pub fn to_bin(files: &[PathBuf]) -> Result<(), String> {
    let names: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
    ourselves(&["--bin".as_ref()], names.join("\0").as_bytes())
}

/// One folder at a time: two that are made known in the same moment get in
/// each other's way inside Windows ("Element not found").
static IN_TURN: Mutex<()> = Mutex::new(());

/// Makes `root` a folder of the phone's in Explorer, called `name`.
pub fn register(id: &str, root: &Path, name: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Its picture at the left: this program's second icon, a phone.
    let icon = format!("{},-2", exe.display());
    let _turn = IN_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let args: [&std::ffi::OsStr; 5] = ["--register".as_ref(), id.as_ref(), root.as_ref(), name.as_ref(), icon.as_ref()];
    if let Err(e) = ourselves(&args, &[]) {
        // OneDrive and others do the same whenever they like.
        log!("files: once more, Windows said: {e}");
        let _ = take_away(id);
        std::thread::sleep(Duration::from_millis(400));
        ourselves(&args, &[]).inspect_err(|_| drop(take_away(id)))?;
    }
    // Who draws the thumbnails: this program, started by Windows when Explorer wants one.
    let class = format!(r"Software\Classes\CLSID\{THUMBS}");
    let r = reg::set(&class, "", "Open Android DeX thumbnails", false)
        .and_then(|()| reg::set(&format!(r"{class}\LocalServer32"), "", &format!("\"{}\" --thumbs", exe.display()), false))
        .and_then(|()| reg::set_machine(&format!(r"{ROOTS}\{id}"), "ThumbnailProvider", THUMBS));
    if let Err(e) = r {
        // Pictures then show their kind and not themselves; everything else is as good.
        log!("files: no thumbnails in Explorer (registry error {e})");
    }
    Ok(())
}

pub fn unregister(id: &str) {
    let _turn = IN_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Err(e) = take_away(id) {
        log!("files: Explorer still lists a phone that is gone: {e}");
    }
    if ours().is_empty() {
        reg::remove(&format!(r"Software\Classes\CLSID\{THUMBS}"));
    }
}

/// All that Windows has of this folder, registered or only half: what it did
/// not finish it does not take away either ("Element not found"), and it would
/// stay for good. The turn is the caller's.
fn take_away(id: &str) -> Result<(), String> {
    let key = format!(r"{ROOTS}\{id}");
    // Asked before, for it is gone with the rest.
    let class = reg::get_machine(&key, "NamespaceCLSID").unwrap_or_default();
    let r = ourselves(&["--unregister".as_ref(), id.as_ref()], &[]);
    // Everything below the key goes, so it has to be one of ours.
    let gone = r.is_ok() || (id.contains(OURS) && reg::remove_machine(&key));
    if gone {
        forget_second(&class);
        return Ok(());
    }
    r
}

/// Windows writes the entry of such a folder twice, for programs of 64 bits and
/// for those of 32, and takes only the first away again. Without this one more
/// would be left in the registry each time a phone's folder goes.
fn forget_second(class: &str) {
    let key = format!(r"Software\Classes\WOW6432Node\CLSID\{class}");
    // Everything below the key goes, so it has to be one single entry, and with our icon.
    if is_class(class) && reg::get(&format!(r"{key}\DefaultIcon"), "").is_some_and(|i| i.contains("openandroiddex-tray")) {
        reg::remove_for_all(&key);
    }
}

/// Whether this is the name of one class, as Windows writes it: {6F4D2F0A-9B1C-4C52-8A57-0D1C5F0E7A11}.
fn is_class(s: &str) -> bool {
    s.len() == 38
        && s.char_indices().all(|(i, c)| match i {
            0 => c == '{',
            37 => c == '}',
            9 | 14 | 19 | 24 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// The folders of ours that Windows has registered, for this user, by their ids and where they are.
pub fn ours() -> Vec<(String, String)> {
    let mine = format!("{PROVIDER}!{}!{OURS}", user());
    reg::keys(true, ROOTS)
        .into_iter()
        .filter(|k| k.starts_with(&mine))
        .map(|k| {
            let at = reg::get_machine(&format!(r"{ROOTS}\{k}\UserSyncRoots"), &user()).unwrap_or_default();
            (k, at)
        })
        .collect()
}

/// Shows the phone in Explorer, as a click on its name at the left does: in the
/// window it has already, or in a new one (explorer.rs).
pub fn open(id: &str, root: &Path) {
    let target = match reg::get_machine(&format!(r"{ROOTS}\{id}"), "NamespaceCLSID") {
        Some(class) => format!("shell:::{class}").into(),
        None => root.as_os_str().to_os_string(),
    };
    // SAFETY: a number. The window may come to the front, as this click asked for it.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    if let Err(e) = ourselves(&["--open".as_ref(), target.as_ref(), root.as_ref()], &[]) {
        log!("files: no Explorer window: {e}");
    }
}

/// Takes the phone out of every Explorer window that shows it.
pub fn leave(root: &Path) {
    if let Err(e) = ourselves(&["--leave".as_ref(), root.as_ref()], &[]) {
        log!("files: a window may still show a phone that is gone: {e}");
    }
}

/// The folder's own picture, wherever it is shown: the same one as at the
/// left. Windows keeps that in a file in it, which never goes to the phone.
pub fn dress(root: &Path) {
    let Ok(exe) = std::env::current_exe() else { return };
    // "Generic": or Explorer looks through the pictures to guess what kind of folder it is.
    let text = format!("[.ShellClassInfo]\r\nIconResource={},-2\r\n[ViewState]\r\nFolderType=Generic\r\n", exe.display());
    let bytes: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let file = root.join(DRESS);
    if std::fs::write(&file, bytes).is_ok() {
        // SAFETY: the paths end with a 0. "System" on the folder is what makes Windows look for the file.
        unsafe {
            SetFileAttributesW(wide_path(&file).as_ptr(), FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
            SetFileAttributesW(wide_path(root).as_ptr(), FILE_ATTRIBUTE_SYSTEM);
        }
    }
}

/// One phone's folder opens while another's goes: the keys they share are looked at by one at a time.
static PHONES_KEY: Mutex<()> = Mutex::new(());

/// Where the thumbnail program finds the phone: its folder here, and its file server.
pub fn tell_thumbs(phone: &str, root: &Path, serial: &str, socket: &str) {
    let _alone = PHONES_KEY.lock().unwrap_or_else(PoisonError::into_inner);
    let key = format!(r"{PHONES}\{phone}");
    // The port goes with them: Windows starts --thumbs without this program's environment.
    let port = crate::adb::port().to_string();
    for (name, value) in [("Root", &*root.to_string_lossy()), ("Serial", serial), ("Socket", socket), ("Port", &port)] {
        let _ = reg::set(&key, name, value, true);
    }
}

pub fn forget_thumbs(phone: &str) {
    let _alone = PHONES_KEY.lock().unwrap_or_else(PoisonError::into_inner);
    reg::remove(&format!(r"{PHONES}\{phone}"));
    // With the last phone the two keys above it go: nothing of this stays on the computer.
    for key in [PHONES, OF_THE_APP] {
        if reg::keys(false, key).is_empty() {
            reg::remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Whatever is_class agrees to is deleted, with everything below it.
    #[test]
    fn nothing_but_one_single_entry_is_forgotten() {
        assert!(is_class(THUMBS));
        assert!(is_class("{00a645dd-6ee9-46b5-be69-71989fc84d9f}"));
        for no in [
            "",
            "{",
            "{}",
            "6F4D2F0A-9B1C-4C52-8A57-0D1C5F0E7A11",
            "{6F4D2F0A 9B1C-4C52-8A57-0D1C5F0E7A11}",
            r"{6F4D2F0A-9B1C-4C52-8A57-0D1C5F0E7A11}\x",
            r"{6F4D2F0A-9B1C-4C52-8A57\0D1C5F0E7A11}",
        ] {
            assert!(!is_class(no), "{no}");
        }
    }
}
