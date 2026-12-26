//! Fetching ahead, for someone who copies from the phone.
//!
//! Explorer copies one file after the other, and each one it has to ask the
//! phone for costs it 30 ms however fast the phone answers, just as over
//! Windows' own way to a phone (MTP). For six hundred small files that is 20
//! seconds of waiting for 11 MB. So when a program has read two files of a
//! folder to the end, one soon after the other, the next ones are fetched
//! before it asks, eight at a time, and wait for it in memory (stream.rs).
//!
//! How far ahead is learned: a little at first, and twice as much each time
//! the program is at the end of what was fetched for it. Whoever reads two
//! files and stops has cost the phone a few files for nothing; whoever copies
//! a folder has up to [`MOST_BYTES`] of it here, and none of it afterwards.

use std::cmp::Ordering as Cmp;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::UI::Shell::StrCmpLogicalW;

use super::cancelled;
use super::cloud::{self, Mark};
use super::files::{lock, Mount};
use super::names::{join, parent, same};
use super::stream::{Stream, Taken, PIECE};
use super::wide;

/// Fetched side by side: as many as the phone has lanes (phone.rs).
const THREADS: usize = 8;
/// Two files read within this time are one copy.
const SOON: Duration = Duration::from_secs(5);
/// With nothing asked for this long it is over. Someone who copies to a slow
/// disk needs time between two files.
const OVER: Duration = Duration::from_secs(60);
/// Someone who has asked for nothing this long, with files of the folder still to come and no copy window, has stopped.
const STOPPED: Duration = Duration::from_secs(10);
/// A file the program went past stays this long: some read several at once.
const PASSED: Duration = Duration::from_secs(3);
/// What is fetched before the first of it was taken, and at most: bytes, files.
const FIRST: (u64, usize) = (8 << 20, 8);
const MOST_BYTES: u64 = 32 << 20;
const MOST_FILES: usize = 64;
/// Folders gone through at once.
const MOST_PLANS: usize = 3;

/// The order someone goes through a folder in, forwards or backwards: as
/// Explorer shows it, which is by name or by date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// As the disk lists it, which is how a whole folder is copied.
    #[default]
    Listed,
    /// By name as Explorer sorts it: "photo 2" before "photo 10".
    Name,
    Time,
}

/// A file as the plan needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    pub name: String,
    pub mark: Mark,
}

/// One program going through one folder.
struct Plan {
    id: u64,
    by: u32,
    folder: String,
    /// The two files it was seen reading: the last one, and the one before.
    first: (String, Option<String>),
    /// Where it is.
    now: String,
    order: (Order, bool),
    /// What comes after the first in that order. `None` until the folder was looked through.
    list: Option<Vec<Next>>,
    /// How many of them the program is past, and how many were fetched or are on their way.
    passed: usize,
    begun: usize,
    /// What was fetched of those between the two, and how much that may be: bytes, files.
    bytes: u64,
    room: (u64, usize),
    /// When the program was last heard of here.
    when: Instant,
    /// Someone is looking through the folder.
    asked: bool,
}

impl Plan {
    /// The program is at `name`. Answers the files it went past that were fetched for it.
    fn reached(&mut self, name: &str) -> Vec<String> {
        self.when = Instant::now();
        let Some(list) = &self.list else {
            self.now = name.to_string();
            return Vec::new();
        };
        let Some(i) = list[self.passed..].iter().position(|n| same(&n.name, name)).map(|i| i + self.passed) else { return Vec::new() };
        if i + 1 >= self.begun {
            // At the end of what was fetched, so it is faster than this: more at once from now on.
            self.room = ((self.room.0 * 2).min(MOST_BYTES), (self.room.1 * 2).min(MOST_FILES));
        }
        let begun = self.begun.max(self.passed);
        self.bytes -= list[self.passed..begun.min(i + 1)].iter().map(|n| Stream::share(n.mark.size)).sum::<u64>();
        let skipped = list[self.passed..begun.min(i)].iter().map(|n| join(&self.folder, &n.name)).collect();
        self.passed = i + 1;
        self.begun = begun.max(self.passed);
        skipped
    }

