//! A phone's screen in a window of our own program (the app's crate,
//! src/apps/screen). It is asked first, and scrcpy is the way out for a phone it
//! cannot show (screen.rs).
//!
//! The two speak in lines. What is to be done goes to its stdin: `front`, `way
//! <serial>` when its phone is reached in another way than before, `gone`,
//! `sound off` and `sound on`, `close`. How it goes comes from its stdout
//! ([`Line`]), and what it says to stderr is for the log. One that was started
//! before anybody asked waits for `go` first ([`Ready`]). Its stdin ends with
//! this program, however that ends, and then it closes its window itself: so it
//! is not tied to this one as scrcpy is, which would leave it no time to give
//! the phone back as it was. Nor to bring files to their end that are on their
//! way as the window is closed.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{keeps_ending, lock, News, One, Place, Screens};
use crate::adb::{self, State};
use crate::log;

/// What became of a window.
pub(super) enum Went {
    /// It is over, with what a person has to know of it, if anything.
    Over(Option<String>),
    /// This phone is scrcpy's to show: where its picture was, if there was one,
    /// and whether the window is to come to the front.
    ToScrcpy { at: Option<Place>, front: bool },
}

/// So often in a row our program could not show a phone. It is not asked about
/// that one any more then, as long as this program runs: each time is a wait.
const ENOUGH: u32 = 2;

/// A phone whose cable was just put in gives no answer through it for a moment, each time. Longer than this, and it does not work.
const PLUGGED_IN: Duration = Duration::from_secs(6);

/// This soon after somebody looked at the phones, one that is only found now is looked at too.
const JUST_NOW: Duration = Duration::from_secs(3);
/// For so many phones at most our program is started before anybody asks.
const FOR_SO_MANY: usize = 3;
/// One that nobody asks for ends by itself (`READY_FOR` in src/apps/screen/mod.rs), and has by then.
const HAS_ENDED: Duration = Duration::from_secs(25);
/// A phone whose desktop is over still has that to clear away for so long.
const CLEARS_AWAY: Duration = Duration::from_secs(10);
/// So often a phone is reached for that its window has lost.
const AGAIN: Duration = Duration::from_secs(2);

/// Our program for a phone whose window nobody has asked for yet. Most of what
/// a first picture takes is the start of the phone's half, which nothing makes
/// shorter but an early start: so that is done while somebody still looks for
/// the button. It ends by itself when nobody asks for a while.
pub(super) struct Ready {
    child: Child,
    ear: ChildStdin,
    serial: String,
}

impl Ready {
    /// It hears no more, and ends.
    fn go_away(self) {
        let Ready { mut child, ear, .. } = self;
        drop(ear);
        let _ = std::thread::Builder::new().name("phone-screen-end".into()).spawn(move || child.wait());
    }
}

/// What the program says.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// The first picture is on the screen, and where.
    Open(Option<Place>),
    Moved(Place),
    /// The connection to the phone went. The window stays, and the program asks for the phone.
    Lost,
    Back,
    /// A sentence for the person.
    Problem(String),
    /// The window is closed, and files that were on their way still are.
    Closed,
    /// How it went with some that arrived after that, in a sentence too.
    Done(String),
}

impl Line {
    fn parse(text: &str) -> Option<Line> {
        let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
        Some(match word {
            "open" => Line::Open(Place::parse(rest)),
            "moved" => Line::Moved(Place::parse(rest)?),
            "lost" => Line::Lost,
            "back" => Line::Back,
            "problem" if !rest.is_empty() => Line::Problem(rest.to_string()),
            "closed" => Line::Closed,
            "done" if !rest.is_empty() => Line::Done(rest.to_string()),
            _ => return None,
        })
    }
}

/// What it says, until it ends.
fn lines(child: &mut Child) -> impl Iterator<Item = Line> + Send + 'static {
    let all = child.stdout.take().into_iter().flat_map(|says| BufReader::new(says).split(b'\n').map_while(Result::ok));
    all.filter_map(|line| Line::parse(String::from_utf8_lossy(&line).trim_end()))
}

/// How one run of it went.
struct Ran {
    /// Its first picture was there.
    opened: bool,
    /// Where it was last.
    at: Option<Place>,
    /// What it ended with, and whether somebody ended it.
    code: Option<i32>,
    forced: bool,
}

/// What comes after a run.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Nothing,
    /// It was ready no more, although it seemed so.
    Another,
    Again,
    Scrcpy,
}

