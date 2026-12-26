//! Our app on the phone, as far as a window of its screen needs it: files let
//! go on an app there reach that app through it, and so do files dragged out
//! of one (doc/phone-screen.md, "Files"). The phone's half says how it stands
//! ([`State`]).
//!
//! One that is too old is brought up to date unasked, for whoever put it there
//! wants it to work: once there is a picture, once for each window, and never
//! while it is at something. One that is not there is not put there unasked:
//! More has a line for it, and a file that could not go into an app says so.
//!
//! A phone may say no (Xiaomi's do until a switch is on, and a copy with
//! another key cannot be replaced), or ask its owner first and say nothing for
//! as long as nobody answers (Google Play Protect does). It is not asked again
//! by itself until the next version of this program, and has More's line
//! meanwhile, as if the app were not there: whoever chooses that hears why.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::super::adbsock;
use super::super::around::Program;
use super::super::link::{Launcher as State, Surface};
use super::Here;
use crate::adb::{self, NotPut};

/// How often a phone where our app is at work is looked at again.
const AT_WORK: Duration = Duration::from_secs(60);
/// And how soon it is tried again after the way to the phone broke.
const AGAIN: Duration = Duration::from_secs(20);
/// So often an update is tried at most.
const TRIES: usize = 3;
/// It takes seconds over the cable. After so long the phone may have a question, also where none is seen on its screen (adb.rs).
const LONG: Duration = Duration::from_secs(20);
const ASKS: &str = "Your phone has a question about Open Android DeX. Answer it there.";
const MAY_ASK: &str = "This is taking a while. If your phone asks about Open Android DeX, answer it there.";
/// What it is for, in the log.
const FOR: &str = "files dragged in and out";
/// Which phones said no, and to which version: in the settings' folder.
const SAID_NO: &str = "launcher-refused.json";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Said after a file that could not go into an app, while More has the line.
const TIP: &str = "To drop files into apps, open More and choose “Set up dragging files”.";

pub struct Launcher {
    here: Arc<Here>,
    program: Program,
    /// More has the line "Set up dragging files".
    offered: AtomicBool,
    /// How the phone said it stands, last.
    state: Mutex<Option<State>>,
    /// The update has had its turn in this window, or is waiting for it.
    updated: AtomicBool,
    /// It is being put there.
    busy: AtomicBool,
}

impl Launcher {
    pub fn new(here: Arc<Here>, program: Program) -> Arc<Launcher> {
        Arc::new(Launcher {
            here,
            program,
            offered: AtomicBool::new(false),
            state: Mutex::new(None),
            updated: AtomicBool::new(false),
            busy: AtomicBool::new(false),
        })
    }

    /// The phone says how our app stands there.
    pub fn stands(self: &Arc<Self>, state: State, window: Arc<dyn Surface>) {
        *self.state.lock().unwrap() = Some(state);
        self.offered.store(state == State::Missing, Ordering::Relaxed);
        // A test's window leaves the phone's apps alone, unless this is the test.
        let test = std::env::var_os("OADX_TEST_NO_CLIPBOARD").is_some() && std::env::var_os("OADX_TEST_UPDATE").is_none();
        if state == State::Old && !test {
            let me = self.clone();
            on_a_thread(move || me.is_old(&window));
        }
    }

    /// More's line was chosen.
    pub fn set_up(self: &Arc<Self>, window: Arc<dyn Surface>) {
        let me = self.clone();
        on_a_thread(move || {
            if me.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let doing = "Installing Open Android DeX on your phone…";
            window.note(Some(doing.into()), true);
            let how = if me.at_work() {
                Err("Open Android DeX is in use on your phone. Close its desktop or its Linux, or wait until it has sent its files, then try again.".to_string())
            } else {
                me.put(&window, doing, None).map_err(|e| {
                    e.said("Close Linux on your phone first: setting this up would end it.", "Dragging files couldn't be set up")
                })
            };
            me.busy.store(false, Ordering::SeqCst);
            window.note(Some(how.err().unwrap_or_else(|| "Now you can drop files into your phone's apps, and drag them out.".into())), false);
        });
    }

