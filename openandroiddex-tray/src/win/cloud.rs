//! Windows' Cloud Files, as little of them as a phone needs.
//!
//! It is what OneDrive stands on: a folder whose files are only names until
//! something reads them, and then Windows asks this program for the bytes.
//! It is in every Windows 10 and 11, takes no driver and no administrator,
//! and the folder is a real one, so every program can open what is in it.
//!
//! This file is the calls and nothing else; what they are for is in files.rs.

use std::ffi::c_void;
use std::mem::{offset_of, size_of, zeroed};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::CloudFilters::*;
use windows_sys::Win32::Storage::FileSystem::*;

use super::{last_error, text, text_in, wide, wide_path, Handle};

/// Which file on the phone a file here stands for: the size and the time it
/// was listed with. Windows keeps it with the file and hands it back whenever
/// it asks for the bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub size: u64,
    /// Milliseconds since 1970.
    pub time: i64,
}

impl Mark {
    fn bytes(self) -> [u8; 16] {
        let mut b = [0; 16];
        b[..8].copy_from_slice(&self.size.to_le_bytes());
        b[8..].copy_from_slice(&self.time.to_le_bytes());
        b
    }

    /// `None` when Windows has none for the file, or not one of ours.
    ///
    /// # Safety
    /// `p` points at `n` bytes.
    unsafe fn from(p: *const c_void, n: u32) -> Option<Mark> {
        if p.is_null() || n != 16 {
            return None;
        }
        let b = std::slice::from_raw_parts(p as *const u8, 16);
        Some(Mark { size: u64::from_le_bytes(b[..8].try_into().ok()?), time: i64::from_le_bytes(b[8..].try_into().ok()?) })
    }
}

/// Windows counts in tenths of microseconds since 1601.
const EPOCH: i64 = 116_444_736_000_000_000;

pub fn to_filetime(ms: i64) -> i64 {
    ms.saturating_mul(10_000).saturating_add(EPOCH).max(1)
}

pub fn from_filetime(t: i64) -> i64 {
    (t - EPOCH).div_euclid(10_000)
}

/// One entry of a folder as it is here, on this computer.
#[derive(Debug, Clone)]
pub struct Here {
    pub name: String,
    attributes: u32,
    state: u32,
    pub size: u64,
    /// Milliseconds since 1970.
    pub time: i64,
}

