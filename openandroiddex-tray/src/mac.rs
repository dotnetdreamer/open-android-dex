//! What the Mac's half (mac/, in Swift) uses of this: the phones and their
//! files, as C functions. Finder's extension and the icon in the menu bar are
//! Swift because the system's own interfaces for them are; everything that
//! speaks to a phone is the same code as in Windows' program.
//!
//! mac/oadx.h is the other side of this file, and says what each one does.
//!
//! A pointer that is handed out is given back once, to the `_free` or `_close`
//! of its kind. Text is UTF-8 with a 0 at its end. A request that failed says
//! why in `out`, as text.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::RawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::phone::{Asked, Delete, Entry, Fail, Phone, Pieces, Watch};
use crate::phones::{Known, Phones, Search};
use crate::screen::{Hands, News, Place, Screens, Standing};
use crate::{adb, log};

/// For a program that runs on after it was started, adb's server above all: it gets none of this program's open files.
/// Swift's pipes are handed on to whatever is started meanwhile, and a server that got one kept its end of it. Whoever
/// read from that pipe waited until the server ended, and with it the icon, which could then not even be quit.
pub fn alone(cmd: &mut Command) {
    // SAFETY: between fork and exec only calls that need no lock and no memory are allowed, and these two are such.
    unsafe {
        cmd.pre_exec(|| {
            for fd in 3..libc::getdtablesize() {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(())
        });
    }
}

/// Bytes made here.
#[repr(C)]
pub struct Bytes {
    at: *mut u8,
    length: usize,
}

impl Bytes {
    fn of(b: Vec<u8>) -> Bytes {
        // Boxed, so that the length alone is enough to give it back.
        let b = Box::leak(b.into_boxed_slice());
        Bytes { at: b.as_mut_ptr(), length: b.len() }
    }
}

/// Where a function of the caller's is called with something of the caller's.
/// SAFETY (Send, Sync): the header says these are called from any thread.
#[derive(Clone, Copy)]
struct Theirs(*mut c_void);
unsafe impl Send for Theirs {}
unsafe impl Sync for Theirs {}

impl Theirs {
    // Asked for as a whole: a closure would otherwise take only the pointer in it, which is not Send.
    fn it(&self) -> *mut c_void {
        self.0
    }
}

/// SAFETY of all below: the pointers are the caller's or came from here, as the header asks.
unsafe fn text<'a>(p: *const c_char) -> std::borrow::Cow<'a, str> {
    if p.is_null() { "".into() } else { CStr::from_ptr(p).to_string_lossy() }
}

unsafe fn give(out: *mut Bytes, b: Vec<u8>) {
    if !out.is_null() {
        out.write(Bytes::of(b));
    }
}

/// How it went, as the header (oadx.h) numbers it.
fn number(e: &Fail) -> c_int {
    match e {
        Fail::NotFound => 1,
        Fail::Exists => 2,
        Fail::Full => 3,
        Fail::Denied => 4,
        Fail::Changed => 5,
        Fail::Failed(_) => 6,
        Fail::NotEmpty => 7,
        Fail::Gone(_) => 8,
        Fail::Stopped => 9,
        Fail::Locked => 10,
        Fail::Starting => 11,
        Fail::NoCard => 12,
    }
}

unsafe fn answer(out: *mut Bytes, r: Asked<Vec<u8>>) -> c_int {
    match r {
        Ok(b) => {
            give(out, b);
            0
        }
        Err(e) => {
            give(out, e.to_string().into_bytes());
            number(&e)
        }
    }
}

/// `u8 folder, u64 size, i64 time, u16 length` and the name, little-endian as this Mac is.
fn packed(e: &Entry, into: &mut Vec<u8>) {
    into.push(e.folder as u8);
    into.extend_from_slice(&e.size.to_le_bytes());
    into.extend_from_slice(&e.time.to_le_bytes());
    into.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
    into.extend_from_slice(e.name.as_bytes());
}

#[no_mangle]
pub unsafe extern "C" fn oadx_free(b: Bytes) {
    if !b.at.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(b.at, b.length)));
    }
}

#[no_mangle]
pub unsafe extern "C" fn oadx_log_to(path: *const c_char) {
    log::to(PathBuf::from(&*text(path)));
}