/// By what it ended with (`End` in src/apps/screen/mod.rs: 0 is closed, 2 a
/// phone that did not come back, 3 one it cannot show, 4 that it was started
/// too early to be of use now). `forced`: somebody ended it, like a person in
/// the Task Manager. `opened`: its picture was there. `again`: it had fallen
/// over once before.
fn next(code: Option<i32>, forced: bool, opened: bool, again: bool) -> Next {
    match code {
        Some(0 | 2) => Next::Nothing,
        Some(4) => Next::Another,
        Some(3) => Next::Scrcpy,
        _ if !opened => Next::Scrcpy,
        _ if forced => Next::Nothing,
        _ if again => Next::Scrcpy,
        _ => Next::Again,
    }
}

/// Whether somebody ended it: the Task Manager gives a program the number 1 for
/// that, and a Mac's Force Quit a signal. One that falls over ends in other ways.
fn by_force(how: &ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        matches!(how.signal(), Some(2 | 9 | 15))
    }
    #[cfg(not(unix))]
    {
        how.code() == Some(1)
    }
}

/// Reaches for a phone as long as it is `away`: at once, and then once in `every` so long.
fn until_back(away: impl Fn() -> bool, reach: impl Fn(), every: Duration) {
    while away() {
        let t = Instant::now();
        reach();
        while t.elapsed() < every && away() {
            std::thread::sleep(every / 40);
        }
    }
}

impl One {
    /// Its phone is away. Whether somebody has to begin to reach for it.
    fn lost(&mut self) -> bool {
        self.away = true;
        !std::mem::replace(&mut self.called, true)
    }

    /// Whether it still is. Who reaches for it asks this, and stops when it is not.
    fn still_away(&mut self) -> bool {
        self.called &= self.away;
        self.away
    }

    /// A line for our program, when it is that. One that does not hear it has ended.
    pub(super) fn tell(&mut self, line: &str) {
        let Some(ear) = &mut self.ear else { return };
        if ear.write_all(format!("{line}\n").as_bytes()).is_err() {
            self.ear = None;
        }
    }
}

impl Screens {
    /// One phone's window from beginning to end, as our program shows it.
    pub(super) fn own(self: &Arc<Self>, id: &str, name: &str, room: Option<Place>) -> Went {
        // Asked for just now it comes to the front. When it comes back by itself, somebody may be typing elsewhere.
        let (mut at, mut front, mut again) = (None, true, false);
        loop {
            let refused = lock(&self.refused).get(id).copied().unwrap_or(0);
            let Some(exe) = program(&self.bin).filter(|_| refused < ENOUGH) else { return Went::ToScrcpy { at, front } };
            let Some(serial) = self.phones.serial_of(id) else {
                return Went::Over((!again).then(|| format!("{name} is not connected.")));
            };
            log!("screen: {id} {}", if adb::by_wifi(&serial) { "over Wi-Fi" } else { "by cable" });
            let slot = lock(&self.all).get(id).map_or(0, |one| one.slot);
            let asked = asked_for(at, room, slot, (self.hands.plays)(), front);
            let child = match self.start_own(id, name, &exe, asked, serial) {
                Ok(c) => c,
                Err(e) => {
                    log!("screen: our program did not start: {e}");
                    return Went::ToScrcpy { at, front };
                }
            };
            let ran = self.follow_own(id, name, child, front);
            if self.is_over(id) {
                return Went::Over(None);
            }
            at = ran.at.or(at);
            log!("screen: {id}: ended ({:?}{})", ran.code, if ran.opened { "" } else { ", before its first picture" });
            match next(ran.code, ran.forced, ran.opened, again) {
                Next::Nothing => return Went::Over(None),
                Next::Another => continue,
                Next::Again => (front, again) = (false, true),
                Next::Scrcpy => {
                    // A phone that has gone is no phone it cannot show.
                    if self.phones.serial_of(id).is_some() {
                        *lock(&self.refused).entry(id.to_string()).or_default() += 1;
                    }
                    log!("screen: {id}: scrcpy's turn");
                    (self.told)(id, News::Changed);
                    return Went::ToScrcpy { at, front: front && !ran.opened };
                }
            }
            (self.told)(id, News::Changed);
        }
    }