impl Here {
    pub fn folder(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY != 0
    }
    /// Stands for something on the phone. What is not one was put here by someone.
    pub fn of_phone(&self) -> bool {
        self.state != CF_PLACEHOLDER_STATE_INVALID && self.state & CF_PLACEHOLDER_STATE_PLACEHOLDER != 0
    }
    /// The same here and there, as far as this computer knows.
    pub fn in_step(&self) -> bool {
        self.of_phone() && self.state & CF_PLACEHOLDER_STATE_IN_SYNC != 0
    }
    /// Only a name here: its bytes are on the phone.
    pub fn is_away(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS != 0
    }
    /// # Safety
    /// `d` is filled in by one of the Find calls.
    unsafe fn from(d: &WIN32_FIND_DATAW) -> Here {
        let time = (d.ftLastWriteTime.dwHighDateTime as i64) << 32 | d.ftLastWriteTime.dwLowDateTime as i64;
        // For a file that is a placeholder dwReserved0 is its reparse tag, and
        // the tag says the rest. (The call that takes the whole find data is
        // declared for the ANSI one, whose first fields are the same.)
        Here {
            name: text_in(&d.cFileName),
            attributes: d.dwFileAttributes,
            state: CfGetPlaceholderStateFromAttributeTag(d.dwFileAttributes, d.dwReserved0),
            size: (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64,
            time: from_filetime(time),
        }
    }
}

/// What is in a folder here. `None` when it cannot be read.
pub fn list_here(dir: &Path) -> Option<Vec<Here>> {
    let mut out = Vec::new();
    // SAFETY: the pattern ends with a 0, the data is ours, and the search is closed.
    unsafe {
        let mut d: WIN32_FIND_DATAW = zeroed();
        let h = FindFirstFileExW(
            wide_path(&dir.join("*")).as_ptr(),
            FindExInfoBasic,
            &mut d as *mut _ as *mut c_void,
            FindExSearchNameMatch,
            null(),
            FIND_FIRST_EX_LARGE_FETCH,
        );
        if h == INVALID_HANDLE_VALUE {
            return (last_error() == ERROR_FILE_NOT_FOUND).then_some(out);
        }
        loop {
            let e = Here::from(&d);
            if e.name != "." && e.name != ".." {
                out.push(e);
            }
            if FindNextFileW(h, &mut d) == 0 {
                break;
            }
        }
        FindClose(h);
    }
    Some(out)
}

/// One file or folder here, without opening it. `None` when there is none.
pub fn look(path: &Path) -> Option<Here> {
    // SAFETY: as above.
    unsafe {
        let mut d: WIN32_FIND_DATAW = zeroed();
        let h = FindFirstFileExW(wide_path(path).as_ptr(), FindExInfoBasic, &mut d as *mut _ as *mut c_void, FindExSearchNameMatch, null(), 0);
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        FindClose(h);
        Some(Here::from(&d))
    }
}

/// How much of a file is on this computer's disk: a part of it counts, which
/// its attributes would not tell.
pub fn bytes_here(path: &Path) -> u64 {
    let mut high = 0;
    // SAFETY: the path ends with a 0.
    let low = unsafe { GetCompressedFileSizeW(wide_path(path).as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE && last_error() != NO_ERROR { 0 } else { (high as u64) << 32 | low as u64 }
}

fn check(hr: i32) -> Result<(), String> {
    if hr >= 0 { Ok(()) } else { Err(format!("{hr:#010x}")) }
}

/// The part of the parameters that a kind of answer fills in, with its header.
const fn part<T>() -> u32 {
    (offset_of!(CF_OPERATION_PARAMETERS, Anonymous) + size_of::<T>()) as u32
}

// ── placeholders ─────────────────────────────────────────────────────────────

/// A name to be made here, with what the phone says of it.
pub struct New {
    pub name: String,
    pub folder: bool,
    pub mark: Mark,
    /// Shown only with Explorer's "Hidden items": the phone's dot files.
    pub hidden: bool,
}

/// Runs `f` with the names as Windows wants them: an array of structures that
/// point into other arrays, all of which live until `f` is done.
fn placeholders<T>(new: &[New], f: impl FnOnce(&mut [CF_PLACEHOLDER_CREATE_INFO]) -> T) -> T {
    let names: Vec<Vec<u16>> = new.iter().map(|n| wide(&n.name)).collect();
    let marks: Vec<[u8; 16]> = new.iter().map(|n| n.mark.bytes()).collect();
    let mut all: Vec<CF_PLACEHOLDER_CREATE_INFO> = new
        .iter()
        .enumerate()
        .map(|(i, n)| {
            // SAFETY: numbers and pointers, for which 0 is a value.
            let mut p: CF_PLACEHOLDER_CREATE_INFO = unsafe { zeroed() };
            p.RelativeFileName = names[i].as_ptr();
            p.FsMetadata = metadata(n.mark, n.folder, n.hidden);
            p.FileIdentity = marks[i].as_ptr() as *const c_void;
            p.FileIdentityLength = 16;
            p.Flags = CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC;
            p
        })
        .collect();
    f(&mut all)
}

fn metadata(mark: Mark, folder: bool, hidden: bool) -> CF_FS_METADATA {
    let t = to_filetime(mark.time);
    let kind = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    CF_FS_METADATA {
        BasicInfo: FILE_BASIC_INFO {
            CreationTime: t,
            LastAccessTime: t,
            LastWriteTime: t,
            ChangeTime: t,
            // NORMAL is only for a file with no other attribute at all.
            FileAttributes: if hidden { kind & !FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_HIDDEN } else { kind },
        },
        FileSize: if folder { 0 } else { mark.size as i64 },
    }
}

/// Names made in a folder that Windows has the listing of already.
pub fn create(dir: &Path, new: &[New]) -> Result<(), String> {
    for some in new.chunks(500) {
        placeholders(some, |all| {
            let mut done = 0;
            // SAFETY: the array and everything it points at live through the call.
            check(unsafe { CfCreatePlaceholders(wide_path(dir).as_ptr(), all.as_mut_ptr(), all.len() as u32, CF_CREATE_FLAG_NONE, &mut done) })
        })?;
    }
    Ok(())
}

/// A handle to a file or a folder for changing what it is, not what is in it.
fn open_attributes(path: &Path) -> Result<Handle, String> {
    // SAFETY: the path ends with a 0.
    let h = unsafe {
        CreateFileW(
            wide_path(path).as_ptr(),
            FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    Handle::new(h).ok_or_else(|| format!("error {}", last_error()))
}

/// The file changed on the phone: this one stands for the new one from now
/// on, and what was on the disk of the old one goes.
pub fn renew(path: &Path, mark: Mark, hidden: bool) -> Result<(), String> {
    let id = mark.bytes();
    let meta = metadata(mark, false, hidden);
    let mut file = null_mut();
    // SAFETY: `file` is closed when it was opened; the rest lives through the calls.
    unsafe {
        check(CfOpenFileWithOplock(wide_path(path).as_ptr(), CF_OPEN_FILE_FLAG_EXCLUSIVE, &mut file))?;
        let r = check(CfUpdatePlaceholder(
            file,
            &meta,
            id.as_ptr() as *const c_void,
            16,
            null(),
            0,
            // VERIFY: a change made here in this very moment is not thrown away.
            CF_UPDATE_FLAG_VERIFY_IN_SYNC | CF_UPDATE_FLAG_MARK_IN_SYNC | CF_UPDATE_FLAG_DEHYDRATE,
            null_mut(),
            null_mut(),
        ));
        CfCloseHandle(file);
        r
    }
}

/// Windows asks again the next time this folder is opened.
pub fn ask_again(dir: &Path) -> Result<(), String> {
    let h = open_attributes(dir)?;
    // SAFETY: only the handle is used.
    check(unsafe { CfUpdatePlaceholder(h.0, null(), null(), 0, null(), 0, CF_UPDATE_FLAG_ENABLE_ON_DEMAND_POPULATION, null_mut(), null_mut()) })
}

/// A file or folder put here by someone is the phone's from now on. `h` can
/// write to it; a folder's needs only its attributes.
///
/// # Safety
/// `h` is an open handle.
pub unsafe fn adopt(h: HANDLE, mark: Mark) -> Result<(), String> {
    let id = mark.bytes();
    check(CfConvertToPlaceholder(h, id.as_ptr() as *const c_void, 16, CF_CONVERT_FLAG_MARK_IN_SYNC, null_mut(), null_mut()))
}

/// A file of the phone's was changed here, and the phone has the change now.
///
/// # Safety
/// `h` is an open handle that can write, and lets nobody else write.
pub unsafe fn sent(h: HANDLE, mark: Mark, hidden: bool) -> Result<(), String> {
    let id = mark.bytes();
    let id = id.as_ptr() as *const c_void;
    // With the new size and the new time told as well: Windows would go on
    // counting what was added as written since, and every later rename would
    // look like a change. That can only be told as its bytes leave this disk.
    let meta = metadata(mark, false, hidden);
    let all = CF_UPDATE_FLAG_MARK_IN_SYNC | CF_UPDATE_FLAG_DEHYDRATE;
    check(CfUpdatePlaceholder(h, &meta, id, 16, null(), 0, all, null_mut(), null_mut()))
        // Open in another program: its bytes stay for now.
        .or_else(|_| check(CfUpdatePlaceholder(h, null(), id, 16, null(), 0, CF_UPDATE_FLAG_MARK_IN_SYNC, null_mut(), null_mut())))
}

pub fn adopt_folder(path: &Path, mark: Mark) -> Result<(), String> {
    // SAFETY: the path ends with a 0, and the handle is open through the call.
    unsafe {
        let h = CreateFileW(
            wide_path(path).as_ptr(),
            FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | FILE_WRITE_DATA,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        );
        let h = Handle::new(h).ok_or_else(|| format!("error {}", last_error()))?;
        adopt(h.0, mark)
    }
}

/// Which file on the phone the one here stands for, and whether something was
/// written to it here since. `None` for a file that stands for none.
pub fn stands_for(path: &Path) -> Option<(Mark, bool)> {
    let h = open_attributes(path).ok()?;
    // Numbers of 8 bytes, as the structure's first ones are; our 16 bytes come after it.
    let mut b = [0u64; 16];
    let mut n = 0;
    // SAFETY: the size is passed with the buffer, and the mark says how long it is.
    unsafe {
        check(CfGetPlaceholderInfo(h.0, CF_PLACEHOLDER_INFO_STANDARD, b.as_mut_ptr() as *mut c_void, size_of_val(&b) as u32, &mut n)).ok()?;
        let i = b.as_ptr() as *const CF_PLACEHOLDER_STANDARD_INFO;
        let mark = Mark::from((&raw const (*i).FileIdentity) as *const c_void, (*i).FileIdentityLength)?;
        Some((mark, (*i).ModifiedDataSize != 0))
    }
}

/// Tells Windows that a file or folder is the same here and on the phone, or no longer.
pub fn set_in_step(path: &Path, yes: bool) -> Result<(), String> {
    let h = open_attributes(path)?;
    let state = if yes { CF_IN_SYNC_STATE_IN_SYNC } else { CF_IN_SYNC_STATE_NOT_IN_SYNC };
    // SAFETY: only the handle is used.
    check(unsafe { CfSetInSyncState(h.0, state, CF_SET_IN_SYNC_FLAG_NONE, null_mut()) })
}

/// A file that will never be the phone's (Word's lock file): Explorer stops
/// showing it as waiting.
pub fn leave_out(path: &Path) {
    if let Ok(h) = open_attributes(path) {
        // SAFETY: only the handle is used.
        unsafe { CfSetPinState(h.0, CF_PIN_STATE_EXCLUDED, CF_SET_PIN_FLAG_NONE, null_mut()) };
    }
}

/// The bytes of a file leave this computer's disk; the phone has them. Not
/// while anything has the file open, and never a change that is still to go.
pub fn let_go(path: &Path) -> Result<(), String> {
    let mut file = null_mut();
    // SAFETY: closed when it was opened.
    unsafe {
        check(CfOpenFileWithOplock(wide_path(path).as_ptr(), CF_OPEN_FILE_FLAG_EXCLUSIVE, &mut file))?;
        let r = check(CfDehydratePlaceholder(file, 0, -1, CF_DEHYDRATE_FLAG_NONE, null_mut()));
        CfCloseHandle(file);
        r
    }
}


// ── Windows' questions ───────────────────────────────────────────────────────

/// Who has the files: files.rs. Each is called on a thread of Windows' own.
pub trait Provider: Send + Sync {
    /// A folder is opened for the first time.
    fn list(&self, folder: &str, by: &str, answer: ListAnswer);
    /// The program `by` reads a file of which `from..from + length` is not
    /// here: all of it, unless an earlier answer broke off.
    fn data(&self, file: &str, mark: Option<Mark>, from: u64, length: u64, by: u32, answer: DataAnswer);
    /// Whether this program, by its file's name in small letters, is to be let in at all.
    fn lets_in(&self, by: &str) -> bool;
    /// A file is no longer open anywhere. This can come a good while after the
    /// program closed it: Windows' cache holds on to it, and lets go when it has time.
    fn closed(&self, file: &str, by: u32);
    /// Whether a file or folder may go. `test`: the shell only tries whether it could.
    fn may_delete(&self, what: &str, test: bool) -> Result<(), NTSTATUS>;
    fn deleted(&self, what: &str);
    /// About to be renamed or moved: `None` is a place outside the phone's folder.
    fn may_move(&self, from: Place, to: Place, folder: bool, by: &str) -> Result<(), NTSTATUS>;
    fn moved(&self, from: Place, to: Place);
}

/// A path in the phone's folder, or one somewhere else on the same disk
/// (without its drive letter, as Windows says it here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Phone(String),
    Elsewhere(String),
}

/// What an answer needs of the question.
#[derive(Clone, Copy)]
struct Question {
    connection: CF_CONNECTION_KEY,
    transfer: i64,
    request: i64,
}

impl Question {
    fn of(i: &CF_CALLBACK_INFO) -> Question {
        Question { connection: i.ConnectionKey, transfer: i.TransferKey, request: i.RequestKey }
    }

    /// The error is Windows' number for it.
    fn answer(&self, kind: CF_OPERATION_TYPE, p: &mut CF_OPERATION_PARAMETERS) -> Result<(), i32> {
        // SAFETY: both structures are ours and say their own size.
        unsafe {
            let mut o: CF_OPERATION_INFO = zeroed();
            o.StructSize = size_of::<CF_OPERATION_INFO>() as u32;
            o.Type = kind;
            o.ConnectionKey = self.connection;
            o.TransferKey = self.transfer;
            o.RequestKey = self.request;
            match CfExecute(&o, p) {
                hr if hr < 0 => Err(hr),
                _ => Ok(()),
            }
        }
    }
}

/// The answer to [`Provider::list`]: given once, in one go or not at all.
pub struct ListAnswer(Question);

impl ListAnswer {
    /// The folder's names, those not here yet. It is not asked about again.
    pub fn names(self, new: &[New]) -> Result<(), String> {
        let total = new.len() as i64;
        let mut parts = new.chunks(500).peekable();
        if parts.peek().is_none() {
            return self.some(&[], 0, true);
        }
        while let Some(part) = parts.next() {
            self.some(part, total, parts.peek().is_none())?;
        }
        Ok(())
    }

    fn some(&self, new: &[New], total: i64, last: bool) -> Result<(), String> {
        placeholders(new, |all| {
            // SAFETY: a union of plain numbers and pointers.
            let mut p: CF_OPERATION_PARAMETERS = unsafe { zeroed() };
            p.ParamSize = part::<CF_OPERATION_PARAMETERS_0_4>();
            p.Anonymous.TransferPlaceholders = CF_OPERATION_PARAMETERS_0_4 {
                // Without it every path below the folder asks again, without end.
                Flags: if last { CF_OPERATION_TRANSFER_PLACEHOLDERS_FLAG_DISABLE_ON_DEMAND_POPULATION } else { 0 },
                CompletionStatus: STATUS_SUCCESS,
                PlaceholderTotalCount: total,
                PlaceholderArray: if all.is_empty() { null_mut() } else { all.as_mut_ptr() },
                PlaceholderCount: all.len() as u32,
                EntriesProcessed: 0,
            };
            self.0.answer(CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS, &mut p).map_err(|e| format!("{e:#010x}"))
        })
    }

    pub fn failed(self, why: NTSTATUS) {
        // SAFETY: as above.
        let mut p: CF_OPERATION_PARAMETERS = unsafe { zeroed() };
        p.ParamSize = part::<CF_OPERATION_PARAMETERS_0_4>();
        p.Anonymous.TransferPlaceholders.CompletionStatus = why;
        let _ = self.0.answer(CF_OPERATION_TYPE_TRANSFER_PLACEHOLDERS, &mut p);
    }
}

/// The answer to [`Provider::data`]: in pieces, from any thread.
pub struct DataAnswer(Question);

/// Why Windows did not take some bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotTaken {
    /// Nobody waits for them any more: the window was closed, the copy stopped.
    Unwanted,
    /// This computer's disk is full.
    NoRoom,
}

impl From<i32> for NotTaken {
    fn from(hr: i32) -> NotTaken {
        // HRESULT_FROM_WIN32 of the two ways Windows says it.
        match hr as u32 {
            0x8007_0070 | 0x8007_0027 => NotTaken::NoRoom,
            _ => NotTaken::Unwanted,
        }
    }
}

impl DataAnswer {
    /// `bytes` at `from`: whole 4 KB blocks, but for the end of the file.
    pub fn bytes(&self, from: u64, bytes: &[u8]) -> Result<(), NotTaken> {
        self.give(from, bytes.len() as u64, bytes.as_ptr(), STATUS_SUCCESS).map_err(NotTaken::from)
    }

    pub fn failed(&self, from: u64, length: u64, why: NTSTATUS) {
        let _ = self.give(from, length, null(), why);
    }

    fn give(&self, from: u64, length: u64, bytes: *const u8, status: NTSTATUS) -> Result<(), i32> {
        // SAFETY: as above.
        let mut p: CF_OPERATION_PARAMETERS = unsafe { zeroed() };
        p.ParamSize = part::<CF_OPERATION_PARAMETERS_0_0>();
        p.Anonymous.TransferData = CF_OPERATION_PARAMETERS_0_0 {
            Flags: 0,
            CompletionStatus: status,
            Buffer: bytes as *const c_void,
            Offset: from as i64,
            Length: length as i64,
        };
        self.0.answer(CF_OPERATION_TYPE_TRANSFER_DATA, &mut p)
    }
}

/// A folder this program answers for, until it is dropped.
pub struct Connection {
    key: CF_CONNECTION_KEY,
    /// What the callbacks are handed. Freed after the folder is let go.
    context: *mut Context,
}

struct Context {
    provider: std::sync::Arc<dyn Provider>,
    /// The folder's path without its drive letter, as Windows names files in its questions.
    root: String,
}

unsafe impl Send for Connection {}
unsafe impl Sync for Connection {}

/// Answers for `root` from now on.
pub fn connect(root: &Path, provider: std::sync::Arc<dyn Provider>) -> Result<Connection, String> {
    let on = |kind: CF_CALLBACK_TYPE, f: unsafe extern "system" fn(*const CF_CALLBACK_INFO, *const CF_CALLBACK_PARAMETERS)| {
        CF_CALLBACK_REGISTRATION { Type: kind, Callback: Some(f) }
    };
    let table = [
        on(CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS, on_list),
        on(CF_CALLBACK_TYPE_FETCH_DATA, on_data),
        on(CF_CALLBACK_TYPE_NOTIFY_FILE_CLOSE_COMPLETION, on_closed),
        on(CF_CALLBACK_TYPE_NOTIFY_DELETE, on_delete),
        on(CF_CALLBACK_TYPE_NOTIFY_DELETE_COMPLETION, on_deleted),
        on(CF_CALLBACK_TYPE_NOTIFY_RENAME, on_move),
        on(CF_CALLBACK_TYPE_NOTIFY_RENAME_COMPLETION, on_moved),
        CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None },
    ];
    let shown = root.to_string_lossy();
    let context = Box::into_raw(Box::new(Context { provider, root: shown.get(2..).unwrap_or(&shown).to_string() }));
    let mut key = 0;
    // SAFETY: the table is copied by the call; the context lives until the drop below.
    let hr = unsafe {
        CfConnectSyncRoot(
            wide(root).as_ptr(),
            table.as_ptr(),
            context as *const c_void,
            CF_CONNECT_FLAG_REQUIRE_PROCESS_INFO | CF_CONNECT_FLAG_REQUIRE_FULL_FILE_PATH,
            &mut key,
        )
    };
    if let Err(e) = check(hr) {
        // SAFETY: never handed to anyone.
        drop(unsafe { Box::from_raw(context) });
        return Err(e);
    }
    Ok(Connection { key, context })
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the key is ours. The call returns once no callback runs any
        // more, so the context is nobody's after it.
        unsafe {
            CfDisconnectSyncRoot(self.key);
            drop(Box::from_raw(self.context));
        }
    }
}

/// The question's context and its file's place in the folder.
///
/// # Safety
/// `i` is a question of Windows', and its context the one [`connect`] gave.
unsafe fn asked<'a>(i: *const CF_CALLBACK_INFO) -> (&'a CF_CALLBACK_INFO, &'a Context, String) {
    let i = &*i;
    let c = &*(i.CallbackContext as *const Context);
    let path = match place(&c.root, &text(i.NormalizedPath)) {
        Place::Phone(p) | Place::Elsewhere(p) => p,
    };
    (i, c, path)
}

