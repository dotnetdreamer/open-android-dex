//! A phone's own screen in a window of this computer, to look at and to use
//! with mouse and keyboard (doc/phone-screen.md).
//!
//! The window is another program's, one for each phone, and that program is gone
//! with it: our own (screen/own.rs), or scrcpy, which the app brings along for
//! its desktop, for a phone ours cannot show. Both lie beside this one. So here
//! is only what starts them, reads what they say, and knows what to do when they
//! end: this program stays as small as it is.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, PipeReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::adb;
use crate::json::Json;
use crate::log;
use crate::phones::Phones;
use crate::place::place_for;
pub use crate::place::At as Place;

mod own;

/// How a phone's window stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Standing {
    #[default]
    Closed,
    /// On its way: a phone takes two or three seconds for its first picture.
    Opening,
    Open,
}

/// What there is to tell of a phone's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// It stands in another way than before ([`Screens::standing`]).
    Changed,
    /// Something a person has to know, in a sentence for them.
    Problem(String),
    /// Files arrived after the window was closed, or did not: how it went, in a sentence too.
    Done(String),
}

/// What only the system itself can do with another program and its window. Each is told the program's number.
pub struct Hands {
    /// Ties it to this program: it must not go on without it.
    pub tie: fn(&Child),
    /// Lets it bring its own window to the front, as this program may after a click.
    pub allow: fn(u32),
    /// Whether its window is on the screen.
    pub is_there: fn(u32) -> bool,
    pub to_front: fn(u32),
    /// Where the picture in its window is.
    pub place: fn(u32) -> Option<Place>,
    /// Has it close, as a click on its cross does.
    pub close: fn(u32),
    /// Ends it, whatever it is doing.
    pub kill: fn(u32),
    /// Whether this computer has anything to play sound with, as far as that is known.
    pub plays: fn() -> bool,
}

/// One phone's window.
#[derive(Default)]
struct One {
    /// The program that shows it, while it runs.
    pid: Option<u32>,
    /// Its window is on the screen.
    there: bool,
    /// Which of the places side by side it has: 0 is the middle.
    slot: usize,
    /// It is to end, and not to come back.
    over: bool,
    /// Our own program's: where it is told what to do.
    ear: Option<ChildStdin>,
    /// The adb serial our program was last told, and `None` when that was "gone".
    way: Option<String>,
    /// Its phone is away, and somebody reaches for that ([`Screens::call_back`]).
    away: bool,
    called: bool,
    /// It was told that this phone's cable is in and brings nothing.
    cable: bool,
    /// The phone's desktop has its sound: our program does without as long.
    quiet: bool,
    /// scrcpy's: it sends the phone's sound.
    sounds: bool,
    /// The phone's desktop is about to send that: this window waits for it, and then has none.
    yields: bool,
    /// Closed by this program to open once more, and where it was.
    anew: Option<Option<Place>>,
}

pub struct Screens {
    all: Mutex<HashMap<String, One>>,
    phones: Arc<Phones>,
    /// Where the app keeps what it brings along: scrcpy, its half for the phone, adb.
    bin: PathBuf,
    /// Where the app keeps its settings.
    settings: PathBuf,
    hands: Hands,
    told: Box<dyn Fn(&str, News) + Send + Sync>,
    /// How often in a row our own program could not show a phone.
    refused: Mutex<HashMap<String, u32>>,
    /// Our own program for a phone whose window nobody has asked for yet, and when somebody looked at the phones last.
    ready: Mutex<HashMap<String, own::Ready>>,
    looked: Mutex<Option<Instant>>,
    /// The phones with a desktop on this computer, and since when it is over.
    desktops: Mutex<HashMap<String, Option<Instant>>>,
}

/// How scrcpy ended.
enum End {
    /// By its cross, or by this program.
    Closed,
    /// The phone went, in the middle of it.
    Gone,
    /// This computer could not play its sound, and scrcpy then ends altogether.
    Mute,
    /// It never came to a picture: what it said last.
    Failed(String),
}

/// What scrcpy has said so far.
#[derive(Default)]
struct Said {
    last: VecDeque<String>,
    /// The first picture has come. On a Mac this is known only when scrcpy has ended by itself: there it holds back what
    /// it says to a pipe, all but its warnings and errors.
    picture: bool,
    /// Where its window was when the phone went.
    went_at: Option<Place>,
    /// There is no more to read.
    whole: bool,
}

