//! The registry, as far as this program uses it: a few texts under this
//! user's own key (HKEY_CURRENT_USER), and reading what Explorer wrote.
//!
//! Started from a package, as in the Store's edition, a program reads this
//! user's keys as they are, but what it writes there only its package sees, and
//! what it deletes is gone for nobody else. So what Explorer has to see is
//! written by a program that is no part of the package: `reg.exe`.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use super::{text_in, wide};

/// `value` under `key` of this user's ("" is the key's own value). `until_logoff`
/// makes a key that Windows forgets by itself when the person signs out.
pub fn set(key: &str, name: &str, value: &str, until_logoff: bool) -> Result<(), u32> {
    let v = wide(value);
    let how = if until_logoff { REG_OPTION_VOLATILE } else { REG_OPTION_NON_VOLATILE };
    set_raw(HKEY_CURRENT_USER, key, name, &v, how)
}

/// The same under this computer's keys: allowed only where Windows gave this
/// user the key, as it does for a folder registered with Explorer.
pub fn set_machine(key: &str, name: &str, value: &str) -> Result<(), u32> {
    set_raw(HKEY_LOCAL_MACHINE, key, name, &wide(value), REG_OPTION_NON_VOLATILE)
}

fn set_raw(root: HKEY, key: &str, name: &str, v: &[u16], how: REG_OPEN_CREATE_OPTIONS) -> Result<(), u32> {
    // SAFETY: every text ends with a 0, and the key is closed.
    unsafe {
        let mut h: HKEY = null_mut();
        let e = if root == HKEY_LOCAL_MACHINE {
            RegOpenKeyExW(root, wide(key).as_ptr(), 0, KEY_SET_VALUE, &mut h)
        } else {
            RegCreateKeyExW(root, wide(key).as_ptr(), 0, null(), how, KEY_SET_VALUE, null(), &mut h, null_mut())
        };
        if e != 0 {
            return Err(e);
        }
        let e = RegSetValueExW(h, wide(name).as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        RegCloseKey(h);
        if e == 0 { Ok(()) } else { Err(e) }
    }
}

pub fn get(key: &str, name: &str) -> Option<String> {
    get_from(HKEY_CURRENT_USER, key, name)
}

pub fn get_machine(key: &str, name: &str) -> Option<String> {
    get_from(HKEY_LOCAL_MACHINE, key, name)
}

fn get_from(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut b = vec![0u16; 2048];
    let mut n = (b.len() * 2) as u32;
    // SAFETY: the buffer's size is passed with it.
    let e = unsafe {
        RegGetValueW(root, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr() as *mut _, &mut n)
    };
    (e == 0).then(|| text_in(&b))
}

/// A number of this user's.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    // SAFETY: the size is passed with the number.
    let e = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut n)
    };
    (e == 0).then_some(v)
}

/// Whether this program runs from a package.
fn in_a_package() -> bool {
    let mut n = 0;
    // SAFETY: only asked how long the package's name is.
    unsafe { GetCurrentPackageFullName(&mut n, null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
}

/// Windows' own program for the registry, which writes for every program to see.
fn reg_exe(args: &[&str]) -> bool {
    let mut b = [0u16; 260];
    // SAFETY: the buffer's size is passed with it.
    unsafe { GetSystemDirectoryW(b.as_mut_ptr(), b.len() as u32) };
    Command::new(format!(r"{}\reg.exe", text_in(&b)))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .is_ok_and(|s| s.success())
}

/// Writes a number of this user's into a key that is there already, for Explorer to read.
pub fn set_number(key: &str, name: &str, value: u32) -> bool {
    if in_a_package() {
        return reg_exe(&["add", &format!(r"HKCU\{key}"), "/v", name, "/t", "REG_DWORD", "/d", &value.to_string(), "/f"]);
    }
    // SAFETY: the texts end with a 0, and the size is the number's.
    unsafe {
        let mut h: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, KEY_SET_VALUE, &mut h) != 0 {
            return false;
        }
        let e = RegSetValueExW(h, wide(name).as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4);
        RegCloseKey(h);
        e == 0
    }
}

/// Plain bytes of this user's.
pub fn bytes(key: &str, name: &str) -> Option<Vec<u8>> {
    let mut b = vec![0u8; 256];
    let mut n = b.len() as u32;
    // SAFETY: as above.
    let e = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_BINARY, null_mut(), b.as_mut_ptr() as *mut _, &mut n)
    };
    b.truncate(n as usize);
    (e == 0).then_some(b)
}

/// The names of the keys in one of this user's keys, or this computer's.
pub fn keys(machine: bool, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: as above.
    unsafe {
        let mut h: HKEY = null_mut();
        let root = if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        if RegOpenKeyExW(root, wide(key).as_ptr(), 0, KEY_ENUMERATE_SUB_KEYS, &mut h) != 0 {
            return out;
        }
        let mut b = [0u16; 256];
        loop {
            let mut n = b.len() as u32;
            if RegEnumKeyExW(h, out.len() as u32, b.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        RegCloseKey(h);
    }
    out
}

/// One of this user's keys, and everything in it.
pub fn remove(key: &str) {
    // SAFETY: the text ends with a 0.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
}

/// The same with a key that Windows wrote, so that it is gone for Explorer too.
pub fn remove_for_all(key: &str) {
    if in_a_package() {
        reg_exe(&["delete", &format!(r"HKCU\{key}"), "/f"]);
    } else {
        remove(key);
    }
}

/// And with one of this computer's: allowed only where Windows gave this user the key.
pub fn remove_machine(key: &str) -> bool {
    // SAFETY: the text ends with a 0.
    unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(key).as_ptr()) == 0 }
}