/// Where a path of Windows' (`\Users\me\Open Android DeX\Phone\DCIM`) is.
fn place(root: &str, path: &str) -> Place {
    match path.get(..root.len()) {
        Some(front) if front.eq_ignore_ascii_case(root) || front.to_lowercase() == root.to_lowercase() => match &path[root.len()..] {
            "" => Place::Phone(String::new()),
            rest if rest.starts_with('\\') => Place::Phone(rest[1..].to_string()),
            _ => Place::Elsewhere(path.to_string()),
        },
        _ => Place::Elsewhere(path.to_string()),
    }
}

/// The program that asks, by its file's name: "explorer.exe".
unsafe fn by(i: &CF_CALLBACK_INFO) -> String {
    if i.ProcessInfo.is_null() {
        return String::new();
    }
    let path = text((*i.ProcessInfo).ImagePath);
    path.rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
}

/// This program's own name, as [`by`] has it. Its short runs (shell.rs) are
/// other processes that go by the same one.
pub fn us() -> &'static str {
    static US: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    US.get_or_init(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        exe.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
    })
}

/// The program that asks, by its number.
unsafe fn id(i: &CF_CALLBACK_INFO) -> u32 {
    if i.ProcessInfo.is_null() { 0 } else { (*i.ProcessInfo).ProcessId }
}

