//! The phone's sound beside the picture of its screen (doc/phone-screen.md,
//! "Sound"): scrcpy without a picture, as the app windows have it (scrcpy.rs,
//! the audio companion), started and ended by this program.
//!
//! One thread looks after it. What it goes by is where the person wants the
//! sound to play (the one setting, sound.rs), the windows' Mute, whether the
//! picture is there, and whether the phone's sound is somebody else's:
//!
//! Never do two of ours carry one phone's sound, which would be heard twice.
//! The phone's desktop and the app's windows bring it with a companion of the
//! app's; the app tells the icon before it starts one, and the icon tells this
//! program (`sound off`), whose own has ended by the time the app's speaks.
//! Beside that the phone is asked, each time before this one starts, whether
//! its sound is free: a word can be missed, by an icon started after the
//! desktop was, or an app that ended without one.

use std::io::{BufRead, BufReader};
use std::process::Child;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::super::around::Program;
use super::super::{adbsock, host, sound};
use super::PHONE;

/// How often it is looked at while nothing is said: whether it still runs, and
/// whether another program of ours changed the setting.
const LOOK: Duration = Duration::from_secs(1);
/// How often the phone is asked whether its sound is free again, when nobody says so.
const ASK_AGAIN: Duration = Duration::from_secs(30);
/// The last one's end on the phone takes up to two seconds: asked this often for as long, and then ever more seldom.
const A_MOMENT: Duration = Duration::from_millis(400);
const MOMENTS: u32 = 6;
/// How often the phone is asked whether it plays anything, while its sound still
/// comes by the way the picture has left ([`Keeper::stays`]).
const ASK_FOR_QUIET: Duration = Duration::from_secs(5);
/// One that ends this soon after its start did not work.
const WORKS_FROM: Duration = Duration::from_secs(5);
/// So many of those in a row, and there is no sound until something changes.
const TRIES: u32 = 4;
/// A sound that the phone's desktop gives back begins this much later. The app
/// is still putting the phone in order then, and ends every sound it finds
/// there: begun at once, ours came, broke off and came again.
const PUT_IN_ORDER: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Want {
    /// The way to the phone, while its picture is in the window.
    way: Option<String>,
    /// Its sound is somebody else's: the icon said so.
    hushed: bool,
    /// It was given back: not before this.
    from: Option<Instant>,
    /// The program ends.
    end: bool,
    /// Something changed since the last look.
    rung: bool,
}

impl Want {
    fn hush(&mut self, on: bool) {
        if self.hushed && !on {
            self.from = Some(Instant::now() + PUT_IN_ORDER);
        }
        self.hushed = on;
    }
}

pub struct Companion {
    want: Arc<(Mutex<Want>, Condvar)>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}

impl Companion {
    pub fn new(program: Program) -> Companion {
        let want = Arc::new((Mutex::new(Want::default()), Condvar::new()));
        let theirs = want.clone();
        let thread = thread::Builder::new().name("sound".into()).spawn(move || Keeper::new(program).keep(&theirs)).ok();
        Companion { want, thread: Mutex::new(thread) }
    }

    fn change(&self, how: impl FnOnce(&mut Want)) {
        let mut want = self.want.0.lock().unwrap();
        how(&mut want);
        want.rung = true;
        self.want.1.notify_all();
    }

    /// The picture is in the window, by this way; or there is none.
    pub fn shows(&self, way: Option<String>) {
        self.change(|w| w.way = way);
    }

    /// The phone's sound is somebody else's now, or no longer.
    pub fn hush(&self, on: bool) {
        self.change(|w| w.hush(on));
    }

    pub fn hushed(&self) -> bool {
        self.want.0.lock().unwrap().hushed
    }

    /// The setting or the Mute changed.
    pub fn look(&self) {
        self.change(|_| {});
    }