type Heard = Arc<Mutex<Said>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Screens {
    pub fn new(phones: Arc<Phones>, bin: PathBuf, settings: PathBuf, hands: Hands, told: Box<dyn Fn(&str, News) + Send + Sync>) -> Arc<Screens> {
        let me = Arc::new(Screens {
            all: Mutex::default(),
            phones,
            bin,
            settings,
            hands,
            told,
            refused: Mutex::default(),
            ready: Mutex::default(),
            looked: Mutex::default(),
            desktops: Mutex::default(),
        });
        let weak = Arc::downgrade(&me);
        me.phones.also(Box::new(move || {
            if let Some(me) = weak.upgrade() {
                me.look();
                me.cables();
                me.get_ready();
            }
        }));
        me
    }

    /// The window of the phone `id`, which is called `name`: opened, or brought
    /// to the front when it is open, for there is never a second one. `room` is
    /// what the computer's screen has for windows: all but its taskbar or menus.
    pub fn show(self: &Arc<Self>, id: &str, name: &str, room: Option<Place>) {
        {
            let mut all = lock(&self.all);
            if let Some(one) = all.get(id) {
                // One that is still on its way comes to the front when it is there.
                let (pid, ours) = (one.pid.filter(|_| one.there), one.ear.is_some());
                drop(all);
                if let Some(pid) = pid {
                    (self.hands.to_front)(pid);
                    if ours {
                        self.set(id, |one| one.tell("front"));
                    } else {
                        self.wake(id);
                    }
                }
                return;
            }
            let slot = (0..).find(|n| !all.values().any(|o| o.slot == *n)).unwrap_or(0);
            all.insert(id.to_string(), One { slot, ..One::default() });
        }
        (self.told)(id, News::Changed);
        let (me, own, name) = (self.clone(), id.to_string(), name.to_string());
        let work = move || {
            let problem = match me.own(&own, &name, room) {
                own::Went::Over(problem) => problem,
                own::Went::ToScrcpy { at, front } => me.run(&own, &name, room, at, front),
            };
            lock(&me.all).remove(&own);
            (me.told)(&own, News::Changed);
            if let Some(p) = problem {
                log!("screen: {own}: {p}");
                (me.told)(&own, News::Problem(p));
            }
        };
        if std::thread::Builder::new().name("phone-screen".into()).spawn(work).is_err() {
            lock(&self.all).remove(id);
        }
    }

    /// The desktop of a phone, called by its own number or by any adb serial of
    /// it, is about to send its sound to this computer, and heard twice is once
    /// too often. Our own program ends the sound alone. scrcpy cannot, so its
    /// window closes and opens again in its place, without.
    pub fn hush(&self, phone: &str) {
        let Some(id) = self.phones.id_of(phone) else { return };
        lock(&self.desktops).insert(id.clone(), None);
        // One that only waits for a click has a picture made on the phone that nobody will ask for now.
        self.send_away(&id);
        let (pid, there) = {
            let mut all = lock(&self.all);
            let Some(one) = all.get_mut(&id) else { return };
            one.quiet = true;
            one.tell("sound off");
            if one.pid.is_some() && !one.sounds {
                return;
            }
            one.yields = true;
            // One that has not started yet asks the phone first, and waits then.
            let Some(pid) = one.pid else { return };
            one.anew = Some(None);
            (pid, one.there)
        };
        log!("screen: {id}: once more without the sound, its desktop has it");
        if there {
            let at = (self.hands.place)(pid);
            self.set(&id, |one| one.anew = one.anew.map(|_| at));
            (self.hands.close)(pid);
        } else {
            (self.hands.kill)(pid);
        }
    }

    /// That desktop has ended, and the phone's sound is free: our own program has it again. scrcpy's window would have to
    /// close and open once more for it, in front of somebody who looks at it, and stays without. The phone may be away just
    /// now, for its cable is what the desktop ended with.
    pub fn unhush(&self, phone: &str) {
        let Some(id) = self.phones.id_of(phone) else { return };
        lock(&self.desktops).insert(id.clone(), Some(Instant::now()));
        self.set(&id, |one| {
            (one.quiet, one.yields) = (false, false);
            one.tell("sound on");
        });
    }

    /// Put to sleep by its own button, a phone leaves a black window. A click
    /// into it wakes the phone (openandroiddex-scrcpy/phone-wake.patch), and so
    /// does asking for its screen once more, which is what people do whose
    /// window is behind another. A phone that is awake takes no notice of this key.
    fn wake(&self, id: &str) {
        let Some(serial) = self.phones.serial_of(id) else { return };
        let _ = std::thread::Builder::new()
            .name("phone-wake".into())
            .spawn(move || adb::run(&serial, "input keyevent KEYCODE_WAKEUP", Duration::from_secs(5)));
    }

    pub fn standing(&self, id: &str) -> Standing {
        match lock(&self.all).get(id) {
            None => Standing::Closed,
            Some(one) if one.there => Standing::Open,
            Some(_) => Standing::Opening,
        }
    }

    /// The program that shows a phone, once its window is there.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn pid(&self, id: &str) -> Option<u32> {
        lock(&self.all).get(id).filter(|one| one.there).and_then(|one| one.pid)
    }

    /// A window is open or on its way. Phones are looked for as long: one whose
    /// cable is pulled may still be there over Wi-Fi.
    pub fn in_use(&self) -> bool {
        !lock(&self.all).is_empty()
    }

    /// Closes them all and waits for that. Our own program gives itself four and a half seconds when its phone or a driver
    /// holds it up; one that takes longer is ended, and waited for too: an installer that comes next needs its file.
    pub fn close_all(&self) {
        let running = |all: &HashMap<String, One>| all.values().filter_map(|one| one.pid).collect::<Vec<u32>>();
        let scrcpy: Vec<u32> = {
            let mut all = lock(&self.all);
            all.values_mut().for_each(|one| {
                one.over = true;
                one.tell("close");
            });
            all.values().filter(|one| one.ear.is_none()).filter_map(|one| one.pid).collect()
        };
        scrcpy.into_iter().for_each(self.hands.close);
        let mut unasked = self.unasked();
        let mut gone_in = |limit: Duration| {
            let t = Instant::now();
            loop {
                unasked.retain_mut(|p| matches!(p.try_wait(), Ok(None)));
                let left: Vec<u32> = running(&lock(&self.all)).into_iter().chain(unasked.iter().map(Child::id)).collect();
                if left.is_empty() && !self.in_use() || t.elapsed() > limit {
                    return left;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let left = gone_in(Duration::from_secs(5));
        if !left.is_empty() {
            log!("screen: {} did not close, and is ended", left.len());
            left.into_iter().for_each(self.hands.kill);
            gone_in(Duration::from_secs(2));
        }
    }

    fn is_over(&self, id: &str) -> bool {
        lock(&self.all).get(id).is_none_or(|one| one.over)
    }

    fn set(&self, id: &str, f: impl FnOnce(&mut One)) {
        if let Some(one) = lock(&self.all).get_mut(id) {
            f(one);
        }
    }

    /// One phone's window from beginning to end, as scrcpy shows it. `before` is where its picture was, if there was one, and
    /// `front`, whether it was asked for just now: then it comes to the front. When it comes back by itself, somebody may be
    /// typing elsewhere. Answers what a person has to know of it, if anything.
    fn run(self: &Arc<Self>, id: &str, name: &str, room: Option<Place>, mut before: Option<Place>, mut front: bool) -> Option<String> {
        let slot = lock(&self.all).get(id).map_or(0, |one| one.slot);
        // The last try is for a phone that cannot do all that is asked of it. Before that the same
        // once more, when nothing came of it at all: another scrcpy may have been in its way.
        let mut plain = false;
        let mut again = false;
        let mut mute = false;
        // Since when the phone is gone, and how often it went after only a moment.
        let mut gone: Option<Instant> = None;
        let mut soon = 0;
        loop {
            // Unplugged, and there is no other way to it: that was the end of it, and no surprise to anybody.
            if gone.is_some_and(|since| !self.is_back(id, since)) {
                return None;
            }
            let Some(serial) = self.phones.serial_of(id) else { return Some(format!("{name} is not connected.")) };
            let mut began = Instant::now();
            let mut about = About::ask(&serial);
            // Its desktop's sound first, and no other scrcpy in the middle of its start.
            let yields = std::mem::take(&mut lock(&self.all).get_mut(id)?.yields);
            let first = |about: &About| yields && !about.sound || about.starts;
            if first(&about) {
                while first(&about) && began.elapsed() < Duration::from_secs(8) && !self.is_over(id) {
                    std::thread::sleep(Duration::from_millis(250));
                    about = About::ask(&serial);
                }
                began = Instant::now();
            }
            if self.is_over(id) {
                return None;
            }
            // The cable can still be in adb's list when nothing comes through it any more.
            if about.sdk == 0 && gone.is_some() {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            // When a connection breaks, the phone may not notice for minutes. The window that has the sound there is this
            // one then, as it was before.
            about.sound |= about.window && gone.is_none();
            let wifi = adb::by_wifi(&serial);
            let at = before.or_else(|| Some(place_for(room?, about.shape?, slot as u32, BAR)));
            let mut sound = sound(&std::fs::read_to_string(self.settings.join("stream-config.json")).unwrap_or_default(), &about);
            if mute || !(self.hands.plays)() {
                sound = Sound::Phone;
            }
            log!("screen: {id} {}{}: {about:?}, {sound:?}", if wifi { "over Wi-Fi" } else { "by cable" }, if plain { ", plain" } else { "" });
            self.set(id, |one| one.sounds = !plain && sound != Sound::Phone);
            let mut line = arguments(&serial, name, at, sound, plain);
            // A test beside a person at work: what is in this computer's clipboard stays theirs. Our own program asks for itself.
            if std::env::var("OADX_TEST_NO_CLIPBOARD").is_ok_and(|v| v == "1") {
                line.push("--no-clipboard-autosync".into());
            }
            let (child, said) = match self.start(id, name, line) {
                Ok(c) => c,
                Err(e) => {
                    log!("screen: scrcpy did not start: {e}");
                    return Some("The phone's screen could not be opened: a part of Open Android DeX is missing. Install it again.".into());
                }
            };
            let end = self.follow(id, child, &said, front, began);
            if self.is_over(id) {
                return None;
            }
            let anew = lock(&self.all).get_mut(id).and_then(|one| one.anew.take());
            if let Some(at) = anew {
                before = at.or(before);
                (gone, front) = (None, false);
                (self.told)(id, News::Changed);
                continue;
            }
            match end {
                End::Closed => return None,
                End::Mute if mute => return None,
                End::Mute => mute = true,
                End::Failed(last) if !is_worth_another(&last) && gone.is_some() => {}
                End::Failed(last) if !again && !plain && never_met(&last) => again = true,
                End::Failed(last) if !plain && is_worth_another(&last) => plain = true,
                End::Failed(last) => return Some(explain(&last, name, about.desktop, wifi)),
                End::Gone => {
                    soon = if began.elapsed() < Duration::from_secs(10) { soon + 1 } else { 0 };
                    if soon >= 3 {
                        return Some(keeps_ending(name, wifi));
                    }
                    before = lock(&said).went_at.or(before);
                    (gone, front) = (Some(Instant::now()), false);
                    (self.told)(id, News::Changed);
                }
            }
        }
    }

    /// Whether a phone that went is there again within ten seconds: by its other way, or by the same one.
    fn is_back(&self, id: &str, since: Instant) -> bool {
        while since.elapsed() < Duration::from_secs(10) && !self.is_over(id) {
            if self.phones.serial_of(id).is_some() {
                return true;
            }
            if since.elapsed() > Duration::from_millis(400) {
                self.phones.call_back(Some(id));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }

    fn start(self: &Arc<Self>, id: &str, name: &str, args: Vec<String>) -> std::io::Result<(Child, Heard)> {
        let mut cmd = Command::new(program(&self.bin, &self.settings)?);
        // By these it finds its half for the phone, adb, and our picture for its window. In Windows adb is a name and no
        // path, as it is for the app (scrcpy.rs, `spawn_scrcpy`): it lies beside scrcpy, and no space in a path is in the way.
        cmd.current_dir(&self.bin).args(args).env("SCRCPY_SERVER_PATH", self.bin.join("scrcpy-server"));
        cmd.env("ADB", if cfg!(windows) { PathBuf::from("adb.exe") } else { self.bin.join("adb") });
        if let Some(icon) = self.bin.parent().map(|p| p.join("icon")).filter(|i| i.join("scrcpy.png").is_file()) {
            cmd.env("SCRCPY_ICON_DIR", icon);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: it writes its lines to us, and not into a black window
        }
        // It and the adb server it may start run on, and must not take files of this program along.
        #[cfg(target_os = "macos")]
        crate::mac::alone(&mut cmd);
        let (from, to) = std::io::pipe()?;
        cmd.stdin(Stdio::null()).stdout(to.try_clone()?).stderr(to);
        let child = cmd.spawn()?;
        // With it go this program's own ends of the pipe: what is read ends when scrcpy does.
        drop(cmd);
        (self.hands.tie)(&child);
        let pid = child.id();
        let mut ends = true;
        self.set(id, |one| {
            one.pid = Some(pid);
            // Told to do without the sound while it was being started with it.
            if one.yields && one.sounds {
                one.anew = Some(None);
            }
            ends = one.over || one.anew.is_some();
        });
        if ends {
            (self.hands.kill)(pid);
        }
        let heard = Heard::default();
        let (me, own, name, all) = (self.clone(), id.to_string(), name.to_string(), heard.clone());
        std::thread::Builder::new().name("phone-screen-says".into()).spawn(move || me.listen(&own, &name, pid, from, &all))?;
        Ok((child, heard))
    }

    /// Reads what scrcpy says, to its end: it would stand still if nobody did.
    fn listen(&self, id: &str, name: &str, pid: u32, from: PipeReader, said: &Mutex<Said>) {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        let mut told = false;
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_string();
            line.clear();
            if may_be_kept(&text) {
                log!("screen: {text}");
            }
            // Xiaomi's phones show their screen and take no clicks until a second switch is on.
            if text.contains("INJECT_EVENTS") && !std::mem::replace(&mut told, true) {
                (self.told)(id, News::Problem(format!("{name} shows its screen, but can't be clicked from here yet. On the phone, open Settings, then Developer options, and turn on “USB debugging (Security settings)”.")));
            }
            // The window stays for two seconds more and says so too: long enough to see where it is.
            let went_at = text.contains("evice disconnected").then(|| (self.hands.place)(pid)).flatten();
            let mut s = lock(said);
            s.picture |= text.contains("INFO: Texture");
            s.went_at = went_at.or(s.went_at);
            s.last.push_back(text);
            if s.last.len() > 60 {
                s.last.pop_front();
            }
        }
        lock(said).whole = true;
    }

    /// Follows it until it ends. `front`: its window is to come to the front once it is there.
    fn follow(&self, id: &str, mut child: Child, said: &Mutex<Said>, front: bool, began: Instant) -> End {
        let pid = child.id();
        let mut code = None;
        while code.is_none() && !(self.hands.is_there)(pid) {
            std::thread::sleep(Duration::from_millis(50));
            code = child.try_wait().ok().flatten();
        }
        let seen = code.is_none();
        if seen {
            log!("screen: {id}: there after {} ms", began.elapsed().as_millis());
            if front {
                (self.hands.to_front)(pid);
            }
            self.set(id, |one| one.there = true);
            (self.told)(id, News::Changed);
            // Nothing is done here as long as somebody looks at it.
            code = child.wait().ok();
        }
        self.set(id, |one| (one.pid, one.there) = (None, false));
        // What it said last may still be on its way.
        for _ in 0..15 {
            if lock(said).whole {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let code = code.and_then(|c| c.code());
        log!("screen: {id}: ended ({code:?})");
        let s = lock(said);
        match code {
            Some(0) => End::Closed,
            // "Device disconnected while running" (scrcpy.h).
            Some(2) if s.picture || self.phones.serial_of(id).is_none() => End::Gone,
            // Nothing here can play sound, or another program has the speakers to itself. The window was there for a moment.
            Some(1) if s.last.iter().any(|l| l.contains("Could not open audio device")) => End::Mute,
            // It had come so far, and something ended it, like a person in the Task Manager. It does not come back by itself.
            _ if s.picture => End::Closed,
            // The same on a Mac: ended by a signal, and what it said has gone with it.
            None if seen => End::Closed,
            _ => End::Failed(s.last.iter().map(String::as_str).collect::<Vec<_>>().join("\n")),
        }
    }
}

/// What has to be known of a phone before its window can be made.
#[derive(Debug, Default, PartialEq, Eq)]
struct About {
    /// Android's own number for its version: 31 is Android 12. 0 when it did not say.
    sdk: u32,
    /// How wide and how high its screen is, as it is held now.
    shape: Option<(u32, u32)>,
    /// It sends its sound to a computer already: its desktop is open there.
    sound: bool,
    /// Or a window of its screen has the sound, as this one is.
    window: bool,
    /// It makes a picture of its desktop at the same time.
    desktop: bool,
    /// Another scrcpy is about to start on it. All of them put their half of the
    /// work into the same file there, and each deletes that file once it runs:
    /// in the moment between, it is the next one's file that goes, and that one
    /// ends with "Server connection failed".
    starts: bool,
}

/// All of it in one go: each question on its own would be a round trip.
const QUESTION: &str = "echo \"sdk $(getprop ro.build.version.sdk)\"; \
    dumpsys window displays 2>/dev/null | grep -E 'mDisplayId=|cur='; \
    ps -A -o ARGS 2>/dev/null | grep '[c]om.genymobile.scrcpy.Server'; \
    f=/data/local/tmp/scrcpy-server.jar; [ -e $f ] && echo \"file $(($(date +%s) - $(stat -c %Z $f)))\"";

impl About {
    fn ask(serial: &str) -> About {
        About::read(&adb::run(serial, QUESTION, Duration::from_secs(6)).unwrap_or_default())
    }

    fn read(text: &str) -> About {
        let mut a = About::default();
        // The phone's own screen is the display 0. Its desktop is another one, and may come first.
        let mut own = false;
        for line in text.lines().map(str::trim) {
            if let Some(n) = line.strip_prefix("sdk ") {
                a.sdk = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = line.strip_prefix("file ") {
                // Seconds old. One that has been there for longer was left behind by a start that failed.
                a.starts = n.trim().parse().is_ok_and(|age: i64| (0..6).contains(&age));
            } else if line.contains("scrcpy.Server ") {
                // A desktop's sound comes on a way of its own, beside its picture.
                let screen = !line.contains("new_display=") && !line.contains("video=false");
                let sends = !line.contains("audio=false");
                a.sound |= sends && !screen;
                a.window |= sends && screen;
                a.desktop |= line.contains("new_display=");
            } else {
                if let Some((_, n)) = line.split_once("mDisplayId=") {
                    own = n.split(|c: char| !c.is_ascii_digit()).next() == Some("0");
                }
                let size = |s: &str| {
                    let (w, h) = s.split(' ').next()?.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                };
                if own && a.shape.is_none() {
                    a.shape = line.split_once("cur=").and_then(|(_, s)| size(s)).filter(|(w, h)| *w > 0 && *h > 0);
                }
            }
        }
        a
    }
}

/// Where its sound is to be heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sound {
    Phone,
    Computer,
    Both,
}

/// As the person chose it for the desktop ("Where sound plays", in the app's
/// `stream-config.json`), as far as this Android can: a phone sends its sound
/// from Android 11 on, and can go on playing it from Android 13 on. While
/// something else of it sends the sound already, this window has none.
fn sound(settings: &str, about: &About) -> Sound {
    let chosen = Json::parse(settings).unwrap_or(Json::Null);
    let on = |key: &str| chosen.get(key).and_then(Json::text) != Some("off");
    if !on("audio") || about.sound || about.sdk < 30 {
        Sound::Phone
    } else if on("audiodup") && about.sdk >= 33 {
        Sound::Both
    } else {
        Sound::Computer
    }
}

/// How high the bar with the name of scrcpy's window is, which is above the picture and not in its place.
const BAR: i32 = 32;

/// scrcpy's command line. `plain`: without what a weak or an odd phone may refuse.
fn arguments(serial: &str, name: &str, at: Option<Place>, sound: Sound, plain: bool) -> Vec<String> {
    let mut a: Vec<String> = vec!["-s".into(), serial.into(), format!("--window-title={name}")];
    if let Some(p) = at {
        // Its height only: the width follows, also when the phone was turned in the meantime.
        a.extend([format!("--window-x={}", p.x), format!("--window-y={}", p.y), format!("--window-height={}", p.h)]);
    }
    // As the app's own windows have them (scrcpy.rs, `build_args`): black until the first picture, and what is dropped on
    // it goes to the phone's Download folder. The phone's screen stays on as long as somebody has it here: it would go
    // dark in front of them. That changes none of its settings.
    a.extend(["--background-color=000000", "--push-target=/sdcard/Download/", "--keep-active"].map(String::from));
    match sound {
        _ if plain => a.extend(["--no-audio", "--max-size=1024"].map(String::from)),
        Sound::Phone => a.push("--no-audio".into()),
        Sound::Computer => {}
        Sound::Both => a.extend(["--audio-source=playback", "--audio-dup"].map(String::from)),
    }
    #[cfg(windows)]
    a.push(port());
    a
}

/// Where scrcpy waits for the phone to call back. In Windows two programs can
/// wait at the same port, and then each may get the other's phone (the app's
/// scrcpy.rs, `NEXT_PORT`). So these are not the app's ports, and each start
/// takes another one first: the next that nobody has. scrcpy finds that out by
/// itself, but asks adb twice for each, which is a tenth of a second and more.
#[cfg(windows)]
fn port() -> String {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    // Every one looked at is used up, so that two starts at once never get the same.
    let mut each = std::iter::repeat_with(|| 27200 + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 16).take(16);
    let free = each.find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok());
    format!("--port={}:27215", free.unwrap_or(27200))
}

/// scrcpy, as it is started here.
#[cfg(not(target_os = "macos"))]
fn program(bin: &Path, _settings: &Path) -> std::io::Result<PathBuf> {
    let exe = bin.join(if cfg!(windows) { "scrcpy.exe" } else { "scrcpy" });
    if exe.is_file() { Ok(exe) } else { Err(std::io::ErrorKind::NotFound.into()) }
}

/// On a Mac the Dock and the menu bar call a program by its file's name. So it
/// runs by a second name for the same file, as the app's own windows do
/// (scrcpy.rs, `branded_exe`, which has the whole of it): in the settings'
/// folder, and never in the sandbox, where only what is in the app may run.
#[cfg(target_os = "macos")]
fn program(bin: &Path, settings: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let exe = bin.join("scrcpy");
    let own = std::fs::metadata(&exe)?;
    if std::env::var_os("APP_SANDBOX_CONTAINER_ID").is_some() {
        return Ok(exe);
    }
    let named = settings.join("bin").join("Open Android DeX");
    if std::fs::metadata(&named).is_ok_and(|n| (n.dev(), n.ino()) == (own.dev(), own.ino())) {
        return Ok(named);
    }
    let _ = std::fs::create_dir_all(settings.join("bin"));
    let _ = std::fs::remove_file(&named);
    // On another volume there is no second name for it: then it has its own.
    Ok(if std::fs::hard_link(&exe, &named).is_ok() { named } else { exe })
}

/// Which of scrcpy's lines go into the log: how it does, and never what a
/// person's files are called, which it says when some are dropped on its window.
fn may_be_kept(line: &str) -> bool {
    let known = ["[server] ", "ERROR: ", "WARN: ", "INFO: Renderer", "INFO: Texture"].iter().any(|k| line.starts_with(k));
    let low = line.to_lowercase();
    known && !["push", "install", "request to"].iter().any(|w| low.contains(w))
}

/// Whether trying again with less may help: not where scrcpy did not even reach the phone.
fn is_worth_another(said: &str) -> bool {
    let low = said.to_lowercase();
    !["unauthorized", "device offline", "could not find", "createprocess", "execvp"].iter().any(|w| low.contains(w))
}

/// scrcpy and its half on the phone never met.
fn never_met(said: &str) -> bool {
    said.to_lowercase().contains("server connection failed")
}

/// What to say when a connection holds only for a moment, again and again.
fn keeps_ending(name: &str, wifi: bool) -> String {
    let try_this = if wifi { "Bring it closer to your router, or plug it in" } else { "Try another cable" };
    format!("The connection to {name} keeps breaking. {try_this}.")
}

/// Why there is no window, for the person and not for a developer.
fn explain(said: &str, name: &str, desktop: bool, wifi: bool) -> String {
    let low = said.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if any(&["unauthorized"]) {
        format!("{name} asks whether this computer may connect. Tap Allow on its screen.")
    } else if any(&["device offline", "could not find", "device disconnected"]) {
        format!("{name} is not connected any more.")
    } else if any(&["encoding error", "encoder", "codecexception"]) && desktop {
        format!("{name} cannot show its desktop and its screen at the same time. Close its desktop first.")
    } else if any(&["encoding error", "encoder", "codecexception"]) {
        format!("{name} could not send a picture of its screen. Restart the phone and try again.")
    } else {
        // What sets its connection up anew.
        let try_this = if wifi { "Switch the phone's Wi-Fi off and on" } else { "Unplug the phone, plug it in again" };
        format!("The screen of {name} could not be opened. {try_this}, and try once more.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_phone_says_of_itself() {
        let text = "sdk 31\n    Display: mDisplayId=0 (organized)\n    init=1080x2408 450dpi cur=1080x2408 app=1080x2337 rng=1080x1009-2337x2266\n";
        assert_eq!(About::read(text), About { sdk: 31, shape: Some((1080, 2408)), ..About::default() });
        // Its desktop is open: a display of its own that may come first, its picture, and its sound beside it.
        let text = "sdk 34\n  Display: mDisplayId=12\n    init=1920x1032 160dpi cur=1920x1032 app=1920x984\n  Display: mDisplayId=0\n    init=1080x2340 420dpi cur=2340x1080 app=2200x1080\n\
                    app_process / com.genymobile.scrcpy.Server 5.0.1 scid=1a audio=false new_display=1920x1032/160\napp_process / com.genymobile.scrcpy.Server 5.0.1 scid=2b video=false control=false\n";
        assert_eq!(About::read(text), About { sdk: 34, shape: Some((2340, 1080)), sound: true, desktop: true, ..About::default() });
        // Only its screen is in a window, with the sound or without.
        let screen = About::read("sdk 34\napp_process / com.genymobile.scrcpy.Server 5.0.1 scid=3c audio_dup=true keep_active=true\n");
        assert_eq!((screen.sound, screen.window, screen.desktop), (false, true, false));
        assert!(!About::read("app_process / com.genymobile.scrcpy.Server 5.0.1 scid=3c audio=false keep_active=true").window);
        assert_eq!(About::read(""), About::default());
        assert_eq!(About::read("sdk 23\ncur=0x0\nbad pid '-A'").shape, None);
        // Its half of the work has just been brought to the phone: another one is starting.
        let starts = |line| About::read(line).starts;
        assert!(starts("sdk 36\nfile 0") && starts("file 5") && !starts("sdk 36"));
        assert!(!starts("file 86400") && !starts("file -3") && !starts("file "), "left behind, or a clock that was set");
        assert!(never_met("INFO: x\nERROR: Server connection failed") && !never_met("[server] ERROR: Capture/encoding error"));
    }

    #[test]
    fn where_the_sound_is_heard() {
        let on = |sdk| About { sdk, ..About::default() };
        let cases = [
            ("", 33, Sound::Both),
            ("", 31, Sound::Computer),
            ("", 29, Sound::Phone),
            (r#"{"audiodup":"off"}"#, 36, Sound::Computer),
            (r#"{"audio":"off","audiodup":"on"}"#, 36, Sound::Phone),
            (r#"{"mouse":"sdk"}"#, 36, Sound::Both),
        ];
        for (chosen, sdk, expected) in cases {
            assert_eq!(sound(chosen, &on(sdk)), expected, "{chosen} on {sdk}");
        }
        assert_eq!(sound("", &About { sdk: 34, sound: true, ..About::default() }), Sound::Phone, "its desktop has it");
    }

    #[test]
    fn what_scrcpy_is_told() {
        let line = |sound, plain| arguments("R5", "Tom's A13", Some(Place { x: 10, y: 20, w: 300, h: 700 }), sound, plain).join(" ");
        let l = line(Sound::Computer, false);
        assert!(l.starts_with("-s R5 --window-title=Tom's A13 --window-x=10 --window-y=20 --window-height=700 "), "{l}");
        assert!(l.contains("--keep-active") && !l.contains("audio") && !l.contains("--max-size"), "{l}");
        assert!(line(Sound::Both, false).contains("--audio-source=playback --audio-dup"));
        assert!(line(Sound::Phone, false).contains("--no-audio"));
        let l = line(Sound::Both, true);
        assert!(l.contains("--no-audio --max-size=1024") && !l.contains("--audio-dup"), "{l}");
        assert!(!arguments("R5", "A13", None, Sound::Phone, false).iter().any(|a| a.starts_with("--window-x")), "no place known: scrcpy finds one");
    }

    #[test]
    #[cfg(windows)]
    fn no_two_windows_wait_at_one_port() {
        let (a, b) = (port(), port());
        assert!(a != b && a.starts_with("--port=272") && a.ends_with(":27215"), "{a} {b}");
        assert!((0..40).map(|_| port()).all(|p| p <= "--port=27215:27215".to_string()));
    }

    #[test]
    fn names_of_files_stay_out_of_the_log() {
        for kept in ["[server] INFO: Device: [samsung] samsung SM-A135F (Android 12)", "INFO: Renderer: direct3d11", "WARN: Device disconnected", "ERROR: Server connection failed"] {
            assert!(may_be_kept(kept), "{kept}");
        }
        for not in ["INFO: Request to push C:\\Users\\a\\film.mp4", "INFO: film.mp4 successfully pushed to /sdcard/Download/", "ERROR: Failed to push film.mp4 to /sdcard/Download/", "film.mp4: 1 file pushed", "INFO: ADB device found:", "ERROR: Failed to install game.apk"] {
            assert!(!may_be_kept(not), "{not}");
        }
    }

    #[test]
    fn why_there_is_no_window() {
        let why = |said, desktop| explain(said, "Redmi 9A", desktop, false);
        assert_eq!(why("ERROR: Device is unauthorized:", false), "Redmi 9A asks whether this computer may connect. Tap Allow on its screen.");
        assert!(why("ERROR: Could not find ADB device R5:", false).ends_with("is not connected any more."));
        assert!(why("[server] ERROR: Video encoding error", true).contains("at the same time"));
        assert!(why("[server] ERROR: Video encoding error", false).contains("Restart the phone"));
        assert!(why("ERROR: Server connection failed", false).contains("Unplug the phone"));
        assert!(explain("ERROR: Server connection failed", "Redmi 9A", false, true).contains("Wi-Fi off and on"), "there is no cable to unplug");
        assert!(is_worth_another("ERROR: Server connection failed") && !is_worth_another("ERROR: Could not find ADB device R5:"));
    }
}