unsafe fn is_us(i: &CF_CALLBACK_INFO) -> bool {
    id(i) == std::process::id()
}

unsafe extern "system" fn on_list(i: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    let (i, c, folder) = asked(i);
    let (by, answer) = (by(i), ListAnswer(Question::of(i)));
    if c.provider.lets_in(&by) {
        c.provider.list(&folder, &by, answer);
    } else {
        answer.failed(STATUS_CLOUD_FILE_ACCESS_DENIED);
    }
}

unsafe extern "system" fn on_data(i: *const CF_CALLBACK_INFO, p: *const CF_CALLBACK_PARAMETERS) {
    let (i, c, file) = asked(i);
    let d = (*p).Anonymous.FetchData;
    let from = d.RequiredFileOffset.max(0) as u64;
    let length = (d.RequiredLength.max(0) as u64).min((i.FileSize.max(0) as u64).saturating_sub(from));
    let mark = Mark::from(i.FileIdentity, i.FileIdentityLength);
    let answer = DataAnswer(Question::of(i));
    if c.provider.lets_in(&by(i)) {
        c.provider.data(&file, mark, from, length, id(i), answer);
    } else {
        answer.failed(from, length, STATUS_CLOUD_FILE_ACCESS_DENIED);
    }
}

unsafe extern "system" fn on_closed(i: *const CF_CALLBACK_INFO, p: *const CF_CALLBACK_PARAMETERS) {
    if is_us(&*i) || (*p).Anonymous.CloseCompletion.Flags & CF_CALLBACK_CLOSE_COMPLETION_FLAG_DELETED != 0 {
        return;
    }
    let (i, c, file) = asked(i);
    c.provider.closed(&file, id(i));
}