    fn start_own(&self, id: &str, name: &str, exe: &Path, asked: Vec<String>, serial: String) -> std::io::Result<Child> {
        let (child, ear) = match self.ready_one(id, &serial, &asked) {
            Some(it) => it,
            None => {
                let mut args = arguments(&serial, name, [&self.bin, &self.settings]);
                args.extend(asked.into_iter().map(OsString::from));
                self.spawn(exe, args)?
            }
        };
        let pid = child.id();
        // The click that opens it was this program's, and it opens a window of its own.
        (self.hands.allow)(pid);
        self.set(id, |one| {
            (one.pid, one.ear, one.way) = (Some(pid), Some(ear), Some(serial));
            // Said while it was being started.
            if one.quiet {
                one.tell("sound off");
            }
            if one.over {
                one.tell("close");
            }
        });
        self.look();
        Ok(child)
    }

    /// Starts our program. What it says for the log is read from then on.
    fn spawn(&self, exe: &Path, args: Vec<OsString>) -> std::io::Result<(Child, ChildStdin)> {
        let mut cmd = Command::new(exe);
        cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: a build for developers is a program of the console
        }
        #[cfg(target_os = "macos")]
        crate::mac::alone(&mut cmd);
        let mut child = cmd.spawn()?;
        let ear = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
        if let Some(says) = child.stderr.take() {
            let read = move || {
                for line in BufReader::new(says).split(b'\n').map_while(Result::ok) {
                    log!("screen: {}", String::from_utf8_lossy(&line).trim_end());
                }
            };
            std::thread::Builder::new().name("phone-screen-says".into()).spawn(read)?;
        }
        Ok((child, ear))
    }

    /// Somebody looks at the phones, and may ask for one's screen in a moment.
    /// Not on the thread that has them on the screen: a program takes a moment to start.
    pub fn looked_at(self: &Arc<Self>) {
        *lock(&self.looked) = Some(Instant::now());
        let me = self.clone();
        let _ = std::thread::Builder::new().name("phone-screen-ready".into()).spawn(move || me.get_ready());
    }

    /// While somebody does, our program is started for each phone that has no window.
    pub(super) fn get_ready(self: &Arc<Self>) {
        if !lock(&self.looked).is_some_and(|t| t.elapsed() < JUST_NOW) {
            return;
        }
        let Some(exe) = program(&self.bin) else { return };
        let mut some = false;
        for phone in self.phones.list().into_iter().filter(|k| k.state == State::Ready).take(FOR_SO_MANY) {
            if lock(&self.all).contains_key(&phone.id) || lock(&self.refused).contains_key(&phone.id) {
                continue;
            }
            let mut ready = lock(&self.ready);
            // Asked here, or one could be started just as its desktop opens ([`Self::send_away`]).
            if self.has_a_desktop(&phone.id) {
                continue;
            }
            let there = |r: &mut Ready| r.serial == phone.serial && matches!(r.child.try_wait(), Ok(None));
            if ready.get_mut(&phone.id).is_some_and(there) {
                continue;
            }
            let mut args = arguments(&phone.serial, &phone.name, [&self.bin, &self.settings]);
            args.push("--ready".into());
            let old = match self.spawn(&exe, args) {
                Ok((child, ear)) => {
                    some = true;
                    ready.insert(phone.id, Ready { child, ear, serial: phone.serial })
                }
                Err(e) => {
                    log!("screen: our program did not start: {e}");
                    return;
                }
            };
            old.into_iter().for_each(Ready::go_away);
        }
        if some {
            // Somebody has to ask how it ended, or the system keeps it in its list.
            let me = self.clone();
            let _ = std::thread::Builder::new().name("phone-screen-rest".into()).spawn(move || {
                std::thread::sleep(HAS_ENDED);
                lock(&me.ready).retain(|_, one| matches!(one.child.try_wait(), Ok(None)));
            });
        }
    }

    /// Its desktop is open on this computer or on its way, or was a moment ago: it has enough to do.
    fn has_a_desktop(&self, id: &str) -> bool {
        lock(&self.desktops).get(id).is_some_and(|over| over.is_none_or(|t| t.elapsed() < CLEARS_AWAY))
    }

    /// The one that is ready for this phone, told what was `asked` for. Not one
    /// that reached the phone in another way than it is reached now.
    fn ready_one(&self, id: &str, serial: &str, asked: &[String]) -> Option<(Child, ChildStdin)> {
        let mut one = lock(&self.ready).remove(id)?;
        let go = format!("go\t{}\n", asked.join("\t"));
        if one.serial == serial && matches!(one.child.try_wait(), Ok(None)) && one.ear.write_all(go.as_bytes()).is_ok() {
            return Some((one.child, one.ear));
        }
        one.go_away();
        None
    }

    /// The one that is ready for this phone, if there is one, is told to end.
    pub(super) fn send_away(&self, id: &str) {
        let one = lock(&self.ready).remove(id);
        one.into_iter().for_each(Ready::go_away);
    }

    /// All that are ready are told to end: their ears are closed here.
    pub(super) fn unasked(&self) -> Vec<Child> {
        lock(&self.ready).drain().map(|(_, one)| one.child).collect()
    }

    /// Hears what it says until it ends. `front`: its window is to come to the front once it is there.
    fn follow_own(self: &Arc<Self>, id: &str, name: &str, mut child: Child, front: bool) -> Ran {
        let (pid, began) = (child.id(), Instant::now());
        let (mut opened, mut at) = (false, None);
        // Since when the connection holds, and how often in a row it did only for a moment.
        let (mut since, mut soon) = (began, 0);
        let mut lines = lines(&mut child);
        let how = loop {
            match lines.next() {
                None => break child.wait().map_or((None, false), |how| (how.code(), by_force(&how))),
                Some(Line::Open(there)) => {
                    log!("screen: {id}: there after {} ms", began.elapsed().as_millis());
                    (opened, at, since) = (true, there, Instant::now());
                    if front {
                        (self.hands.to_front)(pid);
                    }
                    self.set(id, |one| one.there = true);
                    lock(&self.refused).remove(id);
                    (self.told)(id, News::Changed);
                    self.beside(id);
                    self.cables();
                }
                Some(Line::Moved(there)) => at = Some(there),
                Some(Line::Lost) => {
                    self.call_back(id);
                    soon = if since.elapsed() < Duration::from_secs(10) { soon + 1 } else { 0 };
                    if soon == 3 {
                        let wifi = lock(&self.all).get(id).and_then(|one| one.way.as_deref().map(adb::by_wifi));
                        (self.told)(id, News::Problem(keeps_ending(name, wifi.unwrap_or(false))));
                    }
                }
                Some(Line::Back) => {
                    since = Instant::now();
                    self.set(id, |one| one.away = false);
                }
                Some(Line::Problem(what)) => (self.told)(id, News::Problem(what)),
                Some(Line::Done(how)) => (self.told)(id, News::Done(how)),
                Some(Line::Closed) => {
                    self.carries_on(id, lines, child);
                    break (Some(0), false);
                }
            }
        };
        self.set(id, |one| (one.pid, one.ear, one.way, one.there, one.away) = (None, None, None, false, false));
        Ran { opened, at, code: how.0, forced: how.1 }
    }

    /// The window is closed, and another one of this phone may be opened. The program ends once the files that were on
    /// their way have arrived, and says how that went.
    fn carries_on(self: &Arc<Self>, id: &str, lines: impl Iterator<Item = Line> + Send + 'static, mut child: Child) {
        log!("screen: {id}: files are still on their way");
        let (me, id) = (self.clone(), id.to_string());
        let _ = std::thread::Builder::new().name("phone-screen-files".into()).spawn(move || {
            for line in lines {
                if let Line::Done(how) = line {
                    (me.told)(&id, News::Done(how));
                }
            }
            let _ = child.wait();
        });
    }

    /// Reaches for the phone of a window that has lost it, until that says it is back. adb does this by itself for some of
    /// them only, and not often; and a Samsung breaks also the next connection, some seconds after its cable went.
    fn call_back(self: &Arc<Self>, id: &str) {
        let mut begin = false;
        self.set(id, |one| begin = one.lost());
        if !begin {
            return;
        }
        let (me, own) = (self.clone(), id.to_string());
        let work = move || {
            let away = || lock(&me.all).get_mut(&own).is_some_and(One::still_away);
            until_back(away, || me.phones.call_now(&own), AGAIN);
        };
        if std::thread::Builder::new().name("phone-screen-lost".into()).spawn(work).is_err() {
            self.set(id, |one| one.called = false);
        }
    }

    /// Phones came or went: each program hears by which way its own is reached now.
    pub(super) fn look(&self) {
        let ours: Vec<String> = lock(&self.all).iter().filter(|(_, one)| one.ear.is_some()).map(|(id, _)| id.clone()).collect();
        for id in ours {
            let way = self.phones.serial_of(&id);
            let mut new = false;
            self.set(&id, |one| {
                new = one.way != way;
                if new {
                    one.tell(&way.as_ref().map_or("gone".to_string(), |s| format!("way {s}")));
                    one.way = way;
                }
            });
            if new {
                self.beside(&id);
            }
        }
    }

    /// A window goes over Wi-Fi although its phone's cable is in. Whoever put
    /// that in sees no difference and does not know why, so it is said: once
    /// for each window.
    pub(super) fn cables(self: &Arc<Self>) {
        let by_wifi = |one: &One| one.there && one.way.as_deref().is_some_and(adb::by_wifi);
        let slow: Vec<String> = lock(&self.all).iter().filter(|(_, one)| by_wifi(one) && !one.cable).map(|(id, _)| id.clone()).collect();
        for id in slow.into_iter().filter(|id| self.phones.bad_cable(id).is_some()) {
            self.set(&id, |one| one.cable = true);
            let me = self.clone();
            let _ = std::thread::Builder::new().name("phone-cable".into()).spawn(move || {
                std::thread::sleep(PLUGGED_IN);
                let still = lock(&me.all).get(&id).is_some_and(by_wifi);
                match (me.phones.bad_cable(&id).filter(|_| still), me.phones.find(&id)) {
                    (Some(how), Some(phone)) => (me.told)(&id, News::Problem(of_the_cable(&phone.name, how))),
                    _ => me.set(&id, |one| one.cable = false),
                }
            });
        }
    }

    /// A phone on the cable is reached for over Wi-Fi too: when the cable is
    /// pulled, the window goes on there without waiting for that.
    fn beside(&self, id: &str) {
        let way = lock(&self.all).get(id).and_then(|one| one.way.clone());
        if let Some(way) = way {
            self.phones.beside(id, &way);
        }
    }
}

