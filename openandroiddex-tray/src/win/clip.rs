//! The clipboard, for one question: which files were *cut* in Explorer?
//!
//! Explorer moves what is dragged within a disk without saying that nobody
//! asked for a move (files.rs, "A drag is a copy"). For Cut it does say so:
//! the files are on the clipboard, and beside them that they are to move.
//!
//! It empties the clipboard the moment the paste is done, and what was pasted
//! can be noticed here only after that. So the clipboard is not asked then: it
//! tells of each of its changes, for as long as a phone's folder is open, and
//! what was cut last is remembered a little longer than it is in there.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

use super::files::lock;
use super::names::within;
use super::wide;

/// How long what was cut still counts once the clipboard has something else, or nothing.
const LONGER: Duration = Duration::from_secs(3);

/// What was cut last, and since when it is not in the clipboard any more.
struct Cut {
    files: Vec<String>,
    over: Option<Instant>,
}

static CUT: Mutex<Cut> = Mutex::new(Cut { files: Vec::new(), over: None });

impl Cut {
    /// The clipboard has changed, and these are the files cut in it now.
    fn changed(&mut self, files: Vec<String>, now: Instant) {
        if files.is_empty() {
            self.over.get_or_insert(now);
        } else {
            *self = Cut { files, over: None };
        }
    }

    /// Whether this path is one of them, or in one. It may be without its drive, as Windows tells of a file elsewhere on a disk.
    fn has(&self, path: &str, now: Instant) -> bool {
        let still = self.over.is_none_or(|t| now.duration_since(t) < LONGER);
        still && self.files.iter().any(|c| within(path, if path.starts_with('\\') { c.get(2..).unwrap_or(c) } else { c }))
    }
}

/// Hears of every change of the clipboard from now on, or no longer.
pub fn listen(window: HWND, on: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(on, Ordering::Relaxed) == on {
        return;
    }
    // SAFETY: a window of our own.
    unsafe {
        if on {
            AddClipboardFormatListener(window);
            changed();
        } else {
            RemoveClipboardFormatListener(window);
            *lock(&CUT) = Cut { files: Vec::new(), over: None };
        }
    }
}

/// The clipboard has something else in it now.
pub fn changed() {
    // SAFETY: no conditions.
    if unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) } == 0 {
        lock(&CUT).changed(Vec::new(), Instant::now());
        return;
    }
    // On a thread of its own: the program that put the files there answers when it likes.
    std::thread::spawn(|| {
        let files = cut_files();
        lock(&CUT).changed(files, Instant::now());
    });
}

pub fn was_cut(path: &str) -> bool {
    lock(&CUT).has(path, Instant::now())
}

fn cut_files() -> Vec<String> {
    let mut files = Vec::new();
    // SAFETY: the clipboard is closed again, and nothing got from it is used after that.
    unsafe {
        // Another program may have it for a moment.
        if !(0..10).any(|_| {
            let open = OpenClipboard(null_mut()) != 0;
            if !open {
                std::thread::sleep(Duration::from_millis(20));
            }
            open
        }) {
            return files;
        }
        let effect = GetClipboardData(RegisterClipboardFormatW(wide("Preferred DropEffect").as_ptr()));
        let moves = !effect.is_null() && GlobalSize(effect) >= 4 && {
            let p = GlobalLock(effect) as *const u32;
            let e = if p.is_null() { 0 } else { *p };
            GlobalUnlock(effect);
            e & DROPEFFECT_MOVE != 0
        };
        if moves {
            let drop = GetClipboardData(CF_HDROP as u32);
            if !drop.is_null() {
                let n = DragQueryFileW(drop as _, u32::MAX, null_mut(), 0);
                let mut b = vec![0u16; 4096];
                for i in 0..n {
                    let len = DragQueryFileW(drop as _, i, b.as_mut_ptr(), b.len() as u32) as usize;
                    files.push(String::from_utf16_lossy(&b[..len]));
                }
            }
        }
        CloseClipboard();
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_cut_counts_a_moment_longer_than_it_is_in_the_clipboard() {
        let t = Instant::now();
        let mut c = Cut { files: Vec::new(), over: None };
        assert!(!c.has(r"C:\Users\me\Desktop\a.txt", t));
        c.changed(vec![r"C:\Users\me\Desktop\a.txt".into(), r"C:\Users\me\Desktop\Trip".into()], t);
        assert!(c.has(r"C:\Users\me\desktop\A.txt", t) && c.has(r"\Users\me\Desktop\a.txt", t), "with and without its drive");
        assert!(c.has(r"\Users\me\Desktop\Trip\day 1\b.jpg", t), "what is in a folder goes with it");
        assert!(!c.has(r"\Users\me\Desktop\a.txt.bak", t) && !c.has(r"\Users\me\Desktop\Trip 2", t));
        // Pasted: Explorer empties the clipboard. A second change does not begin the moment anew.
        c.changed(Vec::new(), t + Duration::from_secs(60));
        c.changed(Vec::new(), t + Duration::from_secs(62));
        assert!(c.has(r"\Users\me\Desktop\a.txt", t + Duration::from_secs(62)));
        assert!(!c.has(r"\Users\me\Desktop\a.txt", t + Duration::from_secs(63)));
        // Cut anew.
        c.changed(vec![r"C:\b.txt".into()], t + Duration::from_secs(70));
        assert!(c.has(r"\b.txt", t + Duration::from_secs(90)) && !c.has(r"\Users\me\Desktop\a.txt", t + Duration::from_secs(70)));
    }
}
