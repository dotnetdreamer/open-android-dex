//! A phone's files, over the cable or Wi-Fi: the computer's half of
//! openandroiddex-wmd's `FileServer`, whose class comment has the wire.
//!
//! [`Phone::open`] puts the server on the phone (the same dex the app brings)
//! and starts it; it runs for as long as the stream that started it is open.
//! Every request has a connection to itself while it runs, and the
//! connections are kept for the next one.
//!
//! **What makes it fast.** One stream through adb fills half a USB 2 cable at
//! most: each packet waits for the word that it came. So a large file goes in
//! pieces over eight streams at once ([`Phone::each`]), either way, and small
//! files go eight at a time, each in one message. What may be on its way at
//! once is counted in lanes ([`Phone::lane`]), which a listing does not need:
//! a folder opens while a film is being copied. A large file on its way to a
//! phone on the cable goes over its Wi-Fi as well, when adb has that too
//! ([`Phone::set_second`]): a USB 2 cable is slower that way than the other.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::adb;

/// The wire this speaks; the server says its own in its first answer.
const VERSION: u16 = 1;
/// Requests running at once, the ones that carry files included.
const AT_ONCE: usize = LANES + 6;
/// Pieces of files, and small files, on their way at once. Eight fill a cable;
/// more gain nothing (measured on three phones), and take memory here.
const LANES: usize = 8;
/// A piece of a file: the server takes them in steps of this, and a file no
/// larger goes in one message.
pub const PIECE: usize = 1 << 20;
/// Pieces on their way over the phone's Wi-Fi beside the cable.
const SECOND_LANES: usize = 4;
/// From this many pieces on it is worth it.
const FOR_SECOND: u64 = 16;
/// Where the server's program lies on the phone: its own name, so it is never
/// swapped under a run of the app's.
const ON_PHONE: &str = "/data/local/tmp/oadx-files.dex";

/// Why the phone did not do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    NotFound,
    Exists,
    /// No room for it on the phone.
    Full,
    Denied,
    /// The file is no longer the one that was listed.
    Changed,
    NotEmpty,
    /// Started, and unlocked by nobody since: Android keeps its files closed until then.
    Locked,
    /// Its storage is being started again, as Android does when a memory card
    /// is taken out in the middle of a copy: all of it is back in seconds.
    Starting,
    /// The memory card it is on is not in the phone.
    NoCard,
    /// Anything else the phone says.
    Failed(String),
    /// The phone itself went: the cable, the Wi-Fi, or the server on it.
    Gone(String),
    /// Stopped by the person here.
    Stopped,
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::NotFound => f.write_str("not on the phone"),
            Fail::Exists => f.write_str("there is one of that name already"),
            Fail::Full => f.write_str("the phone is full"),
            Fail::Denied => f.write_str("the phone does not allow it"),
            Fail::Changed => f.write_str("changed on the phone"),
            Fail::NotEmpty => f.write_str("the folder is not empty"),
            Fail::Locked => f.write_str("it has not been unlocked since it was started"),
            Fail::Starting => f.write_str("its storage is starting again"),
            Fail::NoCard => f.write_str("its memory card is not in it"),
            Fail::Failed(why) => write!(f, "the phone said: {why}"),
            Fail::Gone(why) => write!(f, "the phone is gone: {why}"),
            Fail::Stopped => f.write_str("stopped"),
        }
    }
}

fn gone(e: std::io::Error) -> Fail {
    Fail::Gone(e.to_string())
}

pub type Asked<T> = Result<T, Fail>;

/// A file or a folder, as the phone lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// Last changed, in milliseconds since 1970.
    pub time: i64,
}

/// How a delete is meant; the numbers are the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Delete {
    /// For good, and a folder only when nothing is in it.
    OnlyItself = 0,
    /// Into the phone's "Recently deleted", where it stays 30 days.
    ToTrash = 2,
}

/// A file server running on a phone.
pub struct Phone {
    serial: String,
    socket: String,
    /// The stream that started the server. The server ends when it closes.
    life: TcpStream,
    gone: AtomicBool,
    pool: Mutex<Pool>,
    returned: Condvar,
    lanes: Mutex<Lanes>,
    lane_free: Condvar,
    second: Mutex<Second>,
}

/// Another way to the same phone, for large files only: its Wi-Fi while it is on the cable.
#[derive(Default)]
struct Second {
    serial: Option<String>,
    idle: Vec<TcpStream>,
    /// When it last failed. The cable carries on alone, and it is tried again later.
    failed: Option<Instant>,
}