/// What is wrong with a phone's cable that is in.
fn of_the_cable(name: &str, how: State) -> String {
    match how {
        State::Unauthorized => format!("{name} is plugged in, but hasn't allowed this computer yet. Unlock it and tap “Allow”."),
        _ => format!("{name} is plugged in, but the cable isn't working. Unplug it and plug it in again."),
    }
}

/// Its command line, which `Args::parse` in src/apps/screen/mod.rs reads.
/// `folders`: of what the app brings along, and of its settings.
fn arguments(serial: &str, name: &str, folders: [&Path; 2]) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec!["--serial".into(), serial.into(), "--name".into(), name.into()];
    a.extend(["--bin".into(), folders[0].into(), "--settings".into(), folders[1].into()]);
    a
}

/// The rest of it, which is known when somebody asks for the window.
fn asked_for(at: Option<Place>, room: Option<Place>, slot: usize, sound: bool, front: bool) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    if let Some(at) = at {
        a.extend(["--at".into(), at.to_string()]);
    } else if let Some(room) = room {
        a.extend(["--room".into(), room.to_string(), "--slot".into(), slot.to_string()]);
    }
    a.extend((!sound).then(|| "--no-sound".into()));
    a.extend((!front).then(|| "--behind".into()));
    a
}

/// Our program, which lies beside scrcpy and adb. Linux has none.
#[cfg(not(target_os = "macos"))]
fn program(bin: &Path) -> Option<PathBuf> {
    Some(bin.join("openandroiddex-screen.exe")).filter(|exe| exe.is_file())
}