/// Answers a "may I": 0 is yes.
unsafe fn allow(i: &CF_CALLBACK_INFO, kind: CF_OPERATION_TYPE, r: Result<(), NTSTATUS>) {
    let status = r.err().unwrap_or(STATUS_SUCCESS);
    let mut p: CF_OPERATION_PARAMETERS = zeroed();
    if kind == CF_OPERATION_TYPE_ACK_DELETE {
        p.ParamSize = part::<CF_OPERATION_PARAMETERS_0_7>();
        p.Anonymous.AckDelete.CompletionStatus = status;
    } else {
        p.ParamSize = part::<CF_OPERATION_PARAMETERS_0_6>();
        p.Anonymous.AckRename.CompletionStatus = status;
    }
    let _ = Question::of(i).answer(kind, &mut p);
}

unsafe extern "system" fn on_delete(i: *const CF_CALLBACK_INFO, p: *const CF_CALLBACK_PARAMETERS) {
    let (i, c, what) = asked(i);
    let test = (*p).Anonymous.Delete.Flags & CF_CALLBACK_DELETE_FLAG_IS_UNDELETE != 0;
    let r = if is_us(i) { Ok(()) } else { c.provider.may_delete(&what, test) };
    allow(i, CF_OPERATION_TYPE_ACK_DELETE, r);
}