#[derive(Default)]
struct Pool {
    idle: Vec<TcpStream>,
    out: usize,
}

/// Who may have a piece on its way: [`LANES`] at once, the others in line.
#[derive(Default)]
struct Lanes {
    used: usize,
    line: VecDeque<u64>,
    ticket: u64,
}

/// The right to have one piece, or one small file, on its way.
struct Lane<'a>(&'a Phone);

impl Drop for Lane<'_> {
    fn drop(&mut self) {
        let mut l = lock(&self.0.lanes);
        l.used -= 1;
        let next = !l.line.is_empty();
        drop(l);
        if next {
            self.0.lane_free.notify_all();
        }
    }
}

/// The pieces of a file that have not arrived yet, handed out one at a time.
/// It outlives a phone that goes and comes back: what arrived is not sent again.
pub struct Pieces {
    left: Mutex<Left>,
    /// One arrived, came back or failed.
    news: Condvar,
    count: u64,
}

#[derive(Default)]
struct Left {
    /// The next one nobody had yet, and those that came back.
    next: u64,
    back: Vec<u64>,
    /// On their way over the second, slower way.
    slow: Vec<u64>,
    /// Of those, the ones that were then sent over the cable too; and the
    /// ones of which one has arrived and the other, still coming, counts for nothing.
    twice: Vec<u64>,
    late: Vec<u64>,
    arrived: u64,
    failed: Option<Fail>,
}

/// Takes `i` out of `v`; `false` when it was not in it.
fn take_out(v: &mut Vec<u64>, i: u64) -> bool {
    v.iter().position(|x| *x == i).map(|k| v.swap_remove(k)).is_some()
}

impl Pieces {
    pub fn of(length: u64) -> Pieces {
        Pieces { left: Mutex::default(), news: Condvar::new(), count: length.div_ceil(PIECE as u64) }
    }

    fn take(&self, slow: bool) -> Option<u64> {
        let mut l = lock(&self.left);
        if l.failed.is_some() {
            return None;
        }
        let new = l.back.pop().or_else(|| {
            let i = l.next;
            l.next = (i + 1).min(self.count);
            (i < self.count).then_some(i)
        });
        if new.is_none() && !slow {
            // The last few that are still on the slower way are here sooner when they are sent again.
            let i = l.slow.pop()?;
            l.twice.push(i);
            return Some(i);
        }
        if slow {
            l.slow.extend(new);
        }
        new
    }

    /// One arrived. `false` when it had already, the other way.
    fn came(&self, i: u64) -> bool {
        let mut l = lock(&self.left);
        if take_out(&mut l.late, i) {
            return false;
        }
        if take_out(&mut l.twice, i) {
            l.late.push(i);
        }
        take_out(&mut l.slow, i);
        l.arrived += 1;
        drop(l);
        self.news.notify_all();
        true
    }

    fn put_back(&self, i: u64) {
        let mut l = lock(&self.left);
        // Of one that is on its way twice, the other still is, or was here first.
        if !take_out(&mut l.late, i) && !take_out(&mut l.twice, i) {
            take_out(&mut l.slow, i);
            l.back.push(i);
        }
        drop(l);
        self.news.notify_all();
    }

    fn fail(&self, e: Fail) {
        lock(&self.left).failed.get_or_insert(e);
        self.news.notify_all();
    }

    /// How many are new to take.
    fn untaken(&self) -> u64 {
        let l = lock(&self.left);
        self.count - l.next + l.back.len() as u64
    }