    /// No sound any more: it has ended when this returns.
    pub fn end(&self) {
        self.change(|w| w.end = true);
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

/// One that runs.
struct Playing {
    child: Child,
    way: String,
    /// The phone plays it too.
    both: bool,
    since: Instant,
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Keeper {
    program: Program,
    playing: Option<Playing>,
    /// Not before this.
    next: Instant,
    /// How often in a row it did not work, or the sound was not free.
    failed: u32,
    busy: u32,
    /// When the phone is asked next whether it plays anything.
    quiet: Instant,
}

impl Keeper {
    fn new(program: Program) -> Keeper {
        Keeper { program, playing: None, next: Instant::now(), failed: 0, busy: 0, quiet: Instant::now() }
    }

    fn keep(mut self, want: &(Mutex<Want>, Condvar)) {
        // While hushed: when the phone is asked next, and how often in a row its sound was free.
        let (mut ask, mut free) = (Instant::now(), 0);
        let mut hushed = false;
        loop {
            let now = {
                let held = want.0.lock().unwrap();
                let wait = self.next.checked_duration_since(Instant::now()).map_or(LOOK, |soon| soon.min(LOOK));
                let mut held = if held.rung { held } else { want.1.wait_timeout(held, wait).unwrap().0 };
                if std::mem::take(&mut held.rung) {
                    // Something changed: whatever did not work before may work now.
                    (self.next, self.failed, self.busy) = (Instant::now(), 0, 0);
                }
                held.clone()
            };
            if now.end {
                return;
            }
            if let Some(from) = now.from {
                self.next = self.next.max(from);
            }
            self.make_it(now.way.as_deref().filter(|_| !now.hushed));
            if now.hushed != hushed {
                (hushed, ask, free) = (now.hushed, Instant::now() + ASK_AGAIN, 0);
            }
            let Some(way) = now.way.filter(|_| hushed && Instant::now() >= ask) else { continue };
            ask = Instant::now() + ASK_AGAIN;
            // Twice: a companion of the app's may just be changing places with its next.
            free = if is_free(&way) { free + 1 } else { 0 };
            if free >= 2 {
                log::info!("the phone's sound has been nobody's for a while: it comes here again");
                want.0.lock().unwrap().hushed = false;
            }
        }
    }

    /// What should run now: the phone plays it too, or not; None, nothing.
    fn should(&self) -> Option<bool> {
        let server = host::of_phone(PHONE)?;
        if server.muted() {
            return None;
        }
        let (forward, duplicate) = self.program.sound();
        match sound::Mode::of(forward, duplicate).on_android(server.hello.sdk) {
            sound::Mode::Phone => None,
            sound::Mode::Computer => Some(false),
            sound::Mode::Both => Some(true),
        }
    }

    /// Whether what plays goes on although the picture came to another way: a
    /// window went over to its cable, and the sound's connection holds. To
    /// change that over takes a second or two, in which the phone plays aloud,
    /// so it waits until the phone plays nothing.
    fn stays(&mut self, should: Option<(&str, bool)>) -> bool {
        let Some(p) = self.playing.as_ref().filter(|p| should.is_some_and(|(_, both)| both == p.both)) else { return false };
        if Instant::now() < self.quiet {
            return true;
        }
        self.quiet = Instant::now() + ASK_FOR_QUIET;
        // Asked by the way the sound has: one that gives no answer any more brings none either.
        adbsock::run(&p.way, PLAYS, Duration::from_secs(3)).is_ok_and(|n| n.trim().parse().is_ok_and(|n: u32| n > 0))
    }

    /// Made so: the sound over `way`, or none.
    fn make_it(&mut self, way: Option<&str>) {
        let should = way.and_then(|w| Some((w, self.should()?)));
        if let Some(p) = &mut self.playing {
            if let Ok(Some(how)) = p.child.try_wait() {
                let ran = p.since.elapsed();
                log::info!("the sound ended ({how}) after {:.1} s", ran.as_secs_f32());
                self.failed = if ran < WORKS_FROM { self.failed + 1 } else { 0 };
                self.next = Instant::now() + Duration::from_secs(1 << self.failed.min(3));
                self.playing = None;
            } else if should != Some((p.way.as_str(), p.both)) && !self.stays(should) {
                log::info!("the sound ends here");
                self.playing = None;
            }
        }
        let Some((way, both)) = should.filter(|_| self.playing.is_none()) else { return };
        if self.failed >= TRIES || Instant::now() < self.next {
            return;
        }
        if !is_free(way) {
            self.busy += 1;
            let wait = if self.busy <= MOMENTS { A_MOMENT } else { Duration::from_secs(1 << (self.busy - MOMENTS).min(5)).min(ASK_AGAIN) };
            self.next = Instant::now() + wait;
            if self.busy == MOMENTS {
                log::info!("the phone's sound is not free");
            }
            return;
        }
        self.busy = 0;
        match start(&self.program, way, both) {
            Ok(child) => {
                log::info!("the sound comes here over {}{}", super::via(way), if both { ", and the phone plays it too" } else { "" });
                self.playing = Some(Playing { child, way: way.to_string(), both, since: Instant::now() });
            }
            Err(e) => {
                log::warn!("no sound: {e}");
                self.failed += 1;
                self.next = Instant::now() + LOOK;
            }
        }
    }
}

/// How many apps play something on the phone at the moment.
const PLAYS: &str = "dumpsys audio 2>/dev/null | grep -c 'state:started'";

/// The scrcpy servers on the phone, and how many seconds ago one was put there. And a word that this was all.
const SERVERS: &str = "ps -A -o ARGS 2>/dev/null | grep '[c]om.genymobile.scrcpy.Server'; \
    f=/data/local/tmp/scrcpy-server.jar; [ -e $f ] && echo \"file $(($(date +%s) - $(stat -c %Z $f)))\"; echo all";

/// Whether the phone's sound may come here. One that is too busy to answer has not said so, and is asked again.
fn is_free(way: &str) -> bool {
    adbsock::run(way, SERVERS, Duration::from_secs(3)).is_ok_and(|said| said_free(&said))
}

/// Not when somebody carries it already: one of the servers has not been told
/// to leave the sound alone. Nor while another scrcpy is in the middle of its
/// start: all of them put their server into the same file and each deletes that
/// file once it runs, so of two that start at once one loses its own. A file
/// that has been there for longer was left behind by a start that failed.
fn said_free(said: &str) -> bool {
    let taken = said.lines().any(|l| match l.strip_prefix("file ") {
        Some(age) => age.trim().parse().is_ok_and(|age: i64| (0..6).contains(&age)),
        None => l.contains("com.genymobile.scrcpy.Server") && !l.split_whitespace().any(|w| w == "audio=false"),
    });
    !taken && said.lines().last().is_some_and(|l| l.trim() == "all")
}

fn start(program: &Program, way: &str, both: bool) -> Result<Child, String> {
    let mut cmd = crate::scrcpy::command(&program.bin()?, std::path::Path::to_path_buf);
    // Only what goes wrong: else it lists every phone of this computer for the log, each time.
    cmd.args(crate::scrcpy::sound_args(way, both)).arg("--verbosity=warn");
    #[cfg(windows)]
    cmd.arg(format!("--port={}", port()));
    // What it says goes into the log: one pipe for both of its voices.
    let (says, theirs) = std::io::pipe().map_err(|e| e.to_string())?;
    let too = theirs.try_clone().map_err(|e| e.to_string())?;
    cmd.stdin(std::process::Stdio::null()).stdout(theirs).stderr(too);
    let child = cmd.spawn().map_err(|e| format!("scrcpy did not start: {e}"))?;
    // Its ends of the pipe are the child's alone now: the reader ends with it.
    drop(cmd);
    crate::adb::end_with_this_app(&child);
    #[cfg(target_os = "macos")]
    super::mac::end_with_this_program(&child);
    let _ = thread::Builder::new().name("sound-says".into()).spawn(move || {
        for line in BufReader::new(says).lines().map_while(Result::ok).filter(|l| may_be_kept(l)) {
            log::info!("sound: {line}");
        }
    });
    Ok(child)
}

/// Which of scrcpy's lines go into the log. One that does not find its phone
/// lists all of them, by the numbers and addresses they go by.
fn may_be_kept(line: &str) -> bool {
    !line.contains("-->") && !line.trim_start().starts_with("ERROR:     ")
}

/// Where scrcpy listens while its server dials back: a port nobody has, out of
/// a range of this program's own (the app's are 27183 to 27199, those of the
/// icon's scrcpy 27200 to 27215). scrcpy takes a port on Windows although
/// somebody listens there already (scrcpy.rs, `NEXT_PORT`), so it is tried first.
#[cfg(windows)]
fn port() -> String {
    const FIRST: u16 = 27216;
    const LAST: u16 = 27231;
    let from = (std::process::id() % u32::from(LAST - FIRST + 1)) as u16;
    let free = (0..=LAST - FIRST)
        .map(|i| FIRST + (from + i) % (LAST - FIRST + 1))
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
        .unwrap_or(FIRST);
    format!("{free}:{LAST}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_that_is_given_back_waits_and_the_first_one_does_not() {
        let mut want = Want::default();
        want.hush(false);
        assert!(want.from.is_none(), "nobody had it");
        want.hush(true);
        assert!(want.hushed && want.from.is_none());
        want.hush(false);
        assert!(!want.hushed && want.from.is_some_and(|from| from > Instant::now() + PUT_IN_ORDER / 2));
    }

    #[test]
    fn a_sound_that_is_somebody_elses_is_seen() {
        let desktop = "app_process / com.genymobile.scrcpy.Server 5.0 scid=1 log_level=info audio=false new_display=1920x1080/160";
        let sound = "app_process / com.genymobile.scrcpy.Server 5.0 scid=2 log_level=info video=false audio_dup=true control=false";
        assert!(said_free("all\n") && !said_free(""), "a phone that says nothing has not said that it is free");
        assert!(said_free(&format!("{desktop}\nall\n")), "the desktop's picture leaves the sound alone");
        assert!(!said_free(&format!("{desktop}\n{sound}\nall\n")));
        assert!(!said_free(&format!("{desktop}\nfile 1\nall\n")), "another one is starting");
        assert!(said_free(&format!("{desktop}\nfile 86400\nall\n")), "left behind");
    }
}
