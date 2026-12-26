//! Files on this computer's disk, in the phone's folder and beside it.

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::OVERLAPPED;

use super::names::{join, stays_here, within};
use super::{cloud, last_error, wide_path, Handle};

/// Open to be read whole and then taken over. Refused while anything is still
/// writing to it, which is how a copy that is not finished is told from one that is.
pub fn open_to_copy(path: &Path) -> Result<Handle, u32> {
    let w = wide_path(path);
    // SAFETY: the path ends with a 0.
    unsafe {
        let open = || {
            CreateFileW(
                w.as_ptr(),
                FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES | FILE_WRITE_DATA,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_SEQUENTIAL_SCAN,
                null_mut(),
            )
        };
        let mut h = open();
        if h == INVALID_HANDLE_VALUE && last_error() == ERROR_ACCESS_DENIED {
            // Read-only, as files from a camera's card are. The phone has no such thing.
            let a = GetFileAttributesW(w.as_ptr());
            if a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_READONLY != 0 {
                SetFileAttributesW(w.as_ptr(), a & !FILE_ATTRIBUTE_READONLY);
                h = open();
            } else {
                return Err(ERROR_ACCESS_DENIED);
            }
        }
        Handle::new(h).ok_or_else(last_error)
    }
}

pub struct About {
    pub size: u64,
    pub time: i64,
    pub links: u32,
    /// Deleted, with only our handle keeping it.
    pub deleted: bool,
}

impl About {
    pub fn of(h: &Handle) -> Option<About> {
        // SAFETY: both structures are ours and their sizes are passed with them.
        unsafe {
            let mut b: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            if GetFileInformationByHandle(h.0, &mut b) == 0 {
                return None;
            }
            let mut s: FILE_STANDARD_INFO = std::mem::zeroed();
            let deleted = GetFileInformationByHandleEx(h.0, FileStandardInfo, &mut s as *mut _ as *mut _, size_of::<FILE_STANDARD_INFO>() as u32) != 0
                && s.DeletePending;
            let t = (b.ftLastWriteTime.dwHighDateTime as i64) << 32 | b.ftLastWriteTime.dwLowDateTime as i64;
            Some(About {
                size: (b.nFileSizeHigh as u64) << 32 | b.nFileSizeLow as u64,
                time: cloud::from_filetime(t),
                links: b.nNumberOfLinks,
                deleted,
            })
        }
    }
}

pub fn read_at(h: &Handle, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
    // SAFETY: the buffer's size is passed with it; without FILE_FLAG_OVERLAPPED the call waits.
    unsafe {
        let mut o: OVERLAPPED = std::mem::zeroed();
        o.Anonymous.Anonymous.Offset = offset as u32;
        o.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let mut n = 0;
        if ReadFile(h.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, &mut o) == 0 && last_error() != ERROR_HANDLE_EOF {
            return Err(std::io::Error::last_os_error());
        }
        Ok(n as usize)
    }
}

pub fn set_time(h: &Handle, ms: i64) {
    let t = cloud::to_filetime(ms);
    let t = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    // SAFETY: the handle can write attributes.
    unsafe { SetFileTime(h.0, null(), null(), &t) };
}

/// A path for std's calls, long ones included.
pub fn wide_dir(p: &Path) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let w = wide_path(p);
    PathBuf::from(std::ffi::OsString::from_wide(&w[..w.len() - 1]))
}

/// Removes everything in `dir` that only stands for something on the phone,
/// and says how many files it left because the phone does not have them.
pub fn clear(dir: &Path) -> usize {
    let mut left = 0;
    for e in cloud::list_here(dir).unwrap_or_default() {
        let path = dir.join(&e.name);
        if e.folder() {
            let inside = clear(&path);
            left += inside;
            // An empty folder is no loss, whoever made it; one with something in it stays by itself.
            if inside == 0 {
                let _ = std::fs::remove_dir(wide_dir(&path));
            }
        } else if e.in_step() || stays_here(&e.name) {
            let _ = std::fs::remove_file(wide_dir(&path));
        } else {
            left += 1;
        }
    }
    left
}

/// The files in `dir` that do not stand for one on the phone, by their paths from `root` on.
pub fn left_here(root: &Path, dir: &str) -> Vec<String> {
    let mut out = Vec::new();
    for e in cloud::list_here(&root.join(dir)).unwrap_or_default() {
        let path = join(dir, &e.name);
        if e.folder() {
            out.extend(left_here(root, &path));
        } else if !e.in_step() && !stays_here(&e.name) {
            out.push(path);
        }
    }
    out
}

/// The path an open file or folder has now, whatever it was called when it was opened.
pub fn path_at(h: &Handle) -> Option<String> {
    let mut b = vec![0u16; 1024];
    loop {
        // SAFETY: the buffer's size is passed with it.
        let n = unsafe { GetFinalPathNameByHandleW(h.0, b.as_mut_ptr(), b.len() as u32, FILE_NAME_NORMALIZED) } as usize;
        match n {
            0 => return None,
            n if n < b.len() => {
                let path = String::from_utf16_lossy(&b[..n]);
                return Some(path.strip_prefix(r"\\?\").map(String::from).unwrap_or(path));
            }
            // Longer than most, and now it is known how long.
            n => b.resize(n + 1, 0),
        }
    }
}

/// The files of `now` under the names they had below `was`: hard links, so
/// the bytes are there twice and on the disk once. A disk that has none gets a
/// copy, and so does a file that is only a stand-in by now: a second name for
/// one would have nothing behind it either.
pub fn link_tree(now: &Path, was: &Path) -> std::io::Result<usize> {
    if now.is_dir() {
        std::fs::create_dir(wide_dir(was))?;
        let mut n = 0;
        for e in cloud::list_here(now).unwrap_or_default() {
            n += link_tree(&now.join(&e.name), &was.join(&e.name))?;
        }
        return Ok(n);
    }
    if cloud::look(now).is_some_and(|e| e.of_phone()) || std::fs::hard_link(wide_dir(now), wide_dir(was)).is_err() {
        std::fs::copy(wide_dir(now), wide_dir(was))?;
    }
    Ok(1)
}

/// Has Explorer list a folder once more, in the windows that show it.
pub fn list_again(folder: &Path) {
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_FLUSHNOWAIT, SHCNF_PATHW};
    let w: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(folder.as_os_str()).chain([0]).collect();
    // SAFETY: a path that ends with a 0, as SHCNF_PATHW says.
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR as i32, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, w.as_ptr().cast(), null()) };
}

/// Whether the person said "move" for this file: it was cut, or Shift is down as it is dropped.
pub fn meant_as_move(path: &str) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    // SAFETY: no conditions.
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT as i32) } < 0;
    shift || super::clip::was_cut(path)
}

/// Whether this path, without its drive, is in the folder for temporary files. A
/// program that unpacks something there and has it dropped on the phone wants
/// none of it back: nobody keeps things there.
pub fn is_temporary(path: &str) -> bool {
    static TEMP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let temp = TEMP.get_or_init(|| {
        let w = wide_path(&std::env::temp_dir());
        // Asked of the folder itself: its name in the settings is often the short one, "C:\Users\SOMEON~1".
        // SAFETY: the path ends with a 0.
        let h = unsafe { CreateFileW(w.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, null_mut()) };
        Handle::new(h).and_then(|h| path_at(&h)).unwrap_or_default().get(2..).unwrap_or_default().to_string()
    });
    !temp.is_empty() && within(path, temp)
}