#[no_mangle]
pub unsafe extern "C" fn oadx_log(line: *const c_char) {
    log!("{}", text(line));
}

// ── which phones there are ───────────────────────────────────────────────────

#[no_mangle]
pub unsafe extern "C" fn oadx_phones(adb: *const c_char, remembered: *const c_char, changed: extern "C" fn(*mut c_void), of: *mut c_void) -> *const Phones {
    let of = Theirs(of);
    let p = Phones::new(PathBuf::from(&*text(adb)), PathBuf::from(&*text(remembered)), Box::new(move || changed(of.it())));
    p.start();
    Arc::into_raw(p)
}

/// The same again, counted: what is called through a pointer keeps living while it runs.
unsafe fn kept<T>(p: *const T) -> Arc<T> {
    Arc::increment_strong_count(p);
    Arc::from_raw(p)
}

#[no_mangle]
pub unsafe extern "C" fn oadx_phones_look(p: *const Phones) {
    kept(p).refresh();
}

#[no_mangle]
pub unsafe extern "C" fn oadx_phones_call_back(p: *const Phones, id: *const c_char) {
    kept(p).call_back(Some(&text(id)));
}

fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json(search: &Search, phones: &[Known]) -> String {
    let (word, why) = match search {
        Search::Off => ("off", ""),
        Search::Looking => ("looking", ""),
        Search::On => ("on", ""),
        Search::Failed(why) => ("failed", why.as_str()),
    };
    let phones: Vec<String> = phones
        .iter()
        .map(|k| {
            let state = match k.state {
                adb::State::Ready => "ready",
                adb::State::Unauthorized => "unauthorized",
                _ => "away",
            };
            format!(
                "{{\"id\":{},\"serial\":{},\"name\":{},\"state\":\"{state}\",\"wifi\":{},\"battery\":{},\"charging\":{},\"free\":{},\"total\":{}}}",
                quoted(&k.id),
                quoted(&k.serial),
                quoted(&k.name),
                k.wifi,
                k.battery.map_or("null".to_string(), |b| b.to_string()),
                k.charging,
                k.free,
                k.total
            )
        })
        .collect();
    format!("{{\"search\":\"{word}\",\"why\":{},\"phones\":[{}]}}", quoted(why), phones.join(","))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_phones_list(p: *const Phones, out: *mut Bytes) {
    let p = kept(p);
    give(out, json(&p.search(), &p.list()).into_bytes());
}

/// The adb serial a phone is reached by now.
#[no_mangle]
pub unsafe extern "C" fn oadx_serial_of(p: *const Phones, id: *const c_char, out: *mut Bytes) -> bool {
    let serial = kept(p).serial_of(&text(id));
    let there = serial.is_some();
    give(out, serial.unwrap_or_default().into_bytes());
    there
}

// ── a phone's own screen in a window ─────────────────────────────────────────

type Where = extern "C" fn(u32, *mut Place) -> bool;

/// The caller's way to say where a program's window is.
static WHERE: OnceLock<Where> = OnceLock::new();

fn place(pid: u32) -> Option<Place> {
    let mut p = Place { x: 0, y: 0, w: 0, h: 0 };
    WHERE.get().is_some_and(|there| there(pid, &mut p)).then_some(p)
}

/// Ends scrcpy at once. Asked with a SIGTERM it does not hear it: SDL looks for that when its next event comes, and a
/// phone's picture that stands still brings none. The phone's half sees that nobody is there any more, and ends too.
fn end(pid: u32) {
    extern "C" {
        fn kill(pid: c_int, how: c_int) -> c_int;
    }
    const SIGKILL: c_int = 9;
    // SAFETY: the number is still its own: this program holds on to a child until it has ended.
    unsafe { kill(pid as c_int, SIGKILL) };
}

/// Has a window close with this program also when that is ended by force and closes nothing itself. macOS has nothing
/// that ties one program to another, so a small one of ours sleeps until the first of the two ends
/// (mac/phones/main.swift, "until"). It is that one because it runs in the sandbox of whoever starts it.
fn tie(window: &Child) {
    // From Contents/Helpers/OpenAndroidDeXBar.app/Contents/MacOS/OpenAndroidDeXBar to Contents/MacOS.
    let Some(ours) = std::env::current_exe().ok().and_then(|e| Some(e.ancestors().nth(5)?.join("MacOS/oadx-phones"))) else { return };
    let mut cmd = Command::new(ours);
    cmd.args(["until".to_string(), std::process::id().to_string(), window.id().to_string()]);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    alone(&mut cmd);
    match cmd.spawn() {
        // Waited for, or it would stand in the list of programs as one that has ended until the icon ends too.
        Ok(mut c) => drop(std::thread::Builder::new().name("window-tie".into()).spawn(move || c.wait())),
        Err(e) => log!("screen: nothing closes the window if the icon is ended by force: {e}"),
    }
}

/// Which window is in front is for Swift to change (mac/bar/Screens.swift).
const HANDS: Hands =
    Hands { tie, allow: |_| {}, is_there: |pid| place(pid).is_some(), to_front: |_| {}, place, close: end, kill: end, plays: || true };

#[no_mangle]
pub unsafe extern "C" fn oadx_screens(
    phones: *const Phones,
    bin: *const c_char,
    home: *const c_char,
    there: Where,
    news: extern "C" fn(*mut c_void, *const c_char, *const c_char),
    of: *mut c_void,
) -> *const Screens {
    let _ = WHERE.set(there);
    let of = Theirs(of);
    let c = |s: &str| CString::new(s.replace('\0', "")).unwrap_or_default();
    let told = move |id: &str, what: News| {
        let (id, problem) = (c(id), if let News::Problem(p) | News::Done(p) = what { Some(c(&p)) } else { None });
        news(of.it(), id.as_ptr(), problem.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()));
    };
    Arc::into_raw(Screens::new(kept(phones), PathBuf::from(&*text(bin)), PathBuf::from(&*text(home)), HANDS, Box::new(told)))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screen_show(p: *const Screens, id: *const c_char, name: *const c_char, room: Place) {
    kept(p).show(&text(id), &text(name), Some(room));
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screen_hush(p: *const Screens, phone: *const c_char) {
    kept(p).hush(&text(phone));
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screen_unhush(p: *const Screens, phone: *const c_char) {
    kept(p).unhush(&text(phone));
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screens_looked_at(p: *const Screens) {
    kept(p).looked_at();
}

/// The own number of the phone that goes by `name`, which may be any adb serial of it. False when there is none.
#[no_mangle]
pub unsafe extern "C" fn oadx_find(p: *const Phones, name: *const c_char, out: *mut Bytes) -> bool {
    let id = kept(p).find(&text(name)).map(|k| k.id);
    let there = id.is_some();
    give(out, id.unwrap_or_default().into_bytes());
    there
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screen_is(p: *const Screens, id: *const c_char, pid: *mut u32) -> c_int {
    let (p, id) = (kept(p), text(id));
    if !pid.is_null() {
        pid.write(p.pid(&id).unwrap_or(0));
    }
    match p.standing(&id) {
        Standing::Closed => 0,
        Standing::Opening => 1,
        Standing::Open => 2,
    }
}

#[no_mangle]
pub unsafe extern "C" fn oadx_screens_close(p: *const Screens) {
    kept(p).close_all();
}

// ── one phone's files ────────────────────────────────────────────────────────

#[no_mangle]
pub unsafe extern "C" fn oadx_open(serial: *const c_char, dex: *const c_char, out: *mut Bytes) -> *const Phone {
    let serial = text(serial);
    match Phone::open(&serial, Path::new(&*text(dex)), |line| log!("phone: {line}")) {
        Ok(p) => Arc::into_raw(p),
        Err(e) => {
            give(out, e.into_bytes());
            std::ptr::null()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn oadx_is_gone(p: *const Phone) -> bool {
    (*p).is_gone()
}

/// Lets large files go over the phone's Wi-Fi too while it is on the cable, when adb has both.
#[no_mangle]
pub unsafe extern "C" fn oadx_beside(all: *const Phones, p: *const Phone, id: *const c_char) {
    (*p).set_second(kept(all).beside(&text(id), (*p).serial()));
}

#[no_mangle]
pub unsafe extern "C" fn oadx_close(p: *const Phone) {
    let p = Arc::from_raw(p);
    p.close();
}

#[no_mangle]
pub unsafe extern "C" fn oadx_list(p: *const Phone, path: *const c_char, out: *mut Bytes) -> c_int {
    answer(
        out,
        (*p).list(&text(path)).map(|all| {
            let mut b = Vec::with_capacity(4 + all.len() * 48);
            b.extend_from_slice(&(all.len() as u32).to_le_bytes());
            all.iter().for_each(|e| packed(e, &mut b));
            b
        }),
    )
}

fn one(e: Entry) -> Vec<u8> {
    let mut b = Vec::with_capacity(64);
    packed(&e, &mut b);
    b
}

#[no_mangle]
pub unsafe extern "C" fn oadx_stat(p: *const Phone, path: *const c_char, out: *mut Bytes) -> c_int {
    answer(out, (*p).stat(&text(path)).map(one))
}

#[no_mangle]
pub extern "C" fn oadx_stop_new() -> *const AtomicBool {
    Arc::into_raw(Arc::new(AtomicBool::new(false)))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_stop(s: *const AtomicBool) {
    (*s).store(true, Ordering::Relaxed);
}

#[no_mangle]
pub unsafe extern "C" fn oadx_stop_free(s: *const AtomicBool) {
    drop(Arc::from_raw(s));
}

/// Reads or writes all of `n` bytes at a place in a file, from any thread.
fn whole(n: usize, mut some: impl FnMut(usize) -> isize) -> std::io::Result<usize> {
    let mut at = 0;
    while at < n {
        match some(at) {
            0 => break,
            k @ 1.. => at += k as usize,
            _ => {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
        }
    }
    Ok(at)
}

#[no_mangle]
pub unsafe extern "C" fn oadx_get(
    p: *const Phone,
    path: *const c_char,
    from: u64,
    length: u64,
    size: u64,
    time: i64,
    fd: RawFd,
    first: bool,
    came: extern "C" fn(*mut c_void, u64),
    of: *mut c_void,
    stop: *const AtomicBool,
    out: *mut Bytes,
) -> c_int {
    let (of, stop) = (Theirs(of), &*stop);
    let r = (*p).get(&text(path), from, length, (size, time), &Pieces::of(length), first, |at, bytes| {
        if stop.load(Ordering::Relaxed) {
            return Err(Fail::Stopped);
        }
        match whole(bytes.len(), |k| libc::pwrite(fd, bytes[k..].as_ptr() as *const c_void, bytes.len() - k, (at + k as u64) as libc::off_t)) {
            Ok(n) if n == bytes.len() => {
                came(of.it(), n as u64);
                Ok(())
            }
            Ok(_) => Err(Fail::Failed("no more of it could be written here".into())),
            Err(e) => Err(Fail::Failed(format!("could not write it here: {e}"))),
        }
    });
    answer(out, r.map(|()| Vec::new()))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_put(
    p: *const Phone,
    path: *const c_char,
    size: u64,
    time: i64,
    replace: bool,
    fd: RawFd,
    went: extern "C" fn(*mut c_void, u64),
    of: *mut c_void,
    stop: *const AtomicBool,
    out: *mut Bytes,
) -> c_int {
    let of = Theirs(of);
    let read = |at: u64, b: &mut [u8]| {
        let n = b.len();
        whole(n, |k| unsafe { libc::pread(fd, b[k..].as_mut_ptr() as *mut c_void, n - k, (at + k as u64) as libc::off_t) })
    };
    answer(out, (*p).put(&text(path), size, time, replace, read, |n| went(of.it(), n as u64), &*stop).map(one))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_mkdir(p: *const Phone, path: *const c_char, out: *mut Bytes) -> c_int {
    answer(out, (*p).mkdir(&text(path)).map(|()| Vec::new()))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_rename(p: *const Phone, from: *const c_char, to: *const c_char, replace: bool, out: *mut Bytes) -> c_int {
    answer(out, (*p).rename(&text(from), &text(to), replace).map(|()| Vec::new()))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_delete(p: *const Phone, path: *const c_char, for_good: bool, out: *mut Bytes) -> c_int {
    let how = if for_good { Delete::OnlyItself } else { Delete::ToTrash };
    answer(out, (*p).delete(&text(path), how).map(String::into_bytes))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_thumb(p: *const Phone, path: *const c_char, px: u32, out: *mut Bytes) -> c_int {
    answer(out, (*p).thumb(&text(path), px))
}

// ── changes made on the phone ────────────────────────────────────────────────

#[no_mangle]
pub unsafe extern "C" fn oadx_watch(p: *const Phone) -> *const Watch {
    (*p).watch().map_or(std::ptr::null(), |w| Arc::into_raw(Arc::new(w)))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_watch_add(w: *const Watch, path: *const c_char) -> bool {
    (*w).add(&text(path)).is_ok()
}

#[no_mangle]
pub unsafe extern "C" fn oadx_watch_next(w: *const Watch, out: *mut Bytes) -> c_int {
    answer(out, (*w).next().map(String::into_bytes))
}

#[no_mangle]
pub unsafe extern "C" fn oadx_watch_stop(w: *const Watch) {
    (*w).stop();
}

#[no_mangle]
pub unsafe extern "C" fn oadx_watch_free(w: *const Watch) {
    drop(Arc::from_raw(w));
}

// ── one icon at a time ───────────────────────────────────────────────────────

/// The first icon listens here, in the folder it is given. A socket's path may
/// have 104 characters and a sandbox's own folder is long, so it is reached
/// from inside that folder.
const DOOR: &str = "tray.sock";

#[no_mangle]
pub unsafe extern "C" fn oadx_only_one(dir: *const c_char, words: *const c_char, told: extern "C" fn(*mut c_void, *const c_char), of: *mut c_void) -> bool {
    let (dir, words, of) = (PathBuf::from(&*text(dir)), text(words), Theirs(of));
    let _ = std::fs::create_dir_all(&dir);
    if std::env::set_current_dir(&dir).is_err() {
        // Two icons are better than none.
        return true;
    }
    for _ in 0..3 {
        if let Ok(mut s) = UnixStream::connect(DOOR) {
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut said = String::new();
            // What it answers is read: an icon that is just ending answers nothing, and this one takes its place.
            if writeln!(s, "{words}").is_ok() && BufReader::new(s).read_line(&mut said).is_ok() && said.trim() == "done" {
                return false;
            }
        }
        let _ = std::fs::remove_file(DOOR);
        let Ok(l) = UnixListener::bind(DOOR) else {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new(&s).read_line(&mut line).is_ok() {
                    if let Ok(line) = std::ffi::CString::new(line.trim_end()) {
                        told(of.it(), line.as_ptr());
                        let _ = writeln!(&s, "done");
                    }
                }
            }
        });
        return true;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_runs_on_keeps_none_of_our_files() {
        // As Swift makes a pipe: whatever is started gets it too.
        let mut p = [0; 2];
        assert_eq!(unsafe { libc::pipe(p.as_mut_ptr()) }, 0);
        let mut stays = Command::new("/bin/sleep");
        stays.arg("20");
        alone(&mut stays);
        let mut stays = stays.spawn().expect("sleep");
        // The last end of it that could write, so there is nothing to wait for.
        unsafe { libc::close(p[1]) };
        let mut wait = libc::pollfd { fd: p[0], events: libc::POLLIN, revents: 0 };
        let over = unsafe { libc::poll(&mut wait, 1, 3000) } == 1 && wait.revents & libc::POLLHUP != 0;
        let _ = stays.kill().and_then(|()| stays.wait());
        unsafe { libc::close(p[0]) };
        assert!(over, "the program that runs on still has the pipe");
    }

    #[test]
    fn the_list_is_json_whatever_a_phone_is_called() {
        let mut k = Known::away("R5", "He said \"hi\"\\\n");
        k.battery = Some(84);
        let j = crate::json::Json::parse(&json(&Search::On, &[k])).expect("json");
        let p = &j.get("phones").unwrap().list()[0];
        assert_eq!(p.get("name").and_then(|n| n.text()), Some("He said \"hi\"\\\n"));
        assert_eq!(j.get("search").and_then(|n| n.text()), Some("on"));
    }

    #[test]
    fn a_listing_is_packed_as_the_header_says() {
        let mut b = Vec::new();
        packed(&Entry { name: "ü.jpg".into(), folder: false, size: 3, time: -1 }, &mut b);
        assert_eq!(b, [&[0u8, 3, 0, 0, 0, 0, 0, 0, 0][..], &[255; 8], &[6, 0], "ü.jpg".as_bytes()].concat());
    }
}
