//! Where something that was moved into a phone's folder came from.
//!
//! Windows 11 says so when it tells of the move (cloud.rs, `on_moved`). Windows
//! 10 says nothing of a move that began outside the folder: the file is there
//! all at once, like a new one. But the disk keeps a list of every change on
//! it, its USN journal, and since Windows 10 1607 every program may read that,
//! with the names left out: this file went from that folder to this one, each
//! by its number. A number leads to a path, so no name is needed, and nobody
//! has to be an administrator.

use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Ioctl::*;
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::{wide_path, Handle};

const SHARED: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// Something that went from one folder of the disk to another: its number, and theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub what: u64,
    pub from: u64,
    pub to: u64,
}

pub struct Journal {
    /// A folder on that disk, through which the list is asked for: the disk itself only an administrator may open.
    at: Handle,
    id: u64,
    /// Up to where the list was read.
    next: i64,
    /// What left a folder, when where it went is still to come in the list.
    left: HashMap<u64, u64>,
}

impl Journal {
    /// The list of the disk `folder` is on, from now on. `None` where a disk has none, or lets nobody read it.
    pub fn from_now(folder: &Path) -> Option<Journal> {
        let w = wide_path(folder);
        // SAFETY: the path ends with a 0.
        let at = unsafe {
            CreateFileW(w.as_ptr(), FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, SHARED, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, null_mut())
        };
        let mut j = Journal { at: Handle::new(at)?, id: 0, next: 0, left: HashMap::new() };
        j.to_the_end().then_some(j)
    }

    fn to_the_end(&mut self) -> bool {
        self.left.clear();
        // SAFETY: Windows fills a structure of ours, and is told its size.
        unsafe {
            let mut d: USN_JOURNAL_DATA_V0 = zeroed();
            let mut n = 0u32;
            let size = size_of::<USN_JOURNAL_DATA_V0>() as u32;
            let ok = DeviceIoControl(self.at.0, FSCTL_QUERY_USN_JOURNAL, null(), 0, &raw mut d as *mut _, size, &mut n, null_mut()) != 0;
            if ok {
                (self.id, self.next) = (d.UsnJournalID, d.NextUsn);
            }
            ok
        }
    }

    /// What went from one folder to another since this was asked last.
    pub fn moves(&mut self) -> Vec<Moved> {
        let mut moved = Vec::new();
        // Numbers rather than bytes: what is in it starts on multiples of 8.
        let mut buf = vec![0u64; 8 * 1024];
        loop {
            let ask = READ_USN_JOURNAL_DATA_V0 {
                StartUsn: self.next,
                ReasonMask: USN_REASON_RENAME_OLD_NAME | USN_REASON_RENAME_NEW_NAME,
                ReturnOnlyOnClose: 0,
                Timeout: 0,
                BytesToWaitFor: 0,
                UsnJournalID: self.id,
            };
            let mut n = 0u32;
            // SAFETY: both sizes are passed with what they belong to.
            let ok = unsafe {
                DeviceIoControl(
                    self.at.0,
                    FSCTL_READ_UNPRIVILEGED_USN_JOURNAL,
                    &raw const ask as *const _,
                    size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                    buf.as_mut_ptr() as *mut _,
                    (buf.len() * 8) as u32,
                    &mut n,
                    null_mut(),
                ) != 0
            };
            if !ok {
                // The list was begun anew, or more happened than it holds.
                self.to_the_end();
                return moved;
            }
            // SAFETY: Windows filled `n` bytes of the buffer.
            let got = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, (n as usize).min(buf.len() * 8)) };
            let before = self.next;
            self.next = got.first_chunk::<8>().map_or(before, |b| i64::from_le_bytes(*b));
            self.read(got.get(8..).unwrap_or_default(), &mut moved);
            if got.len() <= 8 || self.next == before {
                return moved;
            }
        }
    }

    /// Takes the moves out of a piece of the list. Each is there twice, once with the folder it left and once with the one it went to.
    fn read(&mut self, mut list: &[u8], moved: &mut Vec<Moved>) {
        while list.len() >= size_of::<USN_RECORD_V2>() {
            // SAFETY: there are bytes enough for one, and any bytes are one.
            let r = unsafe { std::ptr::read_unaligned(list.as_ptr() as *const USN_RECORD_V2) };
            let (what, folder) = (r.FileReferenceNumber, r.ParentFileReferenceNumber);
            if r.Reason & USN_REASON_RENAME_OLD_NAME != 0 {
                self.left.insert(what, folder);
            } else if let Some(from) = self.left.remove(&what).filter(|f| *f != folder) {
                moved.push(Moved { what, from, to: folder });
            }
            match list.get(r.RecordLength as usize..) {
                Some(rest) if r.RecordLength > 0 => list = rest,
                _ => return,
            }
        }
    }

    /// The file or folder with this number, to ask what it is called and where it is.
    pub fn open(&self, number: u64) -> Option<Handle> {
        // SAFETY: a structure of ours with its size in it.
        unsafe {
            let id = FILE_ID_DESCRIPTOR {
                dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
                Type: FileIdType,
                Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: number as i64 },
            };
            Handle::new(OpenFileById(self.at.0, &id, FILE_READ_ATTRIBUTES, SHARED, null(), FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::disk::path_at;
    use super::*;

    /// On this computer's real disk: what a normal program is told of its own moves.
    #[test]
    fn a_move_is_found_with_both_folders() {
        let base = std::env::temp_dir().join(format!("oadx-journal-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        for d in [&from, &to] {
            std::fs::create_dir_all(d).unwrap();
        }
        // A disk without such a list has nothing to find.
        if let Some(mut j) = Journal::from_now(&to) {
            for (d, n) in [(&from, "a.txt"), (&from, "b.txt"), (&to, "own.txt")] {
                std::fs::write(d.join(n), n).unwrap();
            }
            std::fs::rename(from.join("a.txt"), to.join("a.txt")).unwrap();
            // Only another name, in the same folder: not one of them.
            std::fs::rename(to.join("own.txt"), to.join("renamed.txt")).unwrap();
            std::fs::create_dir(from.join("folder")).unwrap();
            std::fs::rename(from.join("folder"), to.join("folder")).unwrap();
            let path = |j: &Journal, n| j.open(n).and_then(|h| path_at(&h)).unwrap_or_default().to_lowercase();
            // Other programs move things too.
            let mine = |j: &Journal, all: Vec<Moved>| -> Vec<[String; 3]> {
                let all = all.iter().map(|m| [path(j, m.from), path(j, m.to), path(j, m.what)]);
                all.filter(|m| m[2].contains(&format!("oadx-journal-{}", std::process::id()))).collect()
            };
            let got = j.moves();
            let got = mine(&j, got);
            assert_eq!(got.len(), 2, "{got:?}");
            for (m, name) in got.iter().zip(["a.txt", "folder"]) {
                assert!(m[0].ends_with(r"\from") && m[1].ends_with(r"\to"), "{m:?}");
                assert!(m[2].ends_with(&format!(r"\to\{name}")), "{m:?}");
            }
            // Told once.
            let again = j.moves();
            assert!(mine(&j, again).is_empty());
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}
