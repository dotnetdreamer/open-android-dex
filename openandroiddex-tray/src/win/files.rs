//! A phone as a folder in Explorer (doc/tray-and-files.md).
//!
//! The folder is a real one on this computer whose files are only names until
//! something reads them (cloud.rs). The phone is what is true: a listing comes
//! from it when a folder is opened, it says when something in an open folder
//! changes, and the names here follow. What a person changes here goes the
//! other way: a file pasted in is copied to the phone, a delete, a rename or a
//! move is done there.
//!
//! Four things in here are not how OneDrive, for which Windows made this,
//! behaves, because a phone is not a cloud:
//!
//! - **A drag is a copy.** The folder is on the same disk as the Desktop, so
//!   Explorer *moves* what is dragged between them, where from a phone on a
//!   cable it always copied. A photo dragged to the Desktop would be gone from
//!   the phone. So what is dragged out stays on the phone, and what is dragged
//!   in stays where it was; only Cut and Shift, which say so, move.
//! - **A delete can be taken back.** Explorer's question before it says the
//!   file goes "from your PC". It goes to the phone's "Recently deleted".
//! - **Nothing is kept here.** What was read is let go again a moment after
//!   it is closed, and the whole folder goes when the phone does.
//! - **Nothing is lost here either.** A file still waiting to go to the phone
//!   is never removed, whatever else is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::ahead::Ahead;
use super::cancelled;
use super::cloud::{self, DataAnswer, ListAnswer, Mark, New, NotTaken, Place};
use super::disk::{clear, is_temporary, left_here, link_tree, list_again, meant_as_move, open_to_copy, path_at, read_at, set_time, wide_dir, About};
use super::journal::Journal;
use super::names::{join, name_here, numbered, on_phone, parent, rekey, renamed, same, stays_here, topmost, within};
use super::stream::PIECE;
use super::{last_error, wide_path, Handle};
use crate::log;
use crate::phone::{Asked, Delete, Entry, Fail, Phone, Pieces, Watch};

/// Files going to the phone at once: small ones gain by it, and a large one
/// goes in pieces side by side anyway (`Phone::put`).
const UPLOADS: usize = 6;
/// From this size on a file goes to the phone over its Wi-Fi too, beside the cable.
const BOTH_WAYS: u64 = 16 << 20;
/// How long a phone that went is waited for before a question about it fails.
/// Samsung's restarts its end of adb a few seconds after the cable is plugged in.
const WAIT: Duration = Duration::from_secs(12);
/// How long a phone that went keeps its folder here.
const GRACE: Duration = Duration::from_secs(20);
/// Folders the phone tells about changes in. The server's own limit is 256.
const WATCHED: usize = 200;

/// Windows renames right after it has asked. When nothing was heard of it by then, it did not.
const A_RENAME: Duration = Duration::from_secs(3);
/// What goes back to exactly where it was dragged from within this time is an undone drag (Ctrl+Z).
const PUT_BACK: Duration = Duration::from_secs(600);
/// A new file is looked at once it has been left alone this long.
const SETTLE: Duration = Duration::from_millis(400);
/// Deletes are gathered for this long, so a folder goes as a folder and not as its files.
const DELETES_OVER: Duration = Duration::from_millis(900);
/// A file read here leaves the disk this long after it was closed.
const LET_GO: Duration = Duration::from_secs(5);
/// And when nothing was ever heard of its closing.
const UNHEARD: Duration = Duration::from_secs(600);

/// A file from the phone that takes longer than this is told of. Explorer's own
/// window says "0%" until all of a file is here (register.rs), and a player
/// that was given a film says nothing at all.
const A_MOMENT: Duration = Duration::from_millis(1200);
/// Smaller ones are here before anybody wonders.
const LARGE: u64 = 4 << 20;
/// How soon after one the next is part of the same copy, and told of at once.
const NEXT_ONE: Duration = Duration::from_secs(3);

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the one who opened the folder is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// [`Mount::copying`] has something new.
    Copying,
    /// Files arrived on the phone: how many, since the last time nothing was on its way.
    Copied(usize),
    /// The phone went, and has not come back within [`GRACE`].
    Away,
    /// Something a person should know: one sentence.
    Problem(String),
    /// So many things went to the phone's "Recently deleted" ([`Mount::undo`]).
    Deleted(usize),
}

/// Files on their way, in one direction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lot {
    /// Still to go, the ones going now included.
    pub files_left: usize,
    pub files: usize,
    pub bytes_done: u64,
    pub bytes: u64,
    /// The one going now.
    pub name: String,
}

/// What is being copied, for whoever shows that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copying {
    pub to_phone: Lot,
    /// Only the large files among them, and only once one takes a while: what
    /// it is part of is known to the program that copies, and not here.
    pub from_phone: Lot,
    /// Files that would not go to the phone, and why.
    pub failed: usize,
    pub why: String,
}

/// One large file on its way from the phone.
struct Fetch {
    name: String,
    /// The program that waits for it.
    by: u32,
    bytes: u64,
    done: AtomicU64,
    since: Instant,
    /// The person has stopped it.
    stop: AtomicBool,
    /// It was told of: it takes longer than [`A_MOMENT`].
    told: AtomicBool,
    /// When it was last looked whether the copy was cancelled in Explorer's own window.
    looked: Mutex<Instant>,
}

/// The large files on their way from the phone.
#[derive(Default)]
struct Fetches {
    now: Vec<Arc<Fetch>>,
    /// When the last one that was told of had come.
    told: Option<Instant>,
}

enum Link {
    Up(Arc<Phone>, Arc<Watch>),
    /// Since when.
    Away(Instant),
}

/// Dragged or cut out of the phone's folder to somewhere else on this disk.
struct Out {
    from: String,
    to: String,
    /// Said to be a move: the phone's own goes.
    moves: bool,
    /// When to look whether it is done, and when to stop looking.
    due: Instant,
    until: Instant,
}

/// A rename here that the phone was asked for first.
struct Rename {
    from: String,
    to: String,
    /// The phone did it already. When Windows then does not, it is taken back there.
    there: bool,
    /// Another file or folder here gives way to it.
    over: bool,
    due: Instant,
}

/// A file here on its way to the phone. It stays open, so that nobody writes to
/// it meanwhile. But Windows neither renames nor moves a folder with an open
/// file in it, and people name a folder while what they put into it is still
/// going: for that moment the file is closed (`make_way`), and then opened
/// again where it is by then. A film goes on where it was.
struct Going {
    /// Its path here. It changes with the name of a folder it is in.
    path: Mutex<String>,
    open: RwLock<Option<Handle>>,
    /// Its size and its time when it was opened first.
    was: OnceLock<(u64, i64)>,
}

impl Going {
    fn path(&self) -> String {
        lock(&self.path).clone()
    }

    /// Closes it. Whoever reads from it this moment is waited for.
    fn close(&self) {
        *self.open.write().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// A folder listed here.
struct Open {
    here: String,
    /// Its path on the phone.
    there: String,
    /// `false` while Windows still waits for its names: then they are not here to compare.
    listed: bool,
    /// The files it shows, each as one number ([`shown_as`]). A person who puts
    /// another file over one of these saw it, and was asked by Explorer; one
    /// that came to the phone meanwhile they did not see, and it is kept.
    shown: HashSet<u64>,
    /// What went to it from here since the phone was last asked what it has:
    /// an answer from before that says nothing of these.
    came: HashSet<String>,
    /// The phone does not have it any more, and something in it is still to go
    /// there: it was deleted, or its memory card was taken out.
    gone: bool,
}

/// A file as a folder shows it: its name, its size and its time in 8 bytes,
/// which a folder of ten thousand photos has room for.
fn shown_as(name: &str, m: Mark) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (name.to_lowercase(), m.size, m.time).hash(&mut h);
    h.finish()
}

/// One drag as one number: what lies on the phone, what lies elsewhere on this
/// disk, and which way it went.
fn a_drag(to_phone: bool, phone: &str, here: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (to_phone, phone.to_lowercase(), here.to_lowercase()).hash(&mut h);
    h.finish()
}

fn mark(e: &Entry) -> Mark {
    Mark { size: e.size, time: e.time }
}

/// Everything waiting to be done, each with the time it is due.
#[derive(Default)]
struct Work {
    /// Paths here that something happened to.
    looks: HashMap<String, Instant>,
    /// Folders to compare with the phone's.
    compare: HashMap<String, Instant>,
    /// Files whose bytes can leave this disk, and how often that was tried.
    let_go: HashMap<String, (Instant, u8)>,
    /// Deleted here.
    deleted: HashSet<String>,
    last_deleted: Option<Instant>,
    outs: Vec<Out>,
    /// What came from elsewhere on this disk and is seen to, each for a moment: Windows 11 tells of it, and the disk's list too.
    arrived: HashMap<String, Instant>,
    /// What was decided last for something that left a folder for another on this disk (`said_to_move`).
    said_move: Option<(Instant, String, bool)>,
    /// What was dragged lately and stayed where it was as well, each drag as one number ([`a_drag`]).
    dragged: HashMap<u64, Instant>,
    /// How many files of the drags to the phone stayed here, and how many things
    /// left the phone's folder, dragged and moved: for one line in the log each.
    stayed: usize,
    off: (usize, usize),
    /// The folders that has been put back in, and when their windows are told (`stay_where_it_was`).
    put_back_in: HashSet<PathBuf>,
    show_again: Option<Instant>,
    renames: Vec<Rename>,
    /// How many renames there have been, for one that looks away for a moment.
    renamed: u64,
    uploads: VecDeque<String>,
    /// Being uploaded now.
    going: Vec<Arc<Going>>,
    /// What Windows is renaming or moving right now, and for how long at most
    /// that is believed: no file in it is opened here meanwhile (`make_way`).
    aside: Vec<(String, Instant)>,
    /// Uploads that failed, tried again now and then, and with the next that works.
    failed: HashMap<String, String>,
    /// Stopped by the person and not on the phone: into the Recycle Bin when the last copy has ended.
    unwanted: Vec<String>,
    retry: Option<Instant>,
    /// The last thing a person was told went wrong. A retry that fails the same way says nothing new.
    said: String,
    workers: usize,
    copying: Copying,
    /// What the last deletes put in the phone's trash: where it is, and where it was.
    undo: Vec<(String, String)>,
}

impl Work {
    /// What was to be done with `from`, and with everything in it, is to be done with `to`.
    fn follow(&mut self, from: &str, to: &str) {
        fn keys<V>(m: &mut HashMap<String, V>, from: &str, to: &str) {
            let moved: Vec<String> = m.keys().filter(|k| within(k, from)).cloned().collect();
            for k in moved {
                if let (Some(v), Some(now)) = (m.remove(&k), renamed(&k, from, to)) {
                    m.insert(now, v);
                }
            }
        }
        keys(&mut self.looks, from, to);
        keys(&mut self.compare, from, to);
        keys(&mut self.let_go, from, to);
        keys(&mut self.failed, from, to);
        for p in self.uploads.iter_mut() {
            if let Some(now) = renamed(p, from, to) {
                *p = now;
            }
        }
        for g in &self.going {
            let mut p = lock(&g.path);
            if let Some(now) = renamed(&p, from, to) {
                *p = now;
            }
        }
        self.done_moving(from);
    }