    /// Waits until there is one to take over the cable. `false` when all have arrived, or one failed.
    fn wait(&self) -> bool {
        let mut l = lock(&self.left);
        loop {
            if l.failed.is_some() || l.arrived == self.count {
                return false;
            }
            if l.next < self.count || !l.back.is_empty() || !l.slow.is_empty() {
                return true;
            }
            l = self.news.wait(l).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Phone {
    /// The server on `serial`, started. `dex` is the program for it, on this
    /// computer. `said` gets each line the server prints, for the log.
    pub fn open(serial: &str, dex: &std::path::Path, said: impl Fn(&str) + Send + 'static) -> adb::Res<Arc<Phone>> {
        put_server(serial, dex)?;
        // Named afresh every time: one still ending from before keeps its own.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let socket = format!("oadx-files-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let mut life = adb::open(
            serial,
            &format!("exec:CLASSPATH={ON_PHONE} exec app_process / com.ccrstech.openandroiddex.wmd.FileServer {socket}"),
        )?;
        // The slowest phone here takes 1.3 s; one that is just waking up, more.
        let _ = life.set_read_timeout(Some(Duration::from_secs(20)));
        let mut line = Vec::new();
        loop {
            let mut b = [0u8; 1];
            match life.read(&mut b) {
                Ok(0) => return Err(format!("the file server ended at once: {}", String::from_utf8_lossy(&line).trim())),
                Ok(_) if b[0] == b'\n' => {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    if text.contains("files ready") {
                        said(&text);
                        break;
                    }
                    if text.starts_with("ERROR") {
                        return Err(text);
                    }
                    line.clear();
                }
                Ok(_) => line.push(b[0]),
                Err(e) => return Err(format!("the file server did not start: {e}")),
            }
        }
        let _ = life.set_read_timeout(None);
        let phone = Arc::new(Phone {
            serial: serial.to_string(),
            socket,
            life: life.try_clone().map_err(|e| e.to_string())?,
            gone: AtomicBool::new(false),
            pool: Mutex::default(),
            returned: Condvar::new(),
            lanes: Mutex::default(),
            lane_free: Condvar::new(),
            second: Mutex::default(),
        });
        // What it prints goes to the log, and its end is known the moment it comes.
        let weak = Arc::downgrade(&phone);
        std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let mut line = Vec::new();
            while let Ok(n @ 1..) = life.read(&mut buf) {
                for &b in &buf[..n] {
                    if b == b'\n' {
                        // The server's own. Some phones' systems print pages of their own beside them.
                        if [&b"INFO"[..], b"WARN", b"ERROR"].iter().any(|w| line.starts_with(w)) {
                            said(String::from_utf8_lossy(&line).trim());
                        }
                        line.clear();
                    } else if line.len() < 2000 {
                        line.push(b);
                    }
                }
            }
            if let Some(p) = weak.upgrade() {
                p.ended();
            }
        });
        let hello = phone.ask(b'H', &[]).map_err(|e| e.to_string())?;
        let version = Reader(&hello).u16().unwrap_or(0);
        if version != VERSION {
            return Err(format!("the phone's file server speaks version {version}, this one {VERSION}"));
        }
        Ok(phone)
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub fn socket(&self) -> &str {
        &self.socket
    }

    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// Ends the server, and with it every request still running.
    pub fn close(&self) {
        let _ = self.life.shutdown(Shutdown::Both);
        self.ended();
    }

    fn ended(&self) {
        self.gone.store(true, Ordering::Release);
        for s in lock(&self.pool).idle.drain(..) {
            let _ = s.shutdown(Shutdown::Both);
        }
        self.returned.notify_all();
        // Under its lock: one that has just looked, and is about to wait, hears of it too.
        drop(lock(&self.lanes));
        self.lane_free.notify_all();
    }

    /// Waits for a lane, in line. What a person opens goes before what is only being copied.
    fn lane(&self, first: bool) -> Asked<Lane<'_>> {
        let mut l = lock(&self.lanes);
        l.ticket += 1;
        let me = l.ticket;
        if first {
            l.line.push_front(me);
        } else {
            l.line.push_back(me);
        }
        while !self.is_gone() && (l.used >= LANES || l.line.front() != Some(&me)) {
            l = self.lane_free.wait(l).unwrap_or_else(PoisonError::into_inner);
        }
        l.line.retain(|t| *t != me);
        if self.is_gone() {
            return Err(Fail::Gone("the file server ended".into()));
        }
        l.used += 1;
        // Two lanes may have come free at once, and only the first in line looked.
        if l.used < LANES && !l.line.is_empty() {
            self.lane_free.notify_all();
        }
        Ok(Lane(self))
    }