    /// The next one to fetch, when there is room for it.
    fn next(&mut self) -> Option<(String, Mark)> {
        let n = self.list.as_ref()?.get(self.begun)?;
        if self.bytes >= self.room.0 || self.begun - self.passed >= self.room.1 {
            return None;
        }
        self.bytes += Stream::share(n.mark.size);
        self.begun += 1;
        Some((join(&self.folder, &n.name), n.mark))
    }
}

/// A file someone reads, or has just read.
struct Reading {
    by: u32,
    file: String,
    /// How much of it was asked for, and whether that was all of it.
    asked: u64,
    whole: bool,
    since: Instant,
    /// When it was last asked for something.
    at: Instant,
}

#[derive(Default)]
struct State {
    seen: Vec<Reading>,
    /// Several at once: two copies out of two folders, side by side.
    plans: Vec<Plan>,
    /// The files with something here or on its way, in the order they are needed.
    streams: Vec<Stream>,
    /// The last id given, and the program something was fetched for last.
    ids: u64,
    last: u32,
    threads: usize,
}

#[derive(Default)]
pub struct Ahead {
    state: Mutex<State>,
    /// There is something to do, or something has come.
    wake: Condvar,
}

/// What a fetcher does next.
enum Job {
    /// Look through the folder of this plan.
    List(u64, String),
    /// A piece of a file: for which stream, the file, which piece and how much it is.
    Piece(u64, String, Mark, u64, u64),
}

fn name_of(file: &str) -> &str {
    file.rsplit('\\').next().unwrap_or(file)
}

impl State {
    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    /// Notes what `by` asks for. `true` when it has now asked for all of the file.
    fn note(&mut self, file: &str, size: u64, length: u64, by: u32) -> bool {
        let now = Instant::now();
        self.seen.retain(|r| now - r.at < SOON);
        let i = self.seen.iter().position(|r| r.by == by && r.file == file).unwrap_or_else(|| {
            self.seen.push(Reading { by, file: file.to_string(), asked: 0, whole: false, since: now, at: now });
            self.seen.len() - 1
        });
        let r = &mut self.seen[i];
        r.at = now;
        r.asked += length;
        r.asked >= size && !std::mem::replace(&mut r.whole, true)
    }

    /// `by` has read this file to the end. Another one of the folder just
    /// before it, or a whole folder: then it goes on, and there is a plan.
    fn plan(&mut self, file: &str, by: u32) {
        let folder = parent(file);
        let Some(this) = self.seen.iter().find(|r| r.by == by && r.file == file) else { return };
        let since = this.since;
        let before = |r: &&Reading| r.by == by && r.whole && r.file != file && same(parent(&r.file), folder) && since.saturating_duration_since(r.at) < SOON;
        let second = self.seen.iter().filter(before).max_by_key(|r| r.at).map(|r| name_of(&r.file).to_string());
        let goes_on = self.plans.iter().filter(|p| p.by == by && p.room > FIRST).max_by_key(|p| p.when).map(|p| (p.order, p.room));
        if second.is_none() && goes_on.is_none() {
            return;
        }
        let (order, room) = goes_on.unwrap_or((Default::default(), FIRST));
        if self.plans.len() >= MOST_PLANS {
            // The one nobody was at for the longest.
            let i = (0..self.plans.len()).min_by_key(|i| self.plans[*i].when).unwrap_or(0);
            self.plans.remove(i);
        }
        let (id, now) = (self.id(), name_of(file).to_string());
        let first = (now.clone(), second);
        self.plans.push(Plan { id, by, folder: folder.to_string(), first, now, order, list: None, passed: 0, begun: 0, bytes: 0, room, when: Instant::now(), asked: false });
    }