    /// What to say after a file that could not go into an app.
    pub fn tip(&self) -> Option<&'static str> {
        self.offered.load(Ordering::Relaxed).then_some(TIP)
    }

    fn at_work(&self) -> bool {
        self.here.hushed() || adb::launcher_at_work(&self.program, &self.here.serial())
    }

    /// This version's, over the older one on the phone.
    fn is_old(self: &Arc<Self>, window: &Arc<dyn Surface>) {
        let Some(phone) = self.phone() else { return };
        let said_no = || self.said_no().get(&phone).is_some_and(|v| v == VERSION);
        if said_no() {
            return self.offer(window);
        }
        if self.updated.swap(true, Ordering::SeqCst) {
            return;
        }
        for _ in 0..TRIES {
            while !self.here.is_live() {
                thread::sleep(Duration::from_millis(300));
            }
            while self.at_work() {
                thread::sleep(AT_WORK);
            }
            if *self.state.lock().unwrap() != Some(State::Old) || self.busy.swap(true, Ordering::SeqCst) {
                return;
            }
            let how = self.put(window, "Updating Open Android DeX on your phone…", Some(&phone));
            self.busy.store(false, Ordering::SeqCst);
            match how {
                Ok(()) => return self.keep(&phone, false),
                Err(e) if e.is_the_phones_no() || said_no() => {
                    self.keep(&phone, true);
                    return self.offer(window);
                }
                // The way to the phone went, or it began to work meanwhile.
                Err(_) => thread::sleep(AGAIN),
            }
        }
    }

    /// This version's on the phone, the window saying `doing` meanwhile, or
    /// that the phone has a question. `unasked`: the phone, when nobody has
    /// asked for this. Then nobody may be there to answer, for minutes: the
    /// window says it for a moment only. And until it is answered that is a no,
    /// for the next window would ask a second time beside it.
    fn put(self: &Arc<Self>, window: &Arc<dyn Surface>, doing: &str, unasked: Option<&str>) -> Result<(), NotPut> {
        window.note(Some(doing.into()), true);
        let still = Arc::new(AtomicBool::new(true));
        let says = {
            let (me, window, still, unasked) = (self.clone(), window.clone(), still.clone(), unasked.map(str::to_string));
            move |text: &str| {
                if still.swap(false, Ordering::SeqCst) {
                    window.note(Some(text.into()), unasked.is_none());
                    unasked.iter().for_each(|phone| me.keep(phone, true));
                }
            }
        };
        let late = says.clone();
        on_a_thread(move || {
            thread::sleep(LONG);
            late(MAY_ASK);
        });
        let how = adb::put_launcher(&self.program, &self.here.serial(), FOR, adb::install_over, move || says(ASKS));
        // The window says `doing` still. Whoever has asked for it hears how it went instead.
        if still.swap(false, Ordering::SeqCst) && unasked.is_some() {
            window.note(None, false);
        }
        how
    }

    /// More's line, for a phone whose app stays as it is.
    fn offer(&self, window: &Arc<dyn Surface>) {
        self.offered.store(true, Ordering::Relaxed);
        window.launcher(State::Missing);
    }

    /// The phone itself, by whichever way it is reached.
    fn phone(&self) -> Option<String> {
        let said = adbsock::run(&self.here.serial(), "getprop ro.serialno", Duration::from_secs(5)).ok()?;
        Some(said.trim().to_string()).filter(|s| !s.is_empty())
    }

    fn file(&self) -> Option<PathBuf> {
        Some(self.program.settings()?.join(SAID_NO))
    }

    fn said_no(&self) -> HashMap<String, String> {
        self.file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Whether `phone` has said `no` to this version.
    fn keep(&self, phone: &str, no: bool) {
        let mut all = self.said_no();
        let before = if no { all.insert(phone.into(), VERSION.into()) } else { all.remove(phone) };
        if no == (before.as_deref() == Some(VERSION)) {
            return; // nothing new
        }
        let kept = self.file().zip(serde_json::to_vec(&all).ok()).map(|(f, json)| std::fs::write(f, json));
        if let Some(Err(e)) = kept {
            log::warn!("the phone's no was not kept: {e}");
        }
    }
}

fn on_a_thread(what: impl FnOnce() + Send + 'static) {
    let _ = thread::Builder::new().name("launcher".into()).spawn(what);
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::super::{Args, Small};
    use super::*;

    /// Two windows of one phone, one after the other: what the first has asked, the second does not ask beside it.
    #[test]
    fn a_question_nobody_has_answered_is_not_asked_again() {
        let dir = std::env::temp_dir().join(format!("oadx-no-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let window = || {
            let line = ["--serial", "R5", "--bin", ".", "--settings", dir.to_str().unwrap()].map(String::from);
            let here = Arc::new(Here::new(Args::parse(line).unwrap(), mpsc::channel().0));
            Launcher::new(here.clone(), Program::new(Small(here)))
        };
        let first = window();
        assert!(first.said_no().is_empty());
        first.keep("R5", false);
        assert!(!dir.join(SAID_NO).exists(), "nothing to keep");
        first.keep("R5", true);
        assert_eq!(window().said_no().get("R5").map(String::as_str), Some(VERSION));
        // It was yes in the end.
        first.keep("R5", false);
        assert!(window().said_no().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