    /// A lane nobody waits for, or nothing.
    fn spare_lane(&self) -> Option<Lane<'_>> {
        let mut l = lock(&self.lanes);
        if l.used >= LANES || !l.line.is_empty() || self.is_gone() {
            return None;
        }
        l.used += 1;
        Some(Lane(self))
    }

    /// Another adb serial this same phone has, over Wi-Fi: what is large goes that way too.
    pub fn set_second(&self, serial: Option<String>) {
        let mut s = lock(&self.second);
        if s.serial != serial {
            *s = Second { serial, ..Default::default() };
        }
    }

    fn second_way(&self) -> Option<String> {
        let s = lock(&self.second);
        s.serial.clone().filter(|w| *w != self.serial && s.failed.is_none_or(|t| t.elapsed() > Duration::from_secs(30)))
    }

    /// Carries every piece still left, on as many threads as there are lanes
    /// that nobody else needs. `carry` does it, with a piece's number, a
    /// buffer to use and a connection; `here` hears of each that arrived,
    /// once. The first failure ends it all.
    fn each(
        &self,
        pieces: &Pieces,
        first: bool,
        both_ways: bool,
        carry: impl Fn(u64, &mut Vec<u8>, &mut TcpStream) -> Asked<()> + Sync,
        here: impl Fn(u64, &[u8]) -> Asked<()> + Sync,
    ) -> Asked<()> {
        lock(&pieces.left).failed = None;
        let arrived = |i: u64, buf: &[u8]| {
            if pieces.came(i) {
                here(i, buf).unwrap_or_else(|e| pieces.fail(e));
            }
        };
        // One piece, in the lane that was got for it; `false` when there was none to take.
        let go = |lane: Lane<'_>, buf: &mut Vec<u8>| {
            let Some(i) = pieces.take(false) else { return false };
            let r = self.with(|s| carry(i, buf, s));
            drop(lane);
            match r {
                Ok(()) => arrived(i, buf),
                Err(e) => {
                    pieces.put_back(i);
                    pieces.fail(e);
                }
            }
            true
        };
        let helpers = AtomicUsize::new(0);
        let seconds: Mutex<Vec<Option<TcpStream>>> = Mutex::default();
        std::thread::scope(|s| {
            if let Some(serial) = self.second_way().filter(|_| both_ways && pieces.count >= FOR_SECOND) {
                for _ in 0..SECOND_LANES {
                    let (serial, seconds, carry, arrived) = (serial.clone(), &seconds, &carry, &arrived);
                    let _ = std::thread::Builder::new().name("files-second".into()).stack_size(128 * 1024).spawn_scoped(s, move || {
                        self.over_second(&serial, pieces, seconds, carry, arrived);
                    });
                }
            }
            let mut buf = Vec::new();
            while pieces.wait() {
                // Company, for as long as there are pieces for it and nobody else wants the lanes.
                while (helpers.load(Ordering::Relaxed) as u64) < pieces.untaken().saturating_sub(1).min(LANES as u64 - 1) {
                    let Some(lane) = self.spare_lane() else { break };
                    helpers.fetch_add(1, Ordering::Relaxed);
                    let (go, helpers) = (&go, &helpers);
                    let began = std::thread::Builder::new().name("files-piece".into()).stack_size(128 * 1024).spawn_scoped(s, move || {
                        let mut buf = Vec::new();
                        let mut lane = Some(lane);
                        while let Some(l) = lane {
                            if !go(l, &mut buf) {
                                break;
                            }
                            lane = self.spare_lane();
                        }
                        helpers.fetch_sub(1, Ordering::Relaxed);
                    });
                    if began.is_err() {
                        helpers.fetch_sub(1, Ordering::Relaxed);
                        break;
                    }
                }
                match self.lane(first) {
                    Ok(lane) => drop(go(lane, &mut buf)),
                    Err(e) => pieces.fail(e),
                }
            }
            // What is still on the second way has come over the cable meanwhile, or is wanted no more.
            for s in lock(&seconds).iter_mut().filter_map(Option::take) {
                let _ = s.shutdown(Shutdown::Both);
            }
        });
        lock(&pieces.left).failed.take().map_or(Ok(()), Err)
    }

    /// Carries pieces over the phone's second way until there are none. When
    /// it fails the cable has them all: nothing is lost by it but time.
    fn over_second(
        &self,
        serial: &str,
        pieces: &Pieces,
        seconds: &Mutex<Vec<Option<TcpStream>>>,
        carry: &(impl Fn(u64, &mut Vec<u8>, &mut TcpStream) -> Asked<()> + Sync),
        arrived: &impl Fn(u64, &[u8]),
    ) {
        let kept = lock(&self.second).idle.pop();
        let new = kept.is_none();
        let Ok(mut s) = kept.map_or_else(adb::connect, Ok) else { return };
        // Known to `each` before it is used: it may wait long for a Wi-Fi that is gone.
        let Ok(copy) = s.try_clone() else { return };
        let me = {
            let mut all = lock(seconds);
            all.push(Some(copy));
            all.len() - 1
        };
        let mut works = !new || self.reach(&mut s, serial).is_ok();
        let mut buf = Vec::new();
        while works {
            let Some(i) = pieces.take(true) else { break };
            match carry(i, &mut buf, &mut s) {
                Ok(()) => arrived(i, &buf),
                Err(e) => {
                    pieces.put_back(i);
                    match e {
                        Fail::Gone(_) => works = false,
                        // What the phone says against the file counts, whichever way it came.
                        e => pieces.fail(e),
                    }
                }
            }
        }
        // Gone from the list means ended by `each`: then it did not fail, and is of no use any more.
        if lock(seconds)[me].take().is_some() {
            let mut second = lock(&self.second);
            if works {
                second.idle.push(s);
            } else {
                crate::log!("files: the Wi-Fi beside the cable failed, the cable goes on alone");
                (second.failed, second.idle) = (Some(Instant::now()), Vec::new());
            }
        }
    }

    fn connection(&self) -> Asked<TcpStream> {
        let mut pool = lock(&self.pool);
        while pool.out >= AT_ONCE && !self.is_gone() {
            pool = self.returned.wait(pool).unwrap_or_else(PoisonError::into_inner);
        }
        if self.is_gone() {
            return Err(Fail::Gone("the file server ended".into()));
        }
        pool.out += 1;
        if let Some(s) = pool.idle.pop() {
            return Ok(s);
        }
        drop(pool);
        match self.connect() {
            Ok(s) => Ok(s),
            Err(e) => {
                lock(&self.pool).out -= 1;
                self.returned.notify_one();
                Err(Fail::Gone(e))
            }
        }
    }

    fn connect(&self) -> adb::Res<TcpStream> {
        // The server was there a moment ago: a computer too busy to say so at once is no reason to begin anew.
        let mut s = adb::connect_in(Duration::from_secs(5))?;
        self.reach(&mut s, &self.serial)?;
        Ok(s)
    }

    /// Has a connection to the adb server go on to the file server, by one of the phone's ways.
    fn reach(&self, s: &mut TcpStream, serial: &str) -> adb::Res<()> {
        adb::go_on(s, serial, &format!("localabstract:{}", self.socket))?;
        // A phone that is busy may take its time; one that says nothing for this long is not coming back.
        let _ = s.set_read_timeout(Some(Duration::from_secs(40)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(40)));
        Ok(())
    }

    /// `f` with a connection of its own, kept for the next request unless it broke.
    fn with<T>(&self, f: impl FnOnce(&mut TcpStream) -> Asked<T>) -> Asked<T> {
        let mut s = self.connection()?;
        let r = f(&mut s);
        let mut pool = lock(&self.pool);
        pool.out -= 1;
        if !matches!(r, Err(Fail::Gone(_))) && !self.is_gone() {
            pool.idle.push(s);
        }
        drop(pool);
        self.returned.notify_one();
        r
    }

    fn ask(&self, op: u8, request: &[u8]) -> Asked<Vec<u8>> {
        self.with(|s| {
            send(s, op, request)?;
            answer(s)
        })
    }

    pub fn list(&self, path: &str) -> Asked<Vec<Entry>> {
        let b = self.ask(b'L', &text(path))?;
        let mut r = Reader(&b);
        let n = r.u32()?;
        (0..n).map(|_| r.entry()).collect()
    }

    /// One file or folder.
    pub fn stat(&self, path: &str) -> Asked<Entry> {
        let b = self.ask(b'S', &text(path))?;
        Reader(&b).entry()
    }

    /// The `length` bytes of a file from `from` on, in pieces as they come and
    /// from several threads: `got` hears where each belongs. The file must
    /// still be the one listed with that size and time. `pieces` is of that
    /// length, and has what is still missing when the phone went halfway.
    /// `first`: someone waits for it, so it goes before what is only being copied.
    #[allow(clippy::too_many_arguments)]
    pub fn get(
        &self,
        path: &str,
        from: u64,
        length: u64,
        (size, time): (u64, i64),
        pieces: &Pieces,
        first: bool,
        got: impl Fn(u64, &[u8]) -> Asked<()> + Sync,
    ) -> Asked<()> {
        let carry = |i: u64, buf: &mut Vec<u8>, s: &mut TcpStream| {
            let at = i * PIECE as u64;
            let want = (length - at).min(PIECE as u64) as usize;
            let mut q = text(path);
            q.extend_from_slice(&(from + at).to_be_bytes());
            q.extend_from_slice(&(want as u32).to_be_bytes());
            q.extend_from_slice(&size.to_be_bytes());
            q.extend_from_slice(&time.to_be_bytes());
            send(s, b'R', &q)?;
            let (status, n) = head(s)?;
            buf.resize(n, 0);
            s.read_exact(buf).map_err(gone)?;
            match status {
                0 if n == want => Ok(()),
                // Shorter than the listing said.
                0 => Err(Fail::Changed),
                _ => Err(refusal(status, buf)),
            }
        };
        // (Not over the second way: a cable carries as much from a phone as cable and Wi-Fi together did.)
        self.each(pieces, first, false, carry, |i, bytes| got(from + i * PIECE as u64, bytes))
    }

    /// A file to the phone. `from` reads it here, at any place and from
    /// several threads at once; `sent` hears of all that arrived; `stop` gives
    /// up, and then nothing of it stays on the phone.
    #[allow(clippy::too_many_arguments)]
    pub fn put(
        &self,
        path: &str,
        size: u64,
        time: i64,
        replace: bool,
        from: impl Fn(u64, &mut [u8]) -> std::io::Result<usize> + Sync,
        sent: impl Fn(usize) + Sync,
        stop: &AtomicBool,
    ) -> Asked<Entry> {
        // `n` bytes from `at` on, behind the head of a message that is in `m` already.
        let fill = |m: &mut Vec<u8>, at: u64, n: usize| {
            let head = m.len();
            m.resize(head + n, 0);
            match from(at, &mut m[head..]) {
                Ok(k) if k == n => Ok(()),
                Ok(_) => Err(Fail::Failed("it became shorter while it was read here".into())),
                Err(e) => Err(Fail::Failed(format!("could not read it here: {e}"))),
            }
        };
        let not_stopped = || if stop.load(Ordering::Relaxed) { Err(Fail::Stopped) } else { Ok(()) };
        if size <= PIECE as u64 {
            let mut q = text(path);
            q.extend_from_slice(&time.to_be_bytes());
            q.push(replace as u8);
            let mut m = Vec::with_capacity(5 + q.len() + size as usize);
            m.push(b'F');
            m.extend_from_slice(&((q.len() + size as usize) as u32).to_be_bytes());
            m.extend_from_slice(&q);
            fill(&mut m, 0, size as usize)?;
            let _lane = self.lane(false)?;
            not_stopped()?;
            let b = self.with(|s| {
                s.write_all(&m).map_err(gone)?;
                answer(s)
            })?;
            sent(size as usize);
            return Reader(&b).entry();
        }

        let mut q = text(path);
        q.extend_from_slice(&size.to_be_bytes());
        q.extend_from_slice(&time.to_be_bytes());
        q.push(replace as u8);
        // Refused here when there is no room or no such folder, before a byte is sent.
        let id = Reader(&self.ask(b'B', &q)?).u32()?;
        let bytes_of = |i: u64| (size - i * PIECE as u64).min(PIECE as u64) as usize;
        let carry = |i: u64, m: &mut Vec<u8>, s: &mut TcpStream| {
            not_stopped()?;
            let at = i * PIECE as u64;
            let n = bytes_of(i);
            m.clear();
            m.push(b'b');
            m.extend_from_slice(&((12 + n) as u32).to_be_bytes());
            m.extend_from_slice(&id.to_be_bytes());
            m.extend_from_slice(&at.to_be_bytes());
            fill(m, at, n)?;
            s.write_all(m).map_err(gone)?;
            answer(s).map(drop)
        };
        let r = self.each(&Pieces::of(size), false, true, carry, |i, _| {
            sent(bytes_of(i));
            Ok(())
        });
        if let Err(e @ Fail::Gone(_)) = r {
            // The server throws away what it has of it, when it ends.
            return Err(e);
        }
        let mut q = id.to_be_bytes().to_vec();
        q.push(r.is_ok() as u8);
        let end = self.ask(b'E', &q);
        r?;
        Reader(&end?).entry()
    }

    pub fn mkdir(&self, path: &str) -> Asked<()> {
        self.ask(b'M', &text(path)).map(drop)
    }

    pub fn rename(&self, from: &str, to: &str, replace: bool) -> Asked<()> {
        let mut q = text(from);
        q.extend(text(to));
        q.push(replace as u8);
        self.ask(b'N', &q).map(drop)
    }

    /// Where it went in the phone's "Recently deleted"; "" when it is gone for good.
    pub fn delete(&self, path: &str, how: Delete) -> Asked<String> {
        let mut q = text(path);
        q.push(how as u8);
        self.ask(b'D', &q).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// A small picture of a file (see [`thumb_over`]), where one process does it all.
    #[cfg(target_os = "macos")]
    pub fn thumb(&self, path: &str, px: u32) -> Asked<Vec<u8>> {
        self.with(|s| thumb_over(s, path, px))
    }

    /// A connection that hears of changes in the folders it is told of.
    pub fn watch(&self) -> Asked<Watch> {
        let s = self.connect().map_err(Fail::Gone)?;
        let _ = s.set_read_timeout(None);
        Ok(Watch(s))
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = self.life.shutdown(Shutdown::Both);
    }
}