    /// `by` is at `name` in the folder of this plan.
    fn reached(&mut self, plan: usize, name: &str) {
        let by = self.plans[plan].by;
        for file in self.plans[plan].reached(name) {
            if let Some(s) = self.streams.iter_mut().find(|s| s.by == by && s.file == file) {
                s.passed.get_or_insert_with(Instant::now);
            }
        }
    }

    /// The next thing to fetch.
    fn next(&mut self) -> Option<Job> {
        if let Some(p) = self.plans.iter_mut().find(|p| !p.asked) {
            p.asked = true;
            return Some(Job::List(p.id, p.folder.clone()));
        }
        for i in 0..self.plans.len() {
            while let Some((file, mark)) = self.plans[i].next() {
                let (id, by) = (self.id(), self.plans[i].by);
                self.streams.push(Stream::new(id, by, file, mark));
            }
        }
        // In their order, but not twice for the same program while another one waits.
        let last = self.last;
        for other in [true, false] {
            for s in self.streams.iter_mut().filter(|s| s.passed.is_none() && (s.by != last) == other) {
                if let Some((i, length)) = s.next() {
                    self.last = s.by;
                    return Some(Job::Piece(s.id, s.file.clone(), s.mark, i, length));
                }
            }
        }
        None
    }

    /// Whether someone is between two files: the last one is there, and the next not asked for yet. A folder with more
    /// of it to come says so, for a moment; a copy window of theirs (`window`) for as long as one file may take to a slow disk.
    fn between_two(&self, window: impl Fn(u32) -> bool) -> bool {
        let more = |p: &Plan| p.list.as_ref().is_none_or(|l| p.passed < l.len());
        if self.plans.iter().any(|p| more(p) && p.when.elapsed() < STOPPED) {
            return true;
        }
        let read = self.plans.iter().map(|p| (p.by, p.when)).chain(self.seen.iter().map(|r| (r.by, r.at)));
        read.filter(|(_, at)| at.elapsed() < OVER).any(|(by, _)| window(by))
    }

    fn forget_old(&mut self) {
        self.plans.retain(|p| p.when.elapsed() < OVER);
        self.streams.retain(|s| s.when.elapsed() < OVER && s.passed.is_none_or(|t| t.elapsed() < PASSED));
    }
}

impl Ahead {
    /// The program `by` asks for `length` bytes of a file: all of it, as a rule.
    pub fn asked(&self, mount: &Arc<Mount>, file: &str, mark: Mark, length: u64, by: u32) {
        let mut s = lock(&self.state);
        let whole = s.note(file, mark.size, length, by);
        // One that has changed since is of no use: it goes when the file is closed.
        if let Some(s) = s.streams.iter_mut().find(|s| s.by == by && s.file == file && s.mark == mark) {
            s.is_asked();
        }
        match s.plans.iter().position(|p| p.by == by && same(&p.folder, parent(file))) {
            Some(i) => s.reached(i, name_of(file)),
            None if whole => s.plan(file, by),
            None => {}
        }
        while s.threads < THREADS && !(s.plans.is_empty() && s.streams.is_empty()) {
            let m = mount.clone();
            if std::thread::Builder::new().name("files-ahead".into()).stack_size(256 * 1024).spawn(move || m.ahead.run(&m)).is_err() {
                break;
            }
            s.threads += 1;
        }
        drop(s);
        self.wake.notify_all();
    }

    /// What was fetched ahead of the piece of `file` that `from` is in, waited
    /// for when it is on its way.
    pub fn piece(&self, file: &str, by: u32, from: u64) -> Option<Vec<u8>> {
        let mut s = lock(&self.state);
        loop {
            let of = s.streams.iter_mut().find(|s| s.by == by && s.file == file && s.asked)?;
            match of.take(from / PIECE) {
                Taken::Bytes(b) => return Some(b),
                Taken::Not => return None,
                Taken::Soon => s = self.wake.wait_timeout(s, OVER).unwrap_or_else(|e| e.into_inner()).0,
            }
        }
    }