unsafe extern "system" fn on_deleted(i: *const CF_CALLBACK_INFO, _: *const CF_CALLBACK_PARAMETERS) {
    let (i, c, what) = asked(i);
    if !is_us(i) {
        c.provider.deleted(&what);
    }
}

unsafe extern "system" fn on_move(i: *const CF_CALLBACK_INFO, p: *const CF_CALLBACK_PARAMETERS) {
    let info = &*i;
    let c = &*(info.CallbackContext as *const Context);
    let m = (*p).Anonymous.Rename;
    let from = place(&c.root, &text(info.NormalizedPath));
    let to = place(&c.root, &text(m.TargetPath));
    let folder = m.Flags & CF_CALLBACK_RENAME_FLAG_IS_DIRECTORY != 0;
    let r = if is_us(info) { Ok(()) } else { c.provider.may_move(from, to, folder, &by(info)) };
    allow(info, CF_OPERATION_TYPE_ACK_RENAME, r);
}

unsafe extern "system" fn on_moved(i: *const CF_CALLBACK_INFO, p: *const CF_CALLBACK_PARAMETERS) {
    let info = &*i;
    if is_us(info) {
        return;
    }
    let c = &*(info.CallbackContext as *const Context);
    let from = place(&c.root, &text((*p).Anonymous.RenameCompletion.SourcePath));
    c.provider.moved(from, place(&c.root, &text(info.NormalizedPath)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_the_phones_only_below_its_folder() {
        let root = r"\Users\me\Open Android DeX\Galaxy A13";
        let phone = |p: &str| Place::Phone(p.into());
        assert_eq!(place(root, root), phone(""));
        assert_eq!(place(root, r"\Users\me\Open Android DeX\Galaxy A13\DCIM\a.jpg"), phone(r"DCIM\a.jpg"));
        assert_eq!(place(root, r"\users\ME\open android dex\galaxy a13\DCIM"), phone("DCIM"));
        // A folder beside it whose name only begins the same.
        let beside = r"\Users\me\Open Android DeX\Galaxy A13 (2)\DCIM";
        assert_eq!(place(root, beside), Place::Elsewhere(beside.into()));
        assert_eq!(place(root, r"\$Recycle.Bin\S-1\$R.jpg"), Place::Elsewhere(r"\$Recycle.Bin\S-1\$R.jpg".into()));
        assert_eq!(place(root, "é"), Place::Elsewhere("é".into()), "a cut inside a letter is no path of ours");
    }

    #[test]
    fn a_time_goes_there_and_back() {
        for ms in [0, 1, 1_700_000_000_123, -1000, 4_102_444_800_000] {
            assert_eq!(from_filetime(to_filetime(ms)), ms);
        }
    }

    #[test]
    fn a_mark_is_read_back_as_written() {
        let m = Mark { size: 5 << 32, time: 1_700_000_000_123 };
        let b = m.bytes();
        unsafe {
            assert_eq!(Mark::from(b.as_ptr() as *const c_void, 16), Some(m));
            assert_eq!(Mark::from(b.as_ptr() as *const c_void, 8), None);
            assert_eq!(Mark::from(null(), 0), None);
        }
    }
}