    fn remember(&mut self, drag: u64) {
        self.dragged.retain(|_, when| when.elapsed() < PUT_BACK);
        self.dragged.insert(drag, Instant::now());
    }

    /// Whether this undoes a drag of a moment ago (Ctrl+Z): Explorer noted a
    /// move, and moves it to where it was. It is there already, so nothing
    /// stays behind this time.
    fn is_put_back(&mut self, drag: u64) -> bool {
        self.dragged.remove(&drag).is_some_and(|when| when.elapsed() < PUT_BACK)
    }

    /// Whether the file at `path` is, or is in, what Windows is renaming or moving right now.
    fn on_the_move(&self, path: &str) -> bool {
        let now = Instant::now();
        self.aside.iter().any(|(p, until)| *until > now && within(path, p))
    }

    fn done_moving(&mut self, what: &str) {
        self.aside.retain(|(p, _)| !same(p, what));
    }
}

pub struct Mount {
    me: Weak<Mount>,
    /// The phone's own serial number, the same over the cable and over Wi-Fi.
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    /// Where the phone is now: its adb serial, when it is connected at all.
    find: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// Another way to it than that one, for what is large: its Wi-Fi beside the cable.
    beside: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
    dex: PathBuf,
    tell: Box<dyn Fn(News) + Send + Sync>,
    link: Mutex<Link>,
    linked: Condvar,
    /// Names Windows cannot have, by the path they got here (lower case): the phone's own.
    odd: Mutex<HashMap<String, String>>,
    /// Folders listed here, the one listed longest ago first.
    open: Mutex<VecDeque<Open>>,
    work: Mutex<Work>,
    /// Held while names here are made to follow the phone: no rename begins in the middle of that.
    still: Mutex<()>,
    wake: Condvar,
    closing: AtomicBool,
    /// Stops the copy going on now.
    stop: AtomicBool,
    fetches: Mutex<Fetches>,
    pub ahead: Ahead,
    dir: Handle,
    /// Where Windows 10 says what was moved here from elsewhere on this disk (`arrivals`).
    journal: Mutex<Option<Journal>>,
    /// Windows tells of that by itself.
    told: AtomicBool,
    connection: Mutex<Option<cloud::Connection>>,
}

/// What a folder is opened with.
pub struct Opening {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub dex: PathBuf,
    pub find: Box<dyn Fn() -> Option<String> + Send + Sync>,
    pub beside: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
    pub tell: Box<dyn Fn(News) + Send + Sync>,
}

impl Mount {
    /// The folder at `root`, which Explorer knows of already (shell.rs), is
    /// the phone's from now on. The phone itself is still on its way: what is
    /// asked before it is there waits for it.
    pub fn start(o: Opening) -> Result<Arc<Mount>, String> {
        // SAFETY: the path ends with a 0.
        let dir = unsafe {
            CreateFileW(
                wide_path(&o.root).as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        let dir = Handle::new(dir).ok_or_else(|| format!("{}: error {}", o.root.display(), last_error()))?;
        let journal = Journal::from_now(&o.root);
        let mount = Arc::new_cyclic(|me| Mount {
            me: me.clone(),
            id: o.id,
            name: o.name,
            root: o.root,
            find: o.find,
            beside: o.beside,
            dex: o.dex,
            tell: o.tell,
            link: Mutex::new(Link::Away(Instant::now())),
            linked: Condvar::new(),
            odd: Mutex::default(),
            open: Mutex::default(),
            work: Mutex::default(),
            still: Mutex::default(),
            wake: Condvar::new(),
            closing: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            fetches: Mutex::default(),
            ahead: Ahead::default(),
            dir,
            journal: Mutex::new(journal),
            told: AtomicBool::new(false),
            connection: Mutex::new(None),
        });
        // Files left here by a run that ended before they had gone to the phone.
        let left = left_here(&mount.root, "");
        *lock(&mount.connection) = Some(cloud::connect(&mount.root, mount.clone())?);
        for (name, run) in [("files-here", Mount::hear_here as fn(&Mount)), ("files-phone", Mount::hear_phone), ("files-work", Mount::work)] {
            let m = mount.clone();
            std::thread::Builder::new().name(name.into()).spawn(move || run(&m)).map_err(|e| e.to_string())?;
        }
        if !left.is_empty() {
            log!("files: {} file(s) still to go to {}", left.len(), mount.name);
            // The folders they are in have a listing already, an old one.
            for folder in left.iter().map(|p| parent(p).to_string()).chain([String::new()]).collect::<HashSet<_>>() {
                mount.opened(&folder, true, HashSet::new());
                mount.compare_in(folder, Duration::from_millis(500));
            }
            left.into_iter().for_each(|p| mount.look_soon(p));
        }
        Ok(mount)
    }

    /// Lets the folder go: every name in it that stands for a file on the
    /// phone is removed here, and only here. Answers how many files were left
    /// because the phone does not have them.
    pub fn stop(&self) -> usize {
        self.closing.store(true, Ordering::Release);
        self.stop.store(true, Ordering::Release);
        // SAFETY: the handle is ours and still open.
        unsafe { CancelIoEx(self.dir.0, null()) };
        if let Link::Up(phone, watch) = &*lock(&self.link) {
            watch.stop();
            phone.close();
        }
        self.linked.notify_all();
        self.wake.notify_all();
        self.ahead.stop();
        // While still connected: nobody else can put anything back meanwhile.
        let left = clear(&self.root);
        // Taken out first: its drop waits for the questions still running, and they lock things here.
        let connection = lock(&self.connection).take();
        drop(connection);
        left
    }

    pub fn closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    pub fn copying(&self) -> Copying {
        let mut c = lock(&self.work).copying.clone();
        for f in lock(&self.fetches).now.iter().filter(|f| f.told.load(Ordering::Relaxed)) {
            let from = &mut c.from_phone;
            from.files += 1;
            from.files_left += 1;
            from.name.clone_from(&f.name);
            from.bytes += f.bytes;
            from.bytes_done += f.done.load(Ordering::Relaxed);
        }
        c
    }

    /// Whether anything here is still to go to the phone.
    pub fn is_busy(&self) -> bool {
        let w = lock(&self.work);
        !w.uploads.is_empty() || !w.going.is_empty() || !w.looks.is_empty() || !w.failed.is_empty()
    }

    /// Whether files are on their way at this moment, one way or the other.
    /// None are while the phone is away: that may be for hours, and what it did
    /// not get stays in the folder for the next time.
    pub fn is_moving(&self) -> bool {
        if self.phone_now().is_none() {
            return false;
        }
        let w = lock(&self.work);
        let going = !w.uploads.is_empty() || !w.going.is_empty();
        drop(w);
        going || !lock(&self.fetches).now.is_empty() || self.ahead.goes_on()
    }

    /// What is on its way, for the log.
    pub fn what_moves(&self) -> String {
        let (waiting, going) = {
            let w = lock(&self.work);
            (w.uploads.len(), w.going.len())
        };
        let coming = lock(&self.fetches).now.len();
        format!("{waiting} waiting, {going} going, {coming} coming, reading ahead: {}", self.ahead.goes_on())
    }

    /// Whether something was just put in here, and nobody has looked yet what it is.
    pub fn is_looking(&self) -> bool {
        self.phone_now().is_some() && !lock(&self.work).looks.is_empty()
    }

    pub fn phone_now(&self) -> Option<Arc<Phone>> {
        match &*lock(&self.link) {
            Link::Up(p, _) => Some(p.clone()),
            Link::Away(_) => None,
        }
    }

    // ── asking the phone ─────────────────────────────────────────────────────

    /// The phone, waited for until `until` when it is away.
    fn phone(&self, until: Instant) -> Asked<Arc<Phone>> {
        let mut link = lock(&self.link);
        loop {
            if self.closing() {
                return Err(Fail::Stopped);
            }
            match &*link {
                Link::Up(p, _) => return Ok(p.clone()),
                Link::Away(since) => {
                    // Counted from when it went: the hundredth question about
                    // a phone that is not coming back does not wait again.
                    let left = until.min(*since + WAIT).saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(Fail::Gone("not connected".into()));
                    }
                    link = self.linked.wait_timeout(link, left).unwrap_or_else(PoisonError::into_inner).0;
                }
            }
        }
    }

    /// Asks the phone, and asks again when it went in the middle and is back in time.
    fn ask<T>(&self, mut f: impl FnMut(&Phone) -> Asked<T>) -> Asked<T> {
        let until = Instant::now() + WAIT;
        loop {
            let phone = self.phone(until)?;
            match f(&phone) {
                Err(Fail::Gone(why)) => {
                    self.lost(&phone, &why);
                    if Instant::now() >= until {
                        return Err(Fail::Gone(why));
                    }
                }
                Err(Fail::Starting) if Instant::now() < until => std::thread::sleep(Duration::from_secs(1)),
                r => return r,
            }
        }
    }

    /// The phone is on the cable again: files go several times as fast there
    /// as over Wi-Fi. Not in the middle of a copy.
    pub fn use_the_cable(&self, serial: &str) {
        let Some(phone) = self.phone_now() else { return };
        if phone.serial() != serial && !self.is_busy() {
            self.lost(&phone, "to go on over the cable");
        }
    }

    fn lost(&self, phone: &Arc<Phone>, why: &str) {
        let mut link = lock(&self.link);
        if let Link::Up(p, w) = &*link {
            if Arc::ptr_eq(p, phone) {
                if !self.closing() {
                    log!("files: {} went ({why})", self.name);
                }
                w.stop();
                p.close();
                *link = Link::Away(Instant::now());
            }
        }
    }

    /// A path here as the phone has it.
    fn there(&self, here: &str) -> String {
        on_phone(here, &lock(&self.odd))
    }

    pub fn full(&self, here: &str) -> PathBuf {
        if here.is_empty() { self.root.clone() } else { self.root.join(here) }
    }

    // ── the phone's changes ──────────────────────────────────────────────────

    /// Hears of changes on the phone, and brings the phone back when it went.
    fn hear_phone(&self) {
        loop {
            let up = match &*lock(&self.link) {
                Link::Up(p, w) => Some((p.clone(), w.clone())),
                Link::Away(_) => None,
            };
            if let Some((phone, watch)) = up {
                while let Ok(folder) = watch.next() {
                    self.changed_there(&folder);
                }
                self.lost(&phone, "its connection ended");
            }
            if self.closing() || !self.bring_back() {
                return;
            }
        }
    }

    fn changed_there(&self, folder: &str) {
        let here = lock(&self.open).iter().find(|o| o.there == folder).map(|o| o.here.clone());
        if let Some(here) = here {
            // A camera, or our own copies, change a folder many times over: once in a while is enough then.
            let busy = !lock(&self.work).going.is_empty();
            self.compare_in(here, if busy { Duration::from_secs(3) } else { Duration::from_millis(300) });
        }
    }

    /// Waits for the phone. `false` when the folder was let go meanwhile.
    fn bring_back(&self) -> bool {
        let since = Instant::now();
        let mut told = false;
        loop {
            if self.closing() {
                return false;
            }
            if let Some(serial) = (self.find)() {
                let name = self.name.clone();
                let back = Phone::open(&serial, &self.dex, move |line| log!("{name}: {line}"))
                    .and_then(|p| Ok((p.watch().map_err(|e| e.to_string())?, p)));
                match back {
                    Ok((watch, phone)) => {
                        log!("files: {} is there after {:.1} s, as {serial}", self.name, since.elapsed().as_secs_f32());
                        let folders: Vec<String> = {
                            let open = lock(&self.open);
                            open.iter().for_each(|o| drop(watch.add(&o.there)));
                            open.iter().map(|o| o.here.clone()).collect()
                        };
                        super::shell::tell_thumbs(&self.id, &self.root, &serial, phone.socket());
                        *lock(&self.link) = Link::Up(phone, Arc::new(watch));
                        self.linked.notify_all();
                        folders.into_iter().for_each(|f| self.compare_in(f, Duration::ZERO));
                        {
                            let mut w = lock(&self.work);
                            w.retry = Some(Instant::now());
                            w.said.clear();
                        }
                        // Folders made here while it was away, and whatever else it does not have.
                        self.look_everywhere();
                        self.wake.notify_all();
                        (self.tell)(News::Copying);
                        return true;
                    }
                    Err(e) => log!("files: {} not back yet: {e}", self.name),
                }
            }
            if !told && since.elapsed() >= GRACE {
                told = true;
                (self.tell)(News::Away);
            }
            std::thread::sleep(Duration::from_millis(if told { 2500 } else { 700 }));
        }
    }

    /// Remembers a folder as listed here, and has the phone tell of changes in it.
    fn opened(&self, here: &str, listed: bool, mut shown: HashSet<u64>) {
        let there = self.there(here);
        let mut open = lock(&self.open);
        if let Some(before) = open.iter().position(|o| same(&o.here, here)).and_then(|i| open.remove(i)) {
            shown.extend(before.shown);
        }
        open.push_back(Open { here: here.to_string(), there: there.clone(), listed, shown, came: HashSet::new(), gone: false });
        let oldest = if open.len() > WATCHED { open.pop_front() } else { None };
        drop(open);
        if let Link::Up(_, w) = &*lock(&self.link) {
            let _ = w.add(&there);
        }
        // One no longer told about is asked for again when it is next opened.
        if let Some(o) = oldest {
            let _ = cloud::ask_again(&self.full(&o.here));
        }
    }

    /// Remembers that the file at `path` is shown here as the phone has it.
    fn now_shows(&self, path: &str, m: Mark) {
        let name = path.rsplit('\\').next().unwrap_or(path);
        if let Some(o) = lock(&self.open).iter_mut().find(|o| same(&o.here, parent(path))) {
            o.shown.insert(shown_as(name, m));
        }
    }

    /// Remembers that the phone has `path` from now on, by a copy from here.
    /// Said before it is marked as the phone's here (`compare`).
    fn came(&self, path: &str) {
        let name = path.rsplit('\\').next().unwrap_or(path);
        if let Some(o) = lock(&self.open).iter_mut().find(|o| same(&o.here, parent(path))) {
            o.came.insert(name.to_lowercase());
        }
    }

    /// Whether the phone's file at `path` is the one that was seen here.
    fn was_shown(&self, path: &str, e: &Entry) -> bool {
        let name = path.rsplit('\\').next().unwrap_or(path);
        let as_seen = shown_as(name, mark(e));
        lock(&self.open).iter().any(|o| same(&o.here, parent(path)) && o.shown.contains(&as_seen))
            // Changed here in place: Windows still has which one it was.
            || cloud::stands_for(&self.full(path)).is_some_and(|(m, _)| m == mark(e))
    }

    /// What the phone lists, as names here. The ones Windows cannot have get
    /// another, and the phone's own is remembered.
    fn names(&self, folder: &str, entries: Vec<Entry>) -> Vec<New> {
        let mut odd = lock(&self.odd);
        let mut seen = HashSet::with_capacity(entries.len());
        entries
            .into_iter()
            .filter_map(|e| {
                let name = name_here(&e.name).into_owned();
                if !seen.insert(name.to_lowercase()) {
                    log!("files: two names in a folder that are one to Windows: the second is left out");
                    return None;
                }
                let key = join(folder, &name).to_lowercase();
                if name != e.name {
                    odd.insert(key, e.name.clone());
                } else {
                    odd.remove(&key);
                }
                Some(New { hidden: name.starts_with('.'), name, folder: e.folder, mark: mark(&e) })
            })
            .collect()
    }

    /// Makes a folder here say what the phone's says.
    fn compare(&self, folder: &str) {
        // In the middle of a rename the two differ, and neither is wrong.
        let later = || self.compare_in(folder.to_string(), Duration::from_millis(400));
        let renamed = {
            let w = lock(&self.work);
            if w.renames.iter().any(|r| within(folder, parent(&r.from)) || within(folder, parent(&r.to))) {
                drop(w);
                return later();
            }
            w.renamed
        };
        if let Some(o) = lock(&self.open).iter_mut().find(|o| same(&o.here, folder)) {
            if !o.listed {
                return;
            }
            o.came.clear();
        }
        let dir = self.full(folder);
        let listing = self.ask(|p| p.list(&self.there(folder)));
        let _still = lock(&self.still);
        if lock(&self.work).renamed != renamed {
            // Renamed while the phone was asked: what it said may be of another folder.
            return later();
        }
        let entries = match listing {
            Ok(e) => e,
            Err(Fail::NotFound) => {
                // Deleted or renamed there. Its parent hears of it too, and shows what it is now.
                if !folder.is_empty() {
                    self.gone_there(folder);
                }
                return;
            }
            Err(e) => {
                log!("files: could not look at a folder again: {e}");
                // One that is still open is looked at once more; one just renamed is not.
                if lock(&self.open).iter().any(|o| same(&o.here, folder)) {
                    // The phone tells of it too when somebody unlocks it.
                    let wait = if e == Fail::Locked { 60 } else { 5 };
                    self.compare_in(folder.to_string(), Duration::from_secs(wait));
                }
                return;
            }
        };
        self.is_there_again(folder);
        let mut there: HashMap<String, New> = self.names(folder, entries).into_iter().map(|n| (n.name.to_lowercase(), n)).collect();
        let Some(here) = cloud::list_here(&dir) else { return };
        let came = lock(&self.open).iter_mut().find(|o| same(&o.here, folder)).map(|o| std::mem::take(&mut o.came)).unwrap_or_default();
        let mut too_early = false;
        let mut changed = 0;
        // The files shown from now on, and those of the phone's that are hidden by one still to go there.
        let mut shown = HashSet::with_capacity(there.len());
        let mut covered = Vec::new();
        for h in here {
            let path = join(folder, &h.name);
            let full = dir.join(&h.name);
            match there.remove(&h.name.to_lowercase()) {
                Some(n) if n.folder == h.folder() => {
                    let mut full = full;
                    if n.name != h.name && h.in_step() {
                        // Only its case changed there, and Windows shows what it has.
                        let now = dir.join(&n.name);
                        if std::fs::rename(wide_dir(&full), wide_dir(&now)).is_ok() {
                            let _ = cloud::set_in_step(&now, true);
                            full = now;
                            changed += 1;
                        }
                    }
                    if h.folder() {
                        continue;
                    }
                    let as_shown = shown_as(&n.name, n.mark);
                    if !h.in_step() {
                        covered.push(as_shown);
                        continue;
                    }
                    if (h.size, h.time) == (n.mark.size, n.mark.time) {
                        shown.insert(as_shown);
                        continue;
                    }
                    match cloud::renew(&full, n.mark, n.hidden) {
                        Ok(()) => {
                            shown.insert(as_shown);
                            changed += 1;
                        }
                        // Open in a program right now: looked at again once it is closed.
                        Err(_) => self.compare_in(folder.to_string(), Duration::from_secs(10)),
                    }
                }
                // It got there after the phone had answered.
                None if came.contains(&h.name.to_lowercase()) => too_early = true,
                other => {
                    // Not on the phone (or a folder where a file was): what
                    // only stood for the phone's goes, what is still to be
                    // copied there stays.
                    if h.in_step() && !self.is_waiting(&path) {
                        if h.folder() {
                            self.gone_there(&path);
                        } else {
                            let _ = std::fs::remove_file(wide_dir(&full));
                        }
                        changed += 1;
                        if let Some(n) = other {
                            there.insert(h.name.to_lowercase(), n);
                        }
                    }
                }
            }
        }
        // Deleted here a moment ago and not on the phone yet: not to be made again.
        let new: Vec<New> = there.into_values().filter(|n| !self.is_waiting(&join(folder, &n.name))).collect();
        if !new.is_empty() {
            match cloud::create(&dir, &new) {
                Ok(()) => shown.extend(new.iter().filter(|n| !n.folder).map(|n| shown_as(&n.name, n.mark))),
                Err(e) => {
                    log!("files: could not show {} new name(s): {e}", new.len());
                    self.compare_in(folder.to_string(), Duration::from_secs(2));
                }
            }
        }
        if let Some(o) = lock(&self.open).iter_mut().find(|o| same(&o.here, folder)) {
            // A covered one that was seen before it was covered stays seen.
            shown.extend(covered.into_iter().filter(|c| o.shown.contains(c)));
            o.shown = shown;
        }
        if changed + new.len() > 0 {
            log!("files: a folder followed the phone: {} new, {changed} changed or gone", new.len());
        }
        if too_early {
            later();
        }
        // The phone may have those in it again too.
        let gone: Vec<String> = lock(&self.open).iter().filter(|o| o.gone && within(&o.here, folder)).map(|o| o.here.clone()).collect();
        gone.into_iter().for_each(|f| self.compare_in(f, Duration::ZERO));
    }

    /// The phone does not have `folder` any more: what only stood for the
    /// phone's goes from here. What is still to be copied there stays, and the
    /// folders it is in with it.
    fn gone_there(&self, folder: &str) {
        let dir = self.full(folder);
        clear(&dir);
        let _ = std::fs::remove_dir(wide_dir(&dir));
        let mut open = lock(&self.open);
        open.retain(|o| !within(&o.here, folder) || cloud::look(&self.full(&o.here)).is_some());
        open.iter_mut().filter(|o| within(&o.here, folder)).for_each(|o| o.gone = true);
    }

    /// The phone has `folder`. When it had not a moment ago, like one of a
    /// memory card that is back, what waited for it goes now, and the phone is
    /// to tell of changes in it once more.
    fn is_there_again(&self, folder: &str) {
        let there = match lock(&self.open).iter_mut().find(|o| o.gone && same(&o.here, folder)) {
            Some(o) => {
                o.gone = false;
                o.there.clone()
            }
            None => return,
        };
        if let Link::Up(_, watch) = &*lock(&self.link) {
            let _ = watch.add(&there);
        }
        {
            let mut w = lock(&self.work);
            w.retry = Some(Instant::now());
            w.said.clear();
        }
        self.look_in(folder);
    }

    /// Deleted or moved away here, with the phone still to hear of it.
    fn is_waiting(&self, path: &str) -> bool {
        let w = lock(&self.work);
        w.deleted.iter().any(|d| within(path, d)) || w.outs.iter().any(|o| o.moves && within(path, &o.from))
    }

    // ── this computer's changes ──────────────────────────────────────────────

    /// Hears of everything that changes in the folder here, and has it looked at.
    fn hear_here(&self) {
        // Numbers rather than bytes: the records in it start on multiples of 4.
        let mut buf = vec![0u32; 16 * 1024];
        loop {
            let mut n = 0u32;
            // SAFETY: the buffer and the overlapped live until the result is in, waited for right here.
            let ok = unsafe {
                let mut o: OVERLAPPED = std::mem::zeroed();
                let began = ReadDirectoryChangesW(
                    self.dir.0,
                    buf.as_mut_ptr() as *mut _,
                    (buf.len() * 4) as u32,
                    1,
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE,
                    null_mut(),
                    &mut o,
                    None,
                );
                began != 0 && GetOverlappedResult(self.dir.0, &o, &mut n, 1) != 0
            };
            if self.closing() {
                return;
            }
            if !ok {
                log!("files: no longer told of changes here: error {}", last_error());
                std::thread::sleep(Duration::from_secs(1));
                self.look_everywhere();
                continue;
            }
            if n == 0 {
                // Too much at once for the buffer: everything is looked at instead.
                self.arrivals();
                self.look_everywhere();
                continue;
            }
            let mut at = 0usize;
            let (mut names, mut new) = (Vec::new(), false);
            loop {
                // SAFETY: Windows filled `n` bytes with records, each saying where the next one is.
                let (next, action, name) = unsafe {
                    let r = (buf.as_ptr() as *const u8).add(at) as *const FILE_NOTIFY_INFORMATION;
                    let name = std::slice::from_raw_parts((&raw const (*r).FileName) as *const u16, (*r).FileNameLength as usize / 2);
                    ((*r).NextEntryOffset as usize, (*r).Action, String::from_utf16_lossy(name))
                };
                if !matches!(action, FILE_ACTION_REMOVED | FILE_ACTION_RENAMED_OLD_NAME) {
                    names.push(name);
                    new |= action == FILE_ACTION_ADDED;
                }
                if next == 0 {
                    break;
                }
                at += next;
            }
            // First of all: what was dragged in is put back where it was while it is a file like any other.
            if new {
                self.arrivals();
            }
            names.into_iter().for_each(|n| self.look_soon(n));
        }
    }

    /// What came into the folder from elsewhere on this disk since this was
    /// asked last. Windows 11 tells of it by itself (`moved`), Windows 10 does not.
    fn arrivals(&self) {
        if self.told.load(Ordering::Relaxed) {
            return;
        }
        let root = self.root.to_string_lossy();
        // The folders things went to, and whether they are the phone's: most are any other program's business.
        let mut ours: HashMap<u64, bool> = HashMap::new();
        let mut came = Vec::new();
        if let Some(j) = lock(&self.journal).as_mut() {
            for m in j.moves() {
                let path = |number| j.open(number).and_then(|h| path_at(&h));
                if !*ours.entry(m.to).or_insert_with(|| path(m.to).is_some_and(|p| within(&p, &root))) {
                    continue;
                }
                // From one folder of the phone's to another Windows 10 tells too.
                let (Some(from), Some(now)) = (path(m.from).filter(|p| !within(p, &root)), path(m.what)) else { continue };
                if let (Some(here), Some(from), Some((_, name))) = (now.get(root.len() + 1..), from.get(2..), now.rsplit_once('\\')) {
                    came.push((format!("{}\\{name}", from.trim_end_matches('\\')), here.to_string()));
                }
            }
        }
        came.iter().for_each(|(a, b)| self.arrived(a, b));
    }

    fn look_soon(&self, path: String) {
        lock(&self.work).looks.insert(path, Instant::now() + SETTLE);
        self.wake.notify_one();
    }

    fn compare_in(&self, folder: String, wait: Duration) {
        let at = Instant::now() + wait;
        lock(&self.work).compare.entry(folder).and_modify(|t| *t = (*t).min(at)).or_insert(at);
        self.wake.notify_one();
    }

    fn look_everywhere(&self) {
        let folders: Vec<String> = lock(&self.open).iter().map(|o| o.here.clone()).collect();
        folders.iter().for_each(|f| self.look_in(f));
    }

    /// Everything in a folder here that is still to go to the phone.
    fn look_in(&self, folder: &str) {
        for e in cloud::list_here(&self.full(folder)).unwrap_or_default() {
            if !e.in_step() {
                self.look_soon(join(folder, &e.name));
            }
        }
    }

    /// One thread does what is due, one thing after the other. With nothing due it sleeps until woken.
    fn work(&self) {
        enum Job {
            Look(String),
            Compare(String),
            LetGo(String, u8),
            Delete(Vec<String>),
            Out(Out),
            NotRenamed(Rename),
            Show(HashSet<PathBuf>),
            Retry,
        }
        let due = |m: &HashMap<String, Instant>| m.iter().min_by_key(|(_, t)| **t).map(|(p, t)| (*t, p.clone()));
        loop {
            let job = {
                let mut w = lock(&self.work);
                loop {
                    if self.closing() {
                        return;
                    }
                    let now = Instant::now();
                    let mut next: Option<Instant> = None;
                    let mut soon = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
                    if let Some(t) = w.last_deleted.map(|t| t + DELETES_OVER) {
                        if t <= now {
                            w.last_deleted = None;
                            break Job::Delete(w.deleted.iter().cloned().collect());
                        }
                        soon(t);
                    }
                    if let Some((t, p)) = due(&w.looks) {
                        if t <= now {
                            w.looks.remove(&p);
                            break Job::Look(p);
                        }
                        soon(t);
                    }
                    if let Some(i) = w.outs.iter().position(|o| o.due <= now) {
                        break Job::Out(w.outs.remove(i));
                    }
                    if let Some(t) = w.outs.iter().map(|o| o.due).min() {
                        soon(t);
                    }
                    if let Some(i) = w.renames.iter().position(|r| r.due <= now) {
                        break Job::NotRenamed(w.renames.remove(i));
                    }
                    if let Some(t) = w.renames.iter().map(|r| r.due).min() {
                        soon(t);
                    }
                    if let Some(t) = w.show_again {
                        if t <= now {
                            w.show_again = None;
                            break Job::Show(std::mem::take(&mut w.put_back_in));
                        }
                        soon(t);
                    }
                    if let Some((t, p)) = due(&w.compare) {
                        if t <= now {
                            w.compare.remove(&p);
                            break Job::Compare(p);
                        }
                        soon(t);
                    }
                    if let Some((t, p, n)) = w.let_go.iter().min_by_key(|(_, (t, _))| *t).map(|(p, (t, n))| (*t, p.clone(), *n)) {
                        if t <= now {
                            w.let_go.remove(&p);
                            break Job::LetGo(p, n);
                        }
                        soon(t);
                    }
                    if let Some(t) = w.retry {
                        if t <= now {
                            w.retry = None;
                            break Job::Retry;
                        }
                        soon(t);
                    }
                    w = match next {
                        Some(t) => self.wake.wait_timeout(w, t - now).unwrap_or_else(PoisonError::into_inner).0,
                        None => self.wake.wait(w).unwrap_or_else(PoisonError::into_inner),
                    };
                }
            };
            match job {
                Job::Look(p) => self.look_at(&p),
                Job::Compare(p) => self.compare(&p),
                Job::LetGo(p, tries) => self.let_go(p, tries),
                Job::Delete(all) => self.delete_there(all),
                Job::Out(o) => self.left(o),
                Job::NotRenamed(r) => self.not_renamed(r),
                Job::Show(folders) => folders.iter().for_each(|f| list_again(f)),
                Job::Retry => {
                    let mut w = lock(&self.work);
                    let again: Vec<String> = w.failed.drain().map(|(p, _)| p).collect();
                    w.copying.failed = 0;
                    w.uploads.extend(again);
                    drop(w);
                    self.start_uploads();
                }
            }
        }
    }

    /// Something happened to `path` here: is there anything the phone does not have?
    fn look_at(&self, path: &str) {
        let full = self.full(path);
        let Some(h) = cloud::look(&full) else { return };
        if h.in_step() || path.is_empty() {
            return;
        }
        if stays_here(&h.name) {
            cloud::leave_out(&full);
            return;
        }
        // The folder it is in comes first, though Windows may tell of the two
        // the other way round: only about a folder that is taken over does it
        // ask before it is renamed or moved (`make_way`).
        let into = parent(path);
        if !into.is_empty() && cloud::look(&self.full(into)).is_some_and(|f| !f.of_phone()) {
            self.look_at(into);
        }
        if h.folder() {
            if h.of_phone() {
                // Renamed or moved: for Windows that is a change still to go.
                let _ = cloud::set_in_step(&full, true);
            } else {
                self.new_folder(path, &full, &h);
            }
            return;
        }
        // The same goes for a file, but one could have been written to as well.
        let as_it_was = || cloud::stands_for(&full).filter(|(m, written)| !written && (m.size, m.time) == (h.size, h.time)).map(|(m, _)| m);
        if let Some(m) = as_it_was() {
            let _ = cloud::set_in_step(&full, true);
            if as_it_was().is_some() {
                self.now_shows(path, m);
                return;
            }
            let _ = cloud::set_in_step(&full, false);
        }
        let mut w = lock(&self.work);
        if w.going.iter().any(|g| same(&lock(&g.path), path)) || w.uploads.iter().any(|u| u == path) {
            return;
        }
        w.failed.remove(path);
        if w.uploads.is_empty() && w.going.is_empty() {
            w.copying = Copying { failed: w.failed.len(), ..Default::default() };
            self.stop.store(false, Ordering::Release);
        }
        w.copying.to_phone.files += 1;
        w.copying.to_phone.files_left += 1;
        w.copying.to_phone.bytes += h.size;
        w.said.clear();
        w.uploads.push_back(path.to_string());
        drop(w);
        self.start_uploads();
        (self.tell)(News::Copying);
    }

    fn new_folder(&self, path: &str, full: &Path, h: &cloud::Here) {
        let there = self.there(path);
        let made = self.ask(|p| match p.mkdir(&there) {
            // The folder it is in may be new too, and only on its way.
            Err(Fail::NotFound) => make_parents(p, &there).and_then(|()| p.mkdir(&there)),
            r => r,
        });
        match &made {
            Ok(()) | Err(Fail::Exists) => {}
            Err(Fail::Gone(_)) => {
                // Looked at again when the phone is back (`bring_back`). The time
                // here only keeps the folder from being let go before that.
                lock(&self.work).looks.insert(path.to_string(), Instant::now() + Duration::from_secs(60));
                self.plain_problem(self.later());
                return;
            }
            // Its memory card is out: the same, once a minute.
            Err(Fail::NotFound) if card(path).is_some() => {
                lock(&self.work).looks.insert(path.to_string(), Instant::now() + Duration::from_secs(60));
                self.plain_problem(self.card_is_out(card(path).unwrap_or_default()));
                return;
            }
            Err(e) => {
                log!("files: the phone did not make a folder: {e}");
                self.problem(format!("{} did not make the folder {}: {e}.", self.name, h.name));
                return;
            }
        }
        if cloud::look(full).is_none() {
            // "New folder" got its real name while the phone was still making the first one.
            if made.is_ok() {
                let _ = self.ask(|p| p.delete(&there, Delete::OnlyItself));
            }
            return;
        }
        self.came(path);
        if let Err(e) = cloud::adopt_folder(full, Mark { size: 0, time: h.time }) {
            log!("files: a new folder was not taken over: {e}");
        }
        self.opened(path, true, HashSet::new());
        if made.is_err() {
            // The phone had one already, with things in it that are not shown here yet.
            self.compare_in(path.to_string(), Duration::ZERO);
        }
        for e in cloud::list_here(full).unwrap_or_default() {
            self.look_soon(join(path, &e.name));
        }
    }

    /// One sentence for whatever is put into the folder of a phone that is away.
    fn later(&self) -> String {
        format!("{} is not connected. What you put in its folder is copied when it is back.", self.name)
    }

    fn card_is_out(&self, card: &str) -> String {
        format!("The {card} is not in {} any more. What you put in its folder is copied when it is back.", self.name)
    }

    fn not_unlocked(&self) -> String {
        format!("Unlock {} once. Since it was started its files are closed, also to this computer.", self.name)
    }

    /// Tells a person what went wrong, once: whether it was told now.
    fn problem(&self, what: String) -> bool {
        {
            let mut w = lock(&self.work);
            if w.said == what {
                return false;
            }
            w.said.clone_from(&what);
        }
        (self.tell)(News::Problem(what));
        true
    }

    /// The same with a sentence that names no file, so the log may have it. About the others it has a line of its own.
    fn plain_problem(&self, what: String) {
        if self.problem(what.clone()) {
            log!("files: {what}");
        }
    }

    // ── copying to the phone ─────────────────────────────────────────────────

    fn start_uploads(&self) {
        let mut w = lock(&self.work);
        while w.workers < UPLOADS.min(w.uploads.len() + w.going.len()) {
            let Some(me) = self.me.upgrade() else { return };
            w.workers += 1;
            if std::thread::Builder::new().name("files-copy".into()).spawn(move || me.uploads()).is_err() {
                w.workers -= 1;
                return;
            }
        }
    }

    fn uploads(&self) {
        while let Some(g) = self.next_upload() {
            let sent = AtomicU64::new(0);
            let r = self.upload(&g, &sent);
            g.close();
            self.uploaded(&g, r, sent.into_inner());
        }
    }

    /// The next file that waits, or `None` when this thread is no longer needed.
    fn next_upload(&self) -> Option<Arc<Going>> {
        loop {
            {
                let mut w = lock(&self.work);
                let all = if self.closing() { 0 } else { w.uploads.len() };
                // What is in a folder that gets its new name right now waits for that.
                let next = (0..all).find(|i| !w.on_the_move(&w.uploads[*i])).and_then(|i| w.uploads.remove(i));
                if let Some(p) = next {
                    w.copying.to_phone.name = p.rsplit('\\').next().unwrap_or(&p).to_string();
                    let g = Arc::new(Going { path: Mutex::new(p), open: RwLock::new(None), was: OnceLock::new() });
                    w.going.push(g.clone());
                    return Some(g);
                }
                if all == 0 {
                    w.workers -= 1;
                    return None;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Windows is about to rename or move `what`, and would refuse to with a
    /// file in it open: those on their way to the phone are let go of until
    /// that is done (`Work::done_moving`), or for so long at most.
    fn make_way(&self, what: &str, at_most: Duration) {
        let open: Vec<Arc<Going>> = {
            let mut w = lock(&self.work);
            let now = Instant::now();
            w.aside.retain(|(p, until)| *until > now && !same(p, what));
            w.aside.push((what.to_string(), now + at_most));
            w.going.iter().filter(|g| within(&lock(&g.path), what)).cloned().collect()
        };
        open.iter().for_each(|g| g.close());
    }

    /// Does something with a file on its way, which is opened again first when
    /// it had to be closed.
    fn using<R>(&self, g: &Going, f: impl FnOnce(&Handle) -> R) -> Result<R, Trouble> {
        loop {
            {
                let open = g.open.read().unwrap_or_else(PoisonError::into_inner);
                if let Some(h) = &*open {
                    return Ok(f(h));
                }
            }
            self.open(g)?;
        }
    }

    /// Opens a file on its way, where it is now. While something it is in is
    /// renamed or moved, this waits for that.
    fn open(&self, g: &Going) -> Result<(), Trouble> {
        loop {
            {
                let mut open = g.open.write().unwrap_or_else(PoisonError::into_inner);
                if open.is_some() {
                    return Ok(());
                }
                let path = g.path();
                if self.closing() {
                    return Err(Trouble::NotThere);
                }
                // Asked with the lock on this one held: `make_way` closes it after it has said so.
                if !lock(&self.work).on_the_move(&path) {
                    let h = match open_to_copy(&self.full(&path)) {
                        Ok(h) => h,
                        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return Err(Trouble::NotThere),
                        Err(e) => {
                            log!("files: a file here is not ready to copy (error {e})");
                            return Err(Trouble::Busy);
                        }
                    };
                    let a = About::of(&h).ok_or(Trouble::NotThere)?;
                    if *g.was.get_or_init(|| (a.size, a.time)) != (a.size, a.time) {
                        // Written to in the moment it was closed: all of it goes again.
                        return Err(Trouble::Busy);
                    }
                    *open = Some(h);
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// After one upload, however it went.
    fn uploaded(&self, g: &Arc<Going>, r: Result<(), Trouble>, sent: u64) {
        let mut done = 0;
        let mut problem = None;
        let mut unwanted = Vec::new();
        {
            let mut w = lock(&self.work);
            w.going.retain(|x| !Arc::ptr_eq(x, g));
            let path = g.path();
            match r {
                Ok(()) => {
                    w.copying.to_phone.files_left = w.copying.to_phone.files_left.saturating_sub(1);
                    w.said.clear();
                }
                Err(Trouble::NotThere) => {
                    w.copying.to_phone.files_left = w.copying.to_phone.files_left.saturating_sub(1);
                    w.copying.to_phone.files = w.copying.to_phone.files.saturating_sub(1);
                }
                // Still being written, or read by a program that lets nobody write: again in a moment.
                // The phone's storage takes some seconds to be there again.
                Err(e @ (Trouble::Busy | Trouble::Phone(Fail::Starting))) => {
                    w.copying.to_phone.files_left = w.copying.to_phone.files_left.saturating_sub(1);
                    w.copying.to_phone.files = w.copying.to_phone.files.saturating_sub(1);
                    w.copying.to_phone.bytes_done = w.copying.to_phone.bytes_done.saturating_sub(sent);
                    let wait = if matches!(e, Trouble::Busy) { 900 } else { 3000 };
                    w.looks.insert(path, Instant::now() + Duration::from_millis(wait));
                }
                // The phone went in the middle. Next in line again: it waits there
                // for the phone, which is often back at once, over Wi-Fi.
                Err(Trouble::Again) => {
                    w.copying.to_phone.bytes_done = w.copying.to_phone.bytes_done.saturating_sub(sent);
                    w.uploads.push_front(path);
                }
                Err(Trouble::Phone(e)) => {
                    w.copying.to_phone.files_left = w.copying.to_phone.files_left.saturating_sub(1);
                    w.copying.to_phone.bytes_done = w.copying.to_phone.bytes_done.saturating_sub(sent);
                    if e == Fail::Stopped && !self.closing() && !cloud::look(&self.full(&path)).is_some_and(|h| h.of_phone()) {
                        w.unwanted.push(path);
                    } else if e == Fail::Stopped {
                        // One of the phone's, changed here: that change is still worth something.
                        w.failed.insert(path, e.to_string());
                    } else {
                        log!("files: a file did not go to the phone: {e}");
                        let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
                        // One sentence for a hundred files that fail the same way.
                        if w.failed.is_empty() {
                            problem = Some(match &e {
                                Fail::Full => match card(&path) {
                                    Some(card) => format!("The {card} in {} is full. {name} was not copied.", self.name),
                                    None => format!("{} is full. {name} was not copied.", self.name),
                                },
                                Fail::NotFound if card(&path).is_some() => self.card_is_out(card(&path).unwrap_or_default()),
                                Fail::Gone(_) => self.later(),
                                Fail::Locked => self.not_unlocked(),
                                e => format!("{name} was not copied to {}: {e}.", self.name),
                            });
                        }
                        w.copying.why = e.to_string();
                        w.failed.insert(path, e.to_string());
                        // A phone that is away says itself when it is back (`bring_back`).
                        if !matches!(e, Fail::Gone(_)) {
                            w.retry = Some(Instant::now() + Duration::from_secs(60));
                        }
                    }
                    w.copying.failed = w.failed.len();
                    w.copying.to_phone.files = w.copying.to_phone.files.saturating_sub((e == Fail::Stopped) as usize);
                }
            }
            if w.uploads.is_empty() && w.going.is_empty() {
                unwanted = std::mem::take(&mut w.unwanted);
                done = w.copying.to_phone.files - w.copying.failed.min(w.copying.to_phone.files);
                w.copying = Copying { failed: w.copying.failed, why: std::mem::take(&mut w.copying.why), ..Default::default() };
                if w.stayed > 0 {
                    log!("files: dragged to the phone: {} file(s) stay here too", std::mem::take(&mut w.stayed));
                }
            }
        }
        self.wake.notify_one();
        self.throw_away(unwanted);
        if let Some(p) = problem {
            self.problem(p);
        }
        (self.tell)(if done > 0 { News::Copied(done) } else { News::Copying });
    }

    /// Sends what did not go once more, now.
    pub fn try_again(&self) {
        let mut w = lock(&self.work);
        w.said.clear();
        w.retry = Some(Instant::now());
        drop(w);
        self.stop.store(false, Ordering::Release);
        self.wake.notify_one();
    }

    /// Stops the large files on their way here. In Explorer the whole copy is
    /// cancelled with it; another program is told that it cannot have the file.
    pub fn cancel_coming(&self) {
        let now = lock(&self.fetches).now.clone();
        let programs: HashSet<u32> = now.iter().map(|f| f.by).collect();
        // Explorer first, and a moment for it: else it asks what to do about a file it did not get.
        if programs.into_iter().filter(|by| cancelled::press(*by)).count() > 0 {
            std::thread::sleep(Duration::from_millis(400));
        }
        for f in now {
            f.stop.store(true, Ordering::Release);
        }
    }

    /// Stops what is on its way to the phone, and what was only waiting. What
    /// the phone has already stays there, as in every copy that is stopped halfway.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        let mut w = lock(&self.work);
        let mut waiting: Vec<String> = w.uploads.drain(..).collect();
        // Explorer has put these here and nobody looked at them yet.
        waiting.extend(w.looks.drain().map(|(p, _)| p));
        for p in waiting {
            match cloud::look(&self.full(&p)) {
                None => {}
                Some(h) if h.folder() => drop(w.looks.insert(p, Instant::now())),
                Some(h) if h.of_phone() => drop(w.failed.insert(p, Fail::Stopped.to_string())),
                Some(_) => w.unwanted.push(p),
            }
        }
        w.copying.to_phone.files_left = w.going.len();
        w.copying.to_phone.files = w.copying.to_phone.files.min(w.going.len());
        // With one still going it is the end of that one that clears up.
        let unwanted = if w.going.is_empty() { std::mem::take(&mut w.unwanted) } else { Vec::new() };
        drop(w);
        self.throw_away(unwanted);
        self.wake.notify_one();
        (self.tell)(News::Copying);
    }

    /// Files put here whose copying the person then stopped. They may have been
    /// moved here, and then are the only ones there are: so they go into this
    /// computer's Recycle Bin, and nowhere worse.
    fn throw_away(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let full: Vec<PathBuf> = paths.iter().map(|p| self.full(p)).collect();
        if let Err(e) = super::shell::to_bin(&full) {
            log!("files: {} file(s) not wanted on the phone stay here: {e}", full.len());
        }
        let folders: HashSet<String> = paths.iter().map(|p| parent(p).to_string()).collect();
        let mut w = lock(&self.work);
        for (p, f) in paths.into_iter().zip(&full) {
            if cloud::look(f).is_some() {
                w.failed.insert(p, Fail::Stopped.to_string());
            }
        }
        w.copying.failed = w.failed.len();
        drop(w);
        // The phone may have one of that name, which can be seen again now.
        folders.into_iter().for_each(|f| self.compare_in(f, Duration::from_millis(300)));
    }

    /// One file from here to the phone, and then this one stands for that one.
    fn upload(&self, g: &Going, sent: &AtomicU64) -> Result<(), Trouble> {
        self.open(g)?;
        let path = &g.path();
        let before = self.using(g, About::of)?.ok_or(Trouble::NotThere)?;
        let there = self.there(path);
        // Whether it was deleted here, or moved away, since it was opened. (Of
        // one that is not the phone's yet Windows says nothing before it does so.)
        let left = |h: &Handle| About::of(h).is_none_or(|a| a.deleted) || matches!(self.path_of(h), Some(Place::Elsewhere(_)));
        let gone = || match self.using(g, left) {
            Ok(false) => None,
            Ok(true) => Some(Trouble::NotThere),
            Err(e) => Some(e),
        };
        let phone = self.phone(Instant::now() + WAIT).map_err(Trouble::Phone)?;
        if before.size >= BOTH_WAYS {
            phone.set_second((self.beside)(phone.serial()));
        }
        let mut target = there.clone();
        let try_put = |target: &str, replace: bool| {
            let said = |n: usize| {
                sent.fetch_add(n as u64, Ordering::Relaxed);
                lock(&self.work).copying.to_phone.bytes_done += n as u64;
                (self.tell)(News::Copying);
            };
            let read = |at: u64, buf: &mut [u8]| match self.using(g, |h| if left(h) { None } else { Some(read_at(h, at, buf)) }) {
                Ok(Some(n)) => n,
                // The rest of a film that is gone here need not go.
                _ => Err(std::io::ErrorKind::NotFound.into()),
            };
            phone.put(target, before.size, before.time, replace, read, said, &self.stop)
        };
        let mut r = try_put(&target, false);
        for _ in 0..3 {
            if r != Err(Fail::NotFound) {
                break;
            }
            match self.using(g, |h| self.path_of(h))? {
                // Its folder is not on the phone yet. (More than once: an
                // Android 11 phone was seen not to find a folder that another
                // connection had made for it an instant before.)
                Some(Place::Phone(p)) if same(&p, path) => {
                    if lock(&self.work).renames.iter().any(|r| within(path, &r.from)) {
                        // Renamed on the phone, and here in this very moment.
                        return Err(Trouble::Busy);
                    }
                    let _ = make_parents(&phone, &there);
                    r = try_put(&target, false);
                    if r == Err(Fail::NotFound) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                // Its folder was renamed a moment ago, and goes by another name there too.
                Some(Place::Phone(p)) => {
                    self.look_soon(p);
                    return Err(Trouble::NotThere);
                }
                _ => return Err(Trouble::NotThere),
            }
        }
        if r == Err(Fail::Exists) {
            r = match phone.stat(&there) {
                // Changed here, or something else was put over it, by someone who saw it.
                Ok(e) if !e.folder && self.was_shown(path, &e) => try_put(&target, true),
                // This very file: it arrived, and the word that it did got lost with the connection.
                Ok(e) if !e.folder && e.size == before.size && same_time(e.time, before.time) => Ok(e),
                Err(Fail::Gone(why)) => Err(Fail::Gone(why)),
                _ => Err(Fail::Exists),
            };
        }
        let mut other_name = None;
        for i in 2..100 {
            if r != Err(Fail::Exists) {
                break;
            }
            // The phone has one of that name that the folder here did not
            // show: nobody agreed to replace it, so this one gets a number.
            let (folder, name) = there.rsplit_once('/').unwrap_or(("", &there));
            let name = numbered(name, i);
            target = format!("{folder}/{name}");
            other_name = Some(name);
            r = try_put(&target, false);
        }
        let entry = match r {
            Ok(e) => e,
            Err(Fail::Gone(why)) => {
                self.lost(&phone, &why);
                return Err(Trouble::Again);
            }
            Err(e) => return Err(gone().unwrap_or(Trouble::Phone(e))),
        };

        // It arrived. Is it still the file it was, where it was?
        if let Some(e) = gone() {
            // (In its folder as that is called now.)
            let folder = self.there(&g.path());
            let (folder, name) = (folder.rsplit_once('/').map_or("", |f| f.0), target.rsplit('/').next().unwrap_or(&target));
            let _ = phone.delete(&format!("{folder}/{name}"), Delete::OnlyItself);
            return Err(e);
        }
        let mut now = path.to_string();
        match self.using(g, |h| self.path_of(h))? {
            Some(Place::Phone(p)) if !same(&p, path) => {
                // Renamed here while it was on its way ("New Text Document"
                // getting its name). With its folder it was on the phone too,
                // and then there is nothing of the old name there.
                let _ = self.ask(|ph| rename(ph, &target, &self.there(&p), false));
                now = p;
            }
            _ => {}
        }
        if let Some(name) = other_name {
            let (folder, _) = now.rsplit_once('\\').unwrap_or(("", &now));
            let to = join(folder, &name);
            if std::fs::rename(wide_dir(&self.full(&now)), wide_dir(&self.full(&to))).is_ok() {
                now = to;
            }
        }
        let m = mark(&entry);
        self.now_shows(&now, m);
        self.came(&now);
        if before.links > 1 {
            // It has another name somewhere on this disk: the original it was
            // dragged from (`stay_where_it_was`). Making this one a stand-in
            // would empty both, so this name goes and a new one takes its place.
            g.close();
            let full = self.full(&now);
            let name = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if std::fs::remove_file(wide_dir(&full)).is_ok() {
                let new = New { hidden: name.starts_with('.'), name, folder: false, mark: m };
                if let Err(e) = cloud::create(full.parent().unwrap_or(&self.root), &[new]) {
                    log!("files: a copied file is not shown until its folder is opened again: {e}");
                }
            }
            return Ok(());
        }
        let taken = self.using(g, |h| {
            // The phone's own time for it, so the two compare as equal from now on.
            set_time(h, m.time);
            if let Some(Place::Phone(p)) = self.path_of(h) {
                now = p;
            }
            // SAFETY: the handle is open, can write, and lets nobody else write.
            unsafe {
                match cloud::look(&self.full(&now)) {
                    Some(e) if e.of_phone() => cloud::sent(h.0, m, e.name.starts_with('.')),
                    _ => cloud::adopt(h.0, m),
                }
            }
        })?;
        g.close();
        match taken {
            Ok(()) => self.let_go_in(now, Duration::from_secs(2), 0),
            Err(e) => log!("files: a copied file was not taken over: {e}"),
        }
        Ok(())
    }

    /// Where an open file is now, whatever it was called when it was opened.
    fn path_of(&self, h: &Handle) -> Option<Place> {
        let path = path_at(h)?;
        let root = self.root.to_string_lossy();
        Some(match path.get(..root.len()) {
            Some(front) if front.to_lowercase() == root.to_lowercase() && path[root.len()..].starts_with('\\') => Place::Phone(path[root.len() + 1..].into()),
            _ => Place::Elsewhere(path),
        })
    }

    // ── letting go of what was read ──────────────────────────────────────────

    pub fn let_go_in(&self, path: String, wait: Duration, tries: u8) {
        lock(&self.work).let_go.insert(path, (Instant::now() + wait, tries));
        self.wake.notify_one();
    }

    fn let_go(&self, path: String, tries: u8) {
        let full = self.full(&path);
        if !cloud::look(&full).is_some_and(|h| h.in_step() && !h.folder()) || cloud::bytes_here(&full) == 0 {
            return;
        }
        // Open somewhere: its closing asks again too, so this need not go on for ever.
        if cloud::let_go(&full).is_err() && tries < 6 {
            self.let_go_in(path, LET_GO * (1 << tries), tries + 1);
        }
    }

    // ── deletes and moves ────────────────────────────────────────────────────

    fn delete_there(&self, all: Vec<String>) {
        let gone: Vec<String> = all.iter().filter(|p| cloud::look(&self.full(p)).is_none()).cloned().collect();
        // (Deleted and there again is another file in its place, which `upload` puts over the old one.)
        let mut undo = Vec::new();
        for p in topmost(&gone) {
            let there = self.there(p);
            match self.ask(|ph| ph.delete(&there, Delete::ToTrash)) {
                Ok(went) if !went.is_empty() => undo.push((went, there)),
                Ok(_) | Err(Fail::NotFound) => {}
                Err(e) => {
                    log!("files: the phone kept what was deleted here: {e}");
                    let name = p.rsplit('\\').next().unwrap_or(p);
                    self.problem(format!("{} did not delete {name}: {e}.", self.name));
                }
            }
        }
        let mut w = lock(&self.work);
        for p in &all {
            w.deleted.remove(p);
        }
        let n = undo.len();
        if n > 0 {
            w.undo = undo;
        }
        drop(w);
        // Whatever the phone kept is shown again.
        for folder in all.iter().map(|p| parent(p).to_string()).collect::<HashSet<_>>() {
            self.compare_in(folder, Duration::from_millis(200));
        }
        if n > 0 {
            (self.tell)(News::Deleted(n));
        }
    }

    /// Puts back what the last delete took.
    pub fn undo(&self) -> usize {
        let all = std::mem::take(&mut lock(&self.work).undo);
        let mut back = 0;
        for (trash, was) in &all {
            match self.ask(|p| rename(p, trash, was, false)) {
                Ok(()) => back += 1,
                Err(e) => log!("files: not put back: {e}"),
            }
        }
        let folders: Vec<String> = lock(&self.open).iter().map(|o| o.here.clone()).collect();
        for f in folders {
            self.compare_in(f, Duration::from_millis(100));
        }
        back
    }

    /// Something went from the phone's folder to elsewhere on this disk.
    fn left(&self, mut o: Out) {
        if cloud::look(&self.full(&o.from)).is_some() {
            // Windows fetches a file whole before it moves it: a film takes
            // minutes. A move that was stopped is forgotten in the end.
            if Instant::now() < o.until {
                o.due = Instant::now() + Duration::from_secs(1);
                lock(&self.work).outs.push(o);
            }
            return;
        }
        lock(&self.work).done_moving(&o.from);
        let mut gone = false;
        if o.moves {
            let drive = self.root.to_string_lossy().chars().take(2).collect::<String>();
            let there = self.there(&o.from);
            // Only once the one here is whole.
            if cloud::look(Path::new(&format!("{drive}{}", o.to))).is_some() {
                match self.ask(|p| p.delete(&there, Delete::ToTrash)) {
                    Ok(_) | Err(Fail::NotFound) => gone = true,
                    Err(e) => self.plain_problem(format!("{} kept its copy: {e}.", self.name)),
                }
            }
        } else {
            lock(&self.work).remember(a_drag(false, &o.from, &o.to));
        }
        let off = {
            let mut w = lock(&self.work);
            let (kept, moved) = &mut w.off;
            *(if gone { moved } else { kept }) += 1;
            w.outs.is_empty().then(|| std::mem::take(&mut w.off))
        };
        if let Some((kept, moved)) = off {
            log!("files: off the phone to elsewhere on this disk: {kept} that the phone keeps, {moved} moved");
        }
        self.compare_in(parent(&o.from).to_string(), Duration::ZERO);
    }

    /// The phone was asked to rename something, and Windows then did not do it
    /// here: a file in it is open in a program. The phone takes it back.
    fn not_renamed(&self, r: Rename) {
        if r.there && cloud::look(&self.full(&r.from)).is_some() && cloud::look(&self.full(&r.to)).is_none() {
            log!("files: a rename that Windows did not do is taken back on the phone");
            let (x, y) = (self.there(&r.from), self.there(&r.to));
            if let Err(e) = self.ask(|p| p.rename(&y, &x, false)) {
                log!("files: not taken back: {e}");
            }
        }
        lock(&self.work).done_moving(&r.from);
        self.compare_in(parent(&r.from).to_string(), Duration::ZERO);
        self.compare_in(parent(&r.to).to_string(), Duration::ZERO);
    }

    /// Something was moved into the folder from elsewhere on this disk: from `a`, a path without its drive, to `b`.
    fn arrived(&self, a: &str, b: &str) {
        {
            let now = Instant::now();
            let mut w = lock(&self.work);
            w.arrived.retain(|_, until| *until > now);
            if w.arrived.insert(b.to_lowercase(), now + Duration::from_secs(2)).is_some() {
                return;
            }
        }
        // From another phone's folder beside this one: that phone keeps its own (`left`).
        let beside = self.root.parent().map(|p| p.to_string_lossy().chars().skip(2).collect::<String>()).unwrap_or_default();
        if a.to_lowercase().starts_with(r"\$recycle.bin\") || within(a, &beside) || is_temporary(a) {
            return;
        }
        // Nothing of it goes to the phone until it is under both its names: afterwards it would be a stand-in under both.
        self.make_way(b, Duration::from_secs(600));
        let back = lock(&self.work).is_put_back(a_drag(false, b, a));
        if !back && !self.said_to_move(a) {
            self.stay_where_it_was(a, b);
        }
        lock(&self.work).done_moving(b);
    }

    /// Whether the person said "move" for what is, or was, at this path. What
    /// is dragged together is decided together: it comes one after the other,
    /// and nobody holds Shift until the last of them is there.
    fn said_to_move(&self, path: &str) -> bool {
        const TOGETHER: Duration = Duration::from_millis(1500);
        let folder = parent(path).to_lowercase();
        let last = lock(&self.work).said_move.take().filter(|(when, f, _)| when.elapsed() < TOGETHER && *f == folder);
        let moves = last.map_or_else(|| meant_as_move(path), |(_, _, m)| m);
        lock(&self.work).said_move = Some((Instant::now(), folder, moves));
        moves
    }

    /// What was dragged in from elsewhere on this disk is put back where it
    /// was too: the same bytes under two names, so at once and without taking
    /// any space.
    fn stay_where_it_was(&self, from: &str, to: &str) {
        let drive = self.root.to_string_lossy().chars().take(2).collect::<String>();
        let was = PathBuf::from(format!("{drive}{from}"));
        if cloud::look(&was).is_some() {
            return;
        }
        match link_tree(&self.full(to), &was) {
            Ok(n) => {
                let mut w = lock(&self.work);
                w.stayed += n;
                w.remember(a_drag(true, to, from));
                // Explorer takes it out of the window it was dragged from once it has moved it, and on Windows 11 it is
                // back before that: the file would lie there and not be seen until somebody presses F5.
                w.put_back_in.extend(was.parent().map(Path::to_path_buf));
                w.show_again = Some(Instant::now() + Duration::from_millis(700));
            }
            Err(e) => log!("files: what was dragged to the phone is only there now: {e}"),
        }
    }
}

// ── what Windows asks ────────────────────────────────────────────────────────

impl cloud::Provider for Mount {
    fn lets_in(&self, by: &str) -> bool {
        // Windows' own search would walk the whole phone for its index, and
        // read what it finds, over the cable, every time it is plugged in.
        !by.starts_with("search")
    }

    fn list(&self, folder: &str, by: &str, answer: ListAnswer) {
        let t = Instant::now();
        // Before the listing: a change in between is then told, not missed.
        self.opened(folder, false, HashSet::new());
        let r = self.ask(|p| p.list(&self.there(folder)));
        let mut done = false;
        let n = r.as_ref().map_or(0, Vec::len);
        match r {
            Ok(entries) => {
                let mut new = self.names(folder, entries);
                // Asked again about a folder that has names already: only the others are new.
                let dir = self.full(folder);
                new.retain(|e| cloud::look(&dir.join(&e.name)).is_none());
                match answer.names(&new) {
                    Ok(()) => done = true,
                    Err(e) => log!("files: Windows did not take a listing of {n}: {e}"),
                }
                if let Some(o) = lock(&self.open).iter_mut().find(|o| same(&o.here, folder)) {
                    o.listed = done;
                    o.shown.extend(new.iter().filter(|e| !e.folder).map(|e| shown_as(&e.name, e.mark)));
                }
                // What was here before may be old, and a slow listing too.
                if new.len() < n || t.elapsed() > Duration::from_secs(5) {
                    self.compare_in(folder.to_string(), Duration::from_millis(100));
                }
                log!("files: a folder of {n} for {by} in {} ms", t.elapsed().as_millis());
            }
            Err(e) => {
                log!("files: a folder was not listed for {by}: {e}");
                answer.failed(status(&e));
                if e == Fail::Locked {
                    self.plain_problem(self.not_unlocked());
                }
            }
        }
        if !done {
            // Windows asks again when it is opened again.
            lock(&self.open).retain(|o| !same(&o.here, folder));
        }
    }

    fn data(&self, file: &str, mark: Option<Mark>, from: u64, length: u64, by: u32, answer: DataAnswer) {
        let Some(me) = self.me.upgrade() else { return };
        // `None` for what is fetched ahead of someone: that is this program asking itself.
        let by = (by != std::process::id()).then_some(by);
        if let (Some(by), Some(mark)) = (by, mark) {
            self.ahead.asked(&me, file, mark, length, by);
        }
        let file = file.to_string();
        // On a thread of its own: Windows asks for several pieces at once, and has few threads to ask on.
        let _ = std::thread::Builder::new().name("files-read".into()).spawn(move || me.give(&file, mark, from, length, by, answer));
    }

    fn closed(&self, file: &str, by: u32) {
        self.ahead.closed(file, by);
        self.let_go_in(file.to_string(), LET_GO, 0);
    }

    fn may_delete(&self, what: &str, test: bool) -> Result<(), NTSTATUS> {
        if test {
            return Ok(());
        }
        // Not while the phone is away: the file would be gone here and not there.
        self.phone(Instant::now() + WAIT).map_err(|e| status(&e))?;
        // Noted before it is done, not only after: in the moment between, the
        // phone has it and this folder has not, and a comparison would put it
        // back. (Seen once: the folder it was in then could not be deleted.)
        self.deleted(what);
        Ok(())
    }

    fn deleted(&self, what: &str) {
        // Not to be believed yet: the shell deletes a file once to see whether
        // it could, takes that back, and then deletes it. `delete_there` looks.
        let mut w = lock(&self.work);
        w.deleted.insert(what.to_string());
        w.last_deleted = Some(Instant::now());
        drop(w);
        self.wake.notify_one();
    }

    fn may_move(&self, from: Place, to: Place, folder: bool, by: &str) -> Result<(), NTSTATUS> {
        match (from, to) {
            (Place::Phone(a), Place::Phone(b)) => {
                let over = !same(&a, &b) && cloud::look(&self.full(&b)).is_some();
                let (x, y) = (self.there(&a), self.there(&b));
                // Noted before the phone is asked: from then on the two differ for a moment.
                let due = Instant::now() + WAIT + A_RENAME;
                let again = {
                    let _still = lock(&self.still);
                    let mut w = lock(&self.work);
                    // With another program in the way Explorer tries three times
                    // in a second. The phone did it the first time.
                    let before = w.renames.iter_mut().find(|r| r.there && r.from == a && r.to == b);
                    let again = before.map(|r| r.due = Instant::now() + A_RENAME).is_some();
                    if !again {
                        w.renames.push(Rename { from: a.clone(), to: b.clone(), there: false, over, due });
                        w.renamed += 1;
                    }
                    again
                };
                if folder {
                    // At the latest `not_renamed` ends it.
                    self.make_way(&a, WAIT * 2);
                }
                if again {
                    return Ok(());
                }
                let there = if over {
                    // Once it is done here: Windows can still refuse, and the one it goes over would be gone there.
                    self.phone(Instant::now() + WAIT).map(|_| false)
                } else {
                    // Before it is done here: what the phone refuses is refused here too, and nothing differs.
                    match self.ask(|p| rename(p, &x, &y, false)) {
                        Ok(()) => Ok(true),
                        // Not on the phone yet: it goes there under its new name.
                        Err(Fail::NotFound) => Ok(false),
                        Err(e) => Err(e),
                    }
                };
                let mut w = lock(&self.work);
                let Some(i) = w.renames.iter().position(|r| r.from == a && r.to == b) else { return Ok(()) };
                match there {
                    Ok(there) => {
                        w.renames[i].there = there;
                        w.renames[i].due = Instant::now() + A_RENAME;
                        drop(w);
                        self.wake.notify_one();
                        Ok(())
                    }
                    Err(e) => {
                        w.renames.remove(i);
                        w.done_moving(&a);
                        log!("files: the phone did not rename: {e}");
                        Err(status(&e))
                    }
                }
            }
            (Place::Phone(a), Place::Elsewhere(b)) => {
                if by == cloud::us() {
                    // `throw_away`: it never was on the phone.
                    return Ok(());
                }
                let binned = b.to_lowercase().starts_with(r"\$recycle.bin\");
                let back = lock(&self.work).is_put_back(a_drag(true, &a, &b));
                let moves = binned || back || by != "explorer.exe" || self.said_to_move(&self.full(&a).to_string_lossy());
                self.make_way(&a, A_RENAME);
                let mut w = lock(&self.work);
                let now = Instant::now();
                w.outs.push(Out { from: a, to: b, moves, due: now + Duration::from_millis(400), until: now + Duration::from_secs(3600) });
                drop(w);
                self.wake.notify_one();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn moved(&self, from: Place, to: Place) {
        match (from, to) {
            (Place::Phone(a), Place::Phone(b)) => {
                let (x, y) = (self.there(&a), self.there(&b));
                let asked = {
                    let mut w = lock(&self.work);
                    let i = w.renames.iter().position(|r| same(&r.from, &a) && same(&r.to, &b));
                    i.map(|i| w.renames.remove(i))
                };
                if !asked.as_ref().is_some_and(|r| r.there) {
                    // A file that arrived on the phone in between, under its old name, goes along as well.
                    match self.ask(|p| rename(p, &x, &y, asked.as_ref().is_some_and(|r| r.over))) {
                        Ok(()) | Err(Fail::NotFound) => {}
                        Err(e) => {
                            log!("files: renamed here and not on the phone: {e}");
                            self.compare_in(parent(&a).to_string(), Duration::ZERO);
                            self.compare_in(parent(&b).to_string(), Duration::ZERO);
                        }
                    }
                }
                rekey(&mut lock(&self.odd), &a, &b);
                lock(&self.work).follow(&a, &b);
                let folders = {
                    let mut open = lock(&self.open);
                    let (moved, rest): (VecDeque<_>, _) = std::mem::take(&mut *open).into_iter().partition(|o| within(&o.here, &a));
                    *open = rest;
                    moved
                };
                // Watched under their old names until now, which the phone no longer has.
                for o in folders {
                    if let Some(now) = renamed(&o.here, &a, &b) {
                        self.opened(&now, o.listed, o.shown);
                        self.look_in(&now);
                    }
                }
                self.look_soon(b);
            }
            (Place::Elsewhere(a), Place::Phone(b)) => {
                self.told.store(true, Ordering::Relaxed);
                self.arrived(&a, &b);
                self.look_soon(b);
            }
            _ => {}
        }
    }
}

impl Mount {
    /// A piece of a file that someone is about to ask for.
    pub fn piece(&self, file: &str, mark: Mark, from: u64, length: u64) -> Option<Vec<u8>> {
        let there = self.there(file);
        let all = Mutex::new(Vec::new());
        let got = |_: u64, bytes: &[u8]| {
            *lock(&all) = bytes.to_vec();
            Ok(())
        };
        self.ask(|p| p.get(&there, from, length, (mark.size, mark.time), &Pieces::of(length), false, got)).ok()?;
        Some(all.into_inner().unwrap_or_else(PoisonError::into_inner))
    }

    fn fetch(&self, file: &str, bytes: u64, by: u32) -> Arc<Fetch> {
        let mut all = lock(&self.fetches);
        let f = Arc::new(Fetch {
            name: file.rsplit('\\').next().unwrap_or(file).to_string(),
            by,
            bytes,
            done: AtomicU64::new(0),
            since: Instant::now(),
            stop: AtomicBool::new(false),
            told: AtomicBool::new(all.told.is_some_and(|t| t.elapsed() < NEXT_ONE)),
            looked: Mutex::new(Instant::now()),
        });
        all.now.push(f.clone());
        f
    }

    /// Another piece of it has come. An error stops it.
    fn moves_on(&self, f: &Fetch, bytes: u64) -> Result<(), Fail> {
        let done = f.done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let took = f.since.elapsed();
        // One that is as good as here is not worth a word any more.
        let soon = (f.bytes.saturating_sub(done)) as f64 / done.max(1) as f64 * took.as_secs_f64() < 1.0;
        if took > A_MOMENT && !soon && !f.told.swap(true, Ordering::Relaxed) {
            (self.tell)(News::Copying);
        }
        let look = {
            let mut t = lock(&f.looked);
            let due = t.elapsed() > Duration::from_millis(250);
            if due {
                *t = Instant::now();
            }
            due
        };
        if look && cancelled::by_the_person(f.by) && !f.stop.swap(true, Ordering::AcqRel) {
            log!("files: cancelled in Explorer's window after {} of {} MB", done >> 20, f.bytes >> 20);
        }
        if f.stop.load(Ordering::Acquire) { Err(Fail::Stopped) } else { Ok(()) }
    }

    /// Windows did not take what it asked for.
    fn not_taken(&self, why: NotTaken, file: &str, from: u64, length: u64, answer: &DataAnswer) {
        if why == NotTaken::NoRoom {
            // Whoever waits for it is told now, and not after Windows' minute of patience.
            answer.failed(from, length, STATUS_CLOUD_FILE_INSUFFICIENT_RESOURCES);
            log!("files: this computer's disk has no room for a file");
            self.problem(format!("This computer's disk has no room for {}.", file.rsplit('\\').next().unwrap_or(file)));
        }
    }

    /// The bytes Windows asked for, in pieces and as they come. `by`: the
    /// program that waits for them.
    fn give(&self, file: &str, mark: Option<Mark>, mut from: u64, length: u64, by: Option<u32>, answer: DataAnswer) {
        let end = from + length;
        let fetch = by.filter(|_| length >= LARGE).map(|by| self.fetch(file, length, by));
        // Out of the list whichever way this ends.
        let _done = fetch.clone().map(|f| Done(self, f));
        if let Some(by) = by {
            // Its closing is sooner; this is for one that is never heard of.
            lock(&self.work).let_go.entry(file.to_string()).or_insert((Instant::now() + UNHEARD, 0));
            // What has come ahead of it, or is about to.
            while from < end {
                let at = from % PIECE;
                let part = (end - from).min(PIECE - at);
                let Some(piece) = self.ahead.piece(file, by, from) else { break };
                let Some(bytes) = piece.get(at as usize..(at + part) as usize) else { break };
                if let Err(e) = answer.bytes(from, bytes) {
                    return self.not_taken(e, file, from, end - from, &answer);
                }
                if let Some(f) = &fetch {
                    f.done.fetch_add(part, Ordering::Relaxed);
                }
                from += part;
            }
        }
        let length = end - from;
        if length == 0 {
            return;
        }
        let there = self.there(file);
        // A size of -1 is "whatever is there".
        let mark = mark.unwrap_or(Mark { size: u64::MAX, time: 0 });
        let pieces = Pieces::of(length);
        let why = Mutex::new(None);
        let got = |at: u64, bytes: &[u8]| {
            answer.bytes(at, bytes).map_err(|e| {
                *lock(&why) = Some(e);
                Fail::Stopped
            })?;
            fetch.as_ref().map_or(Ok(()), |f| self.moves_on(f, bytes.len() as u64))
        };
        match self.ask(|p| p.get(&there, from, length, (mark.size, mark.time), &pieces, by.is_some(), got)) {
            Ok(()) => {}
            Err(Fail::Stopped) if lock(&why).is_some() => {
                let e = lock(&why).take().unwrap_or(NotTaken::Unwanted);
                self.not_taken(e, file, from, length, &answer);
            }
            Err(e) => {
                if e != Fail::Stopped {
                    log!("files: a file could not be read: {e}");
                }
                answer.failed(from, length, status(&e));
                if matches!(e, Fail::Changed | Fail::NotFound) {
                    self.compare_in(parent(file).to_string(), Duration::ZERO);
                }
            }
        }
    }
}

/// Takes a file out of the list of those on their way, however it ended.
struct Done<'a>(&'a Mount, Arc<Fetch>);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        let told = self.1.told.load(Ordering::Relaxed);
        {
            let mut all = lock(&self.0.fetches);
            all.now.retain(|f| !Arc::ptr_eq(f, &self.1));
            if told {
                all.told = Some(Instant::now());
            }
        }
        if told {
            (self.0.tell)(News::Copying);
        }
    }
}

/// What Explorer shows a person, for what the phone said.
fn status(e: &Fail) -> NTSTATUS {
    match e {
        Fail::Gone(_) | Fail::Locked | Fail::Starting => STATUS_CLOUD_FILE_NETWORK_UNAVAILABLE,
        Fail::Denied => STATUS_CLOUD_FILE_ACCESS_DENIED,
        Fail::Full => STATUS_CLOUD_FILE_INSUFFICIENT_RESOURCES,
        Fail::Stopped => STATUS_CLOUD_FILE_REQUEST_CANCELED,
        _ => STATUS_CLOUD_FILE_UNSUCCESSFUL,
    }
}

/// The memory card this is on, by its folder at the phone's top. FileServer.java
/// (`volumes`) calls it "SD card", a second one "SD card 2", and makes no other
/// folder of such a name.
fn card(path: &str) -> Option<&str> {
    let top = path.split('\\').next()?;
    let number = top.strip_prefix("SD card")?;
    (number.is_empty() || number.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok())).then_some(top)
}

/// A memory card counts in steps of two seconds.
fn same_time(there: i64, here: i64) -> bool {
    there == here || there % 1000 == 0 && (there - here).abs() < 2000
}

/// Why a file did not go to the phone.
enum Trouble {
    /// It is no longer here.
    NotThere,
    /// Something here still has it open.
    Busy,
    /// The phone went while it was being copied.
    Again,
    Phone(Fail),
}

/// Renames or moves on the phone. "Not found" may also mean the folder it goes
/// into: one that was made here a moment ago is still on its way. That is made
/// first then, or the thing would be moved here and stay where it was there.
fn rename(p: &Phone, from: &str, to: &str, over: bool) -> Asked<()> {
    match p.rename(from, to, over) {
        Err(Fail::NotFound) => {}
        r => return r,
    }
    // If it is the thing itself that is not there, this says so.
    p.stat(from)?;
    make_parents(p, to)?;
    p.rename(from, to, over)
}

fn make_parents(p: &Phone, there: &str) -> Asked<()> {
    let Some((folder, _)) = there.rsplit_once('/') else { return Ok(()) };
    if folder.is_empty() {
        return Ok(());
    }
    match p.mkdir(folder) {
        Err(Fail::NotFound) => {
            make_parents(p, folder)?;
            p.mkdir(folder)
        }
        Err(Fail::Exists) => Ok(()),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::card;

    // The phone may have room for hundreds of films while its card has none, or is out.
    #[test]
    fn a_card_is_told_from_the_phone() {
        assert_eq!(card(r"SD card\Download\a.mp4"), Some("SD card"));
        assert_eq!(card(r"SD card 2\a.mp4"), Some("SD card 2"));
        assert_eq!(card("SD card"), Some("SD card"));
        // The phone's own storage, and folders that only begin like a card.
        for own in ["", "a.mp4", r"Download\a.mp4", r"SD card pictures\a.jpg", r"SD cards\a.jpg", r"Download\SD card\a.jpg"] {
            assert_eq!(card(own), None, "{own}");
        }
    }
}