    /// The program `by` closes a file. (Explorer opens and closes each one
    /// once before it reads it; what was fetched for it stays.)
    pub fn closed(&self, file: &str, by: u32) {
        lock(&self.state).streams.retain(|s| s.by != by || s.file != file || !s.asked);
    }

    /// Whether a copy from here goes on, though nothing of it may be on its way at this moment.
    pub fn goes_on(&self) -> bool {
        lock(&self.state).between_two(cancelled::copies_now)
    }

    pub fn stop(&self) {
        self.wake.notify_all();
    }

    fn run(&self, mount: &Arc<Mount>) {
        while let Some(job) = self.job(mount) {
            match job {
                Job::List(id, folder) => {
                    let all = cloud::list_here(&mount.full(&folder)).unwrap_or_default();
                    let all = all.into_iter().filter(|h| !h.folder());
                    let all: Vec<_> = all.map(|h| (h.is_away() && h.in_step(), Next { mark: Mark { size: h.size, time: h.time }, name: h.name })).collect();
                    let mut s = lock(&self.state);
                    if let Some(i) = s.plans.iter().position(|p| p.id == id) {
                        let p = &mut s.plans[i];
                        let (order, next) = follow(all, p.first.1.as_deref(), &p.first.0, p.order);
                        (p.order, p.list) = (order, Some(next));
                        // It has gone on meanwhile.
                        let now = p.now.clone();
                        s.reached(i, &now);
                    }
                }
                Job::Piece(id, file, mark, i, length) => {
                    let bytes = mount.piece(&file, mark, i * PIECE, length);
                    if let Some(s) = lock(&self.state).streams.iter_mut().find(|s| s.id == id) {
                        s.came(i, bytes);
                    }
                }
            }
            self.wake.notify_all();
        }
    }