/// A connection to a server that another process of ours started: the one
/// that draws Explorer's thumbnails (win/thumbs.rs) has nothing else to do with the phone.
pub fn connect_to(serial: &str, socket: &str) -> adb::Res<TcpStream> {
    let s = adb::open(serial, &format!("localabstract:{socket}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(15)));
    Ok(s)
}

/// A JPEG of a picture, a video or a song's cover, at most `px` on its longer side.
pub fn thumb_over(s: &mut TcpStream, path: &str, px: u32) -> Asked<Vec<u8>> {
    let mut q = text(path);
    q.extend_from_slice(&px.to_be_bytes());
    send(s, b'T', &q)?;
    answer(s)
}

/// Folders on the phone being watched: one end adds folders, the other waits.
pub struct Watch(TcpStream);

impl Watch {
    pub fn add(&self, path: &str) -> Asked<()> {
        send(&mut &self.0, b'P', &text(path))
    }

    /// The next folder that something changed in.
    pub fn next(&self) -> Asked<String> {
        let (_, n) = head(&mut &self.0)?;
        let mut path = vec![0u8; n];
        (&self.0).read_exact(&mut path).map_err(gone)?;
        String::from_utf8(path).map_err(|_| Fail::Failed("a path that is no text".into()))
    }

    /// Ends a [`Watch::next`] that waits.
    pub fn stop(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// The server's program on the phone, as it is here: pushed when its size or
/// its time differ, under another name first, so one running keeps its own.
fn put_server(serial: &str, dex: &std::path::Path) -> adb::Res<()> {
    let meta = std::fs::metadata(dex).map_err(|e| format!("{}: {e}", dex.display()))?;
    let time = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |d| d.as_secs() as u32);
    let there = adb::run(serial, &format!("stat -c '%s %Y' {ON_PHONE} 2>/dev/null"), Duration::from_secs(10))?;
    if there.trim() == format!("{} {time}", meta.len()) {
        return Ok(());
    }
    let data = std::fs::read(dex).map_err(|e| format!("{}: {e}", dex.display()))?;
    adb::push(serial, &format!("{ON_PHONE}.new"), &data, time)?;
    let moved = adb::run(serial, &format!("mv -f {ON_PHONE}.new {ON_PHONE} && echo done"), Duration::from_secs(10))?;
    if moved.trim() == "done" { Ok(()) } else { Err(format!("the phone did not keep its file server: {}", moved.trim())) }
}

// ── the wire ─────────────────────────────────────────────────────────────────

fn send(s: &mut impl Write, op: u8, request: &[u8]) -> Asked<()> {
    let mut m = Vec::with_capacity(5 + request.len());
    m.push(op);
    m.extend_from_slice(&(request.len() as u32).to_be_bytes());
    m.extend_from_slice(request);
    s.write_all(&m).map_err(gone)
}

/// An answer's status and length.
fn head(s: &mut impl Read) -> Asked<(u8, usize)> {
    let mut h = [0u8; 5];
    s.read_exact(&mut h).map_err(gone)?;
    let n = u32::from_be_bytes([h[1], h[2], h[3], h[4]]) as usize;
    // A listing of a hundred thousand names is 8 MB: past this it is no answer of ours.
    if n > 64 << 20 { Err(Fail::Gone(format!("an answer of {n} bytes"))) } else { Ok((h[0], n)) }
}

fn answer(s: &mut impl Read) -> Asked<Vec<u8>> {
    let (status, n) = head(s)?;
    let mut b = vec![0u8; n];
    s.read_exact(&mut b).map_err(gone)?;
    if status == 0 { Ok(b) } else { Err(refusal(status, &b)) }
}

fn refusal(status: u8, why: &[u8]) -> Fail {
    match status {
        1 => Fail::NotFound,
        2 => Fail::Exists,
        3 => Fail::Full,
        4 => Fail::Denied,
        5 => Fail::Changed,
        7 => Fail::NotEmpty,
        8 => Fail::Locked,
        9 => Fail::Starting,
        // Windows' half sees by the path itself that a card is meant, and handles both alike.
        10 if cfg!(windows) => Fail::NotFound,
        10 => Fail::NoCard,
        _ => Fail::Failed(String::from_utf8_lossy(why).into_owned()),
    }
}

/// A string as the wire has it: its length and its UTF-8.
fn text(t: &str) -> Vec<u8> {
    let mut b = Vec::with_capacity(2 + t.len() + 32);
    b.extend_from_slice(&(t.len() as u16).to_be_bytes());
    b.extend_from_slice(t.as_bytes());
    b
}

/// An answer being read from its front.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Asked<&[u8]> {
        if self.0.len() < n {
            return Err(Fail::Failed("an answer cut short".into()));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> Asked<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Asked<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Asked<u64> {
        self.take(8).map(|b| u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn str(&mut self) -> Asked<String> {
        let n = self.u16()? as usize;
        self.take(n).map(|b| String::from_utf8_lossy(b).into_owned())
    }
    fn entry(&mut self) -> Asked<Entry> {
        let folder = self.take(1)?[0] == 1;
        let size = self.u64()?;
        let time = self.u64()? as i64;
        Ok(Entry { folder, size, time, name: self.str()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_from_its_front_and_never_past_its_end() {
        let mut b = vec![2u8];
        b.extend(5u64.to_be_bytes());
        b.extend(1_700_000_000_123u64.to_be_bytes());
        b.extend(text("é.jpg"));
        assert_eq!(Reader(&b).entry().unwrap(), Entry { name: "é.jpg".into(), folder: false, size: 5, time: 1_700_000_000_123 });
        for cut in 0..b.len() {
            assert!(Reader(&b[..cut]).entry().is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn every_piece_is_handed_out_once_and_one_that_came_back_again() {
        let p = Pieces::of(3 * PIECE as u64 + 1);
        assert_eq!(p.untaken(), 4, "the last one is of one byte");
        assert_eq!((p.take(false), p.take(false)), (Some(0), Some(1)));
        p.put_back(0);
        assert_eq!(p.untaken(), 3);
        assert_eq!((p.take(false), p.take(false), p.take(false), p.take(false)), (Some(0), Some(2), Some(3), None));
        assert!((0..4).all(|i| p.came(i)));
        assert!(!p.wait(), "all are here");
        assert!(!Pieces::of(0).wait());
        assert_eq!(Pieces::of(PIECE as u64).untaken(), 1);
    }

    #[test]
    fn a_piece_that_went_both_ways_counts_once() {
        let p = Pieces::of(4 * PIECE as u64);
        // Two over the Wi-Fi, two over the cable, which is done first and sends the other two as well.
        assert_eq!((p.take(true), p.take(true), p.take(false), p.take(false)), (Some(0), Some(1), Some(2), Some(3)));
        assert_eq!(p.take(true), None, "the slower way takes nothing over");
        assert!(p.came(2) && p.came(3));
        assert_eq!((p.take(false), p.take(false), p.take(false)), (Some(1), Some(0), None));
        assert!(p.came(1) && !p.came(1), "the second of the two");
        // Of the other one the Wi-Fi's is lost, before and after the cable's came.
        p.put_back(0);
        assert!(p.only_waits(), "the cable still has it");
        assert!(p.came(0));
        assert!(!p.wait());
        // Lost on the Wi-Fi alone it is there to take again.
        let p = Pieces::of(PIECE as u64);
        assert_eq!(p.take(true), Some(0));
        p.put_back(0);
        assert!(p.wait());
        assert_eq!((p.take(false), p.take(false)), (Some(0), None));
        // Arrived over the cable, then lost on the Wi-Fi: it stays arrived.
        let p = Pieces::of(PIECE as u64);
        assert_eq!((p.take(true), p.take(false)), (Some(0), Some(0)));
        assert!(p.came(0));
        p.put_back(0);
        assert!(!p.wait());
        assert_eq!(p.untaken(), 0);
    }

    impl Pieces {
        fn only_waits(&self) -> bool {
            let l = lock(&self.left);
            l.next == self.count && l.back.is_empty() && l.slow.is_empty() && l.arrived < self.count
        }
    }

    #[test]
    fn a_refusal_keeps_its_reason() {
        let mut wire: &[u8] = &[3, 0, 0, 0, 4, b'f', b'u', b'l', b'l'];
        assert_eq!(answer(&mut wire), Err(Fail::Full));
        let mut wire: &[u8] = &[6, 0, 0, 0, 2, b'n', b'o'];
        assert_eq!(answer(&mut wire), Err(Fail::Failed("no".into())));
        let mut wire: &[u8] = &[0, 0, 0, 0, 2, b'n'];
        assert!(matches!(answer(&mut wire), Err(Fail::Gone(_))));
        let mut wire: &[u8] = &[0, 0xff, 0, 0, 0];
        assert!(matches!(answer(&mut wire), Err(Fail::Gone(_))), "a length that is no answer's");
    }
}