/// On a Mac it is an app of its own within the app, beside this one: that is
/// where the Dock and the menu bar have its name and its picture from.
#[cfg(target_os = "macos")]
fn program(_bin: &Path) -> Option<PathBuf> {
    // From Contents/Helpers/OpenAndroidDeXBar.app/Contents/MacOS/OpenAndroidDeXBar to Contents/Helpers.
    let helpers = std::env::current_exe().ok()?.ancestors().nth(4)?.to_path_buf();
    Some(helpers.join("Open Android DeX.app/Contents/MacOS/Open Android DeX")).filter(|exe| exe.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Place = Place { x: 10, y: 40, w: 300, h: 650 };

    #[test]
    fn what_our_program_says() {
        assert_eq!(Line::parse("open 10,40,300,650"), Some(Line::Open(Some(AT))));
        assert_eq!(Line::parse("open"), Some(Line::Open(None)), "in full screen it has no place to come back to");
        assert_eq!(Line::parse("moved 10,40,300,650"), Some(Line::Moved(AT)));
        assert_eq!((Line::parse("lost"), Line::parse("back")), (Some(Line::Lost), Some(Line::Back)));
        assert_eq!(Line::parse("problem Unplug it."), Some(Line::Problem("Unplug it.".into())));
        assert_eq!(Line::parse("closed"), Some(Line::Closed));
        assert_eq!(Line::parse("done Copied a.pdf."), Some(Line::Done("Copied a.pdf.".into())));
        for nothing in ["", "problem", "done", "moved", "moved x", "hello there"] {
            assert_eq!(Line::parse(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn what_comes_after_it_ended() {
        for opened in [false, true] {
            assert_eq!(next(Some(0), false, opened, false), Next::Nothing, "closed");
            assert_eq!(next(Some(2), false, opened, false), Next::Nothing, "the phone went, and nobody is surprised");
            assert_eq!(next(Some(3), false, opened, false), Next::Scrcpy, "it cannot show this phone");
        }
        assert_eq!(next(Some(4), false, false, false), Next::Another, "nobody had asked for it in time");
        for ended in [Some(1), Some(101), Some(-1073741819), None] {
            assert_eq!(next(ended, false, false, false), Next::Scrcpy, "{ended:?}: gone before its first picture");
        }
        assert_eq!(next(Some(1), true, true, false), Next::Nothing, "somebody ended it, and it does not come back by itself");
        assert_eq!(next(Some(101), false, true, false), Next::Again, "it fell over");
        assert_eq!(next(Some(101), false, true, true), Next::Scrcpy, "and once more");
    }

    /// As a Samsung does it: the cable goes, and some seconds later the connection breaks that was made instead.
    #[test]
    fn a_phone_that_breaks_twice_is_reached_for_twice() {
        use std::cell::{Cell, RefCell};
        let one = RefCell::new(One::default());
        assert!(one.borrow_mut().lost());
        let tries = Cell::new(0);
        let away = || one.borrow_mut().still_away();
        let every = Duration::from_millis(40);
        // The first time it does not answer, and the second time it is back, for a moment only: nobody has looked yet.
        let reach = || {
            tries.set(tries.get() + 1);
            if tries.get() == 2 {
                one.borrow_mut().away = false;
                assert!(!one.borrow_mut().lost(), "who reaches for it still does");
            }
            one.borrow_mut().away &= tries.get() < 3;
        };
        let t = Instant::now();
        until_back(away, reach, every);
        assert_eq!(tries.get(), 3);
        assert!(t.elapsed() >= every * 2, "not without a pause");
        // Everybody has seen that it is back. When it breaks now, somebody has to begin again, and at once.
        assert!(one.borrow_mut().lost());
        let t = Instant::now();
        until_back(away, || one.borrow_mut().away = false, Duration::from_secs(60));
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_our_program_is_told() {
        let folders = [Path::new("C:\\a b\\bin"), Path::new("C:\\s")];
        let line = |at, room, sound, front| {
            let mut all = arguments("R5", "Tom's A13", folders);
            all.extend(asked_for(at, room, 2, sound, front).into_iter().map(OsString::from));
            all.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join("|")
        };
        let whose = "--serial|R5|--name|Tom's A13|--bin|C:\\a b\\bin|--settings|C:\\s";
        assert_eq!(line(None, Some(Place { x: 0, y: 0, w: 1920, h: 1032 }), true, true), format!("{whose}|--room|0,0,1920,1032|--slot|2"));
        assert_eq!(line(Some(AT), Some(AT), false, false), format!("{whose}|--at|10,40,300,650|--no-sound|--behind"), "it goes where it was");
        assert_eq!(line(None, None, true, true), whose);
    }

    /// The two halves of the talk are in two crates. Their words are the same.
    #[test]
    fn the_program_knows_these_words() {
        let theirs = include_str!("../../../open-android-dex-tauri/src-tauri/src/apps/screen/mod.rs");
        for word in ["--serial", "--name", "--bin", "--settings", "--at", "--room", "--slot", "--no-sound", "--behind", "--ready"] {
            assert!(theirs.contains(&format!("\"{word}\" =>")), "{word}");
        }
        for word in ["Some(\"go\")", "(\"front\", \"\")", "(\"way\", ", "(\"gone\", \"\")", "(\"sound\", \"off\")", "(\"sound\", \"on\")", "(\"close\", \"\")"] {
            assert!(theirs.contains(word), "{word}");
        }
    }
}