    /// What to do next, waited for. `None` when nobody copies any more.
    fn job(&self, mount: &Mount) -> Option<Job> {
        let mut s = lock(&self.state);
        loop {
            s.forget_old();
            if mount.closing() || (s.plans.is_empty() && s.streams.is_empty()) {
                s.threads -= 1;
                return None;
            }
            if let Some(job) = s.next() {
                return Some(job);
            }
            s = self.wake.wait_timeout(s, OVER / 5).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// What someone reads next who read `now`, and `before` just before it: the
/// order they go in, and the files that come after in it. Each file says
/// whether it is still to be fetched. `was`: the order until now, for a
/// folder they have read only one file of.
fn follow(mut all: Vec<(bool, Next)>, before: Option<&str>, now: &str, was: (Order, bool)) -> ((Order, bool), Vec<Next>) {
    let at = |all: &[(bool, Next)], name: &str| all.iter().position(|(_, n)| same(&n.name, name)).map(|i| i as i64);
    let mut best = was;
    if let Some(before) = before {
        // In the right order the two are beside each other, or nearly, when some were not wanted.
        let mut nearest = i64::MAX;
        for order in [was.0, Order::Listed, Order::Name, Order::Time] {
            let mut sorted = all.clone();
            sort(&mut sorted, order);
            let (Some(a), Some(b)) = (at(&sorted, before), at(&sorted, now)) else { continue };
            if a != b && (b - a).abs() < nearest {
                nearest = (b - a).abs();
                best = (order, b < a);
            }
        }
    }
    sort(&mut all, best.0);
    if best.1 {
        all.reverse();
    }
    let from = at(&all, now).map_or(0, |i| i as usize + 1);
    let next = all.drain(from..).filter(|(away, n)| *away && n.mark.size > 0).map(|(_, n)| n).collect();
    (best, next)
}

fn sort(all: &mut [(bool, Next)], order: Order) {
    match order {
        // The disk goes by the names in capitals.
        Order::Listed => all.sort_by_cached_key(|(_, n)| n.name.to_uppercase()),
        Order::Name => {
            // Made once: the comparison wants them as Windows does, with a 0 at the end.
            let mut keyed: Vec<(Vec<u16>, (bool, Next))> = all.iter().map(|f| (wide(&f.1.name), f.clone())).collect();
            // SAFETY: both end with a 0.
            keyed.sort_by(|(a, _), (b, _)| match unsafe { StrCmpLogicalW(a.as_ptr(), b.as_ptr()) } {
                0 => Cmp::Equal,
                n if n < 0 => Cmp::Less,
                _ => Cmp::Greater,
            });
            keyed.into_iter().zip(all).for_each(|((_, f), to)| *to = f);
        }
        Order::Time => all.sort_by_key(|(_, n)| n.mark.time),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(all: &[(&str, i64)]) -> Vec<(bool, Next)> {
        all.iter().map(|(n, t)| (true, Next { name: n.to_string(), mark: Mark { size: 1000, time: *t } })).collect()
    }

    fn next(all: &[(&str, i64)], before: &str, now: &str) -> ((Order, bool), Vec<String>) {
        let (o, n) = follow(files(all), Some(before), now, Default::default());
        (o, n.into_iter().map(|n| n.name).collect())
    }

    const SOME: &[(&str, i64)] = &[("photo 1.jpg", 50), ("photo 10.jpg", 20), ("photo 2.jpg", 40), ("photo 3.jpg", 10), ("photo 4.jpg", 30)];

    #[test]
    fn it_finds_the_order_someone_goes_in() {
        // As the disk has them: 1, 10, 2, 3, 4.
        assert_eq!(next(SOME, "photo 1.jpg", "photo 10.jpg"), ((Order::Listed, false), vec!["photo 2.jpg".into(), "photo 3.jpg".into(), "photo 4.jpg".into()]));
        // As Explorer shows them: 1, 2, 3, 4, 10.
        assert_eq!(next(SOME, "photo 1.jpg", "photo 2.jpg"), ((Order::Name, false), vec!["photo 3.jpg".into(), "photo 4.jpg".into(), "photo 10.jpg".into()]));
        // The newest first: 1, 2, 4, 10, 3.
        assert_eq!(next(SOME, "photo 2.jpg", "photo 4.jpg"), ((Order::Time, true), vec!["photo 10.jpg".into(), "photo 3.jpg".into()]));
        // The other way round.
        assert_eq!(next(SOME, "photo 4.jpg", "photo 3.jpg"), ((Order::Listed, true), vec!["photo 2.jpg".into(), "photo 10.jpg".into(), "photo 1.jpg".into()]));
    }

    #[test]
    fn the_next_folder_is_gone_through_as_the_last_one_was() {
        let (o, n) = follow(files(SOME), None, "photo 4.jpg", (Order::Time, true));
        assert_eq!(o, (Order::Time, true));
        assert_eq!(n.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["photo 10.jpg", "photo 3.jpg"]);
    }

    #[test]
    fn a_copy_between_two_files_is_not_over() {
        let mut s = State::default();
        assert!(!s.between_two(|_| true), "nobody has read anything");
        // One file read to its end: only a copy window tells that there is more to come.
        s.note("a\\1.jpg", 10, 10, 7);
        assert!(s.between_two(|by| by == 7) && !s.between_two(|_| false));
        s.note("a\\2.jpg", 10, 10, 7);
        s.plan("a\\2.jpg", 7);
        s.plans[0].list = Some(vec![Next { name: "3.jpg".into(), mark: Mark { size: 10, time: 0 } }]);
        assert!(s.between_two(|_| false), "3.jpg is still to come");
        s.reached(0, "3.jpg");
        assert!(!s.between_two(|_| false), "that was the last one");
    }

    #[test]
    fn what_is_here_already_or_empty_is_left_out() {
        let mut all = files(SOME);
        all[2].0 = false;
        all[3].1.mark.size = 0;
        let (_, n) = follow(all, Some("photo 1.jpg"), "photo 10.jpg", Default::default());
        assert_eq!(n.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["photo 4.jpg"]);
        // One that is not there any more: everything is still to come.
        assert_eq!(follow(files(SOME), None, "gone.jpg", Default::default()).1.len(), 5);
    }
}
