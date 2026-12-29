//! The phone's text messages in the phone's own Linux, switched on from this
//! computer with one click (doc/phone-texts.md).
//!
//! All of it lives on the phone: our app there sets Linux up, a part of it that
//! runs as adb's shell reads and sends the texts, and a Messages program shows
//! them on the Linux desktop. It goes on with this app closed and the cable
//! out. This computer does what only a computer can:
//!
//! - the click (`work`): our app on the phone, what that app may do while
//!   nobody looks at it, "on" at its door, and its part started;
//! - the card (`view`): where the phone is with it, asked at its door (`door`)
//!   while somebody looks;
//! - the cable (the keeper, here): when a phone with this on comes back and its
//!   part does not run, it is started again, without a word. A restart of the
//!   phone ends that part, and some phones can only start it from outside.
//!
//! What starts is our own words and a build of our app that this computer knows
//! (`part`), and never anything out of the phone's answers.
//!
//! A phone is known by its own `ro.serialno`, whichever way it is attached.
//! Which phones have this on is kept in phonelink.json. No text, name or number
//! from the phone ever comes to this computer by this way, and so none is in a
//! log.

mod door;
mod part;
// Needs the app's own adb beside it, which only a build on Windows has while it is tested.
#[cfg(all(test, windows))]
mod played;
mod view;
mod work;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::{adb, apps};
use door::{Link, NoAnswer, Said};
use view::{Facts, View};
use work::{Doing, May, Phone, Trouble};

/// How often the keeper looks at the attached phones.
const KEEP_EVERY: Duration = Duration::from_secs(3);
/// How long the door may take: `status` is asked again and again and must not
/// hold anything up, the others start a service first.
const STATUS_LIMIT: Duration = Duration::from_secs(10);
const DO_LIMIT: Duration = Duration::from_secs(40);
/// The phone's part, started again by itself: this often, and each this long
/// after the one before. Then the card says so instead, and it is left at that
/// for [`AGAIN_REST`].
const AGAIN: [Duration; 3] = [Duration::ZERO, Duration::from_secs(30), Duration::from_secs(120)];
const AGAIN_REST: Duration = Duration::from_secs(1800);
/// A phone that does not answer the keeper's one question is asked this often more.
const LOOKS: u32 = 3;
/// One that has this on and cannot answer yet, since nobody has unlocked it
/// after a restart or its app is just being replaced, is asked this long after
/// the last time, for as long as it is attached.
const NOT_YET: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 45 });
/// A phone where this was switched off has something to put back for a while:
/// half a minute for its own Wireless debugging. After that it is asked, and if
/// there is still something its part is started for it, this often at the most.
const TIDIES_ITSELF: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 45 });
const TIDY_EVERY: Duration = Duration::from_secs(600);
/// Linux may be down for a moment, as while its desktop starts: only after this it is closed.
const CLOSED_AFTER: Duration = Duration::from_secs(30);
/// After a desktop session began or ended on a phone, which stops and starts our app there.
const AFTER_A_DESKTOP: Duration = Duration::from_secs(15);
/// With a window here that says that Linux is closed, the phone is asked at every look round
/// for so long: it opens Linux again by itself after a restart, an update and the like.
const WINDOW_WAITS: Duration = Duration::from_secs(180);
/// How long the end of this app waits for a click to take back what it gave.
const LAST_CALLS: Duration = Duration::from_secs(5);

// ── what is remembered ──

/// One phone whose texts are on in its Linux.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct KeptPhone {
    name: String,
    /// Texts have been there once: the first time is over.
    finished: bool,
    /// It needs no computer to go on after a restart: for the card while it is away.
    alone: bool,
    /// The build of our app that this computer knows to be there, by its SHA-256.
    /// It is still that one after this app was updated and brings another.
    app: String,
    /// When it was last seen with this on, in seconds since 1970.
    seen: u64,
}

/// phonelink.json, beside send.json: the phones, by their own id.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    phones: BTreeMap<String, KeptPhone>,
    /// The phones, by the same id, whose app was given what it needs for this, until that has
    /// gone back: a cable can go out in the second after "Turn off", and this app be closed then.
    given: BTreeSet<String>,
    /// What a newer build wrote that this one does not know: kept as it was.
    #[serde(flatten)]
    other: serde_json::Map<String, Value>,
}

// ── what there is now ──

/// Our app on a phone.
#[derive(Clone, Debug, PartialEq)]
enum TheApp {
    /// It is not there, whoever answers at its door.
    Missing,
    /// A build this computer has nothing to do with: the card shows what it
    /// says, and nothing is started or remembered for it.
    Strange,
    /// The same, and from a newer version than this app: none of this computer's goes over it.
    Newer,
    /// The one this app brings, or the one this computer put there.
    Known(part::Build),
}

/// One phone, as this run of the app knows it.
#[derive(Default)]
struct One {
    name: String,
    /// What this computer is doing for it.
    doing: Option<Doing>,
    /// The person changed their mind while that goes on.
    called_off: bool,
    /// The phone was told "on" by that work, or may have been.
    told_on: bool,
    /// What was going on when they changed their mind, while that has still to end.
    ends_first: Option<Doing>,
    /// Why it stopped, until the next click.
    trouble: Option<Trouble>,
    /// The last answer that could be read, and what came since instead of one.
    said: Option<Said>,
    no_door: bool,
    locked: bool,
    silent: u32,
    /// A question of the card's is on its way: a second look does not add another.
    asking: bool,
    /// The keeper is at it, and is starting the phone's part.
    keeping: bool,
    starting: bool,
    again: Again,
    /// Off, and with something to put back since then; and when that was last seen to from here.
    left: Option<Instant>,
    tidied: Option<Instant>,
    /// On, with its Linux closed since then.
    closed: Option<Instant>,
    /// Our app there; None until looked at.
    app: Option<TheApp>,
    /// This app brings a newer one.
    update: bool,
    /// The one there has not got the right to start its part by itself.
    refused: bool,
    /// The Linux in it by its own name, as far as it can be seen from outside.
    linux: Option<String>,
    /// The way it was attached by when the keeper last looked, and since when.
    way: Option<(String, Instant)>,
    /// Messages is shown in a window here, and that window goes by this id (remote_desktop.rs).
    window: Option<String>,
    /// On, with its Linux not up since then. Unlike `closed` also while it is about to come up.
    down: Option<Instant>,
    /// Work on the phone, one at a time: the click's and the keeper's.
    turn: Arc<Mutex<()>>,
}

impl One {
    /// It is attached by this now. A phone that went away is begun with afresh
    /// when it comes back, also when that took less than from one look round to
    /// the next: what adb had started on it has ended with the connection.
    fn attached(&mut self, way: Option<(String, Instant)>) {
        if self.way != way {
            self.way = way;
            (self.again, self.app, self.update, self.silent) = (Again::default(), None, false, 0);
            (self.no_door, self.locked, self.linux) = (false, false, None);
        }
    }

    /// Its part does not run, and may be started from here. Over Wi-Fi not
    /// while the phone has its Wireless debugging on to start it itself, since
    /// that way to the phone ends together with that. On a cable there is
    /// nothing to wait for: a phone whose own start goes wrong tries again and
    /// again, and has asked its owner for this very cable. Two starts do no
    /// harm, the second part makes room for the first or leaves.
    fn part_is_down(&self) -> bool {
        let cable = self.way.as_ref().is_some_and(|(serial, _)| apps::on_cable(serial));
        self.said.as_ref().is_some_and(|said| work::part_is_down(said) && (cable || !said.loan)) && self.may_be_started()
    }

    fn may_be_started(&self) -> bool {
        !matches!(self.app, Some(TheApp::Missing | TheApp::Strange | TheApp::Newer))
    }

    /// It is off, and has had something to put back for longer than that takes it.
    fn is_untidy(&self, now: Instant) -> bool {
        let still = self.left.is_some_and(|since| now >= since + TIDIES_ITSELF);
        still && self.may_be_started() && self.tidied.is_none_or(|at| now >= at + TIDY_EVERY)
    }

    /// The window here that shows Messages says that Linux is closed, and has not said so for long.
    /// The phone may be about to open it again by itself.
    fn window_waits(&self, now: Instant) -> bool {
        self.window.is_some() && self.down.is_some_and(|since| now < since + WINDOW_WAITS)
    }
}

/// What the keeper has done for a phone since it was attached.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Again {
    /// It answered, or was found not worth asking.
    looked: bool,
    looks: u32,
    starts: usize,
    /// When it was last started from here.
    last: Option<Instant>,
    /// Not before this.
    next: Option<Instant>,
}

/// What the keeper does for a phone now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Nothing,
    Look,
    Start,
    Tidy,
}

/// What came of its question.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Came {
    Answer,
    /// None, and the phone is all right: it cannot say yet. Or it is just
    /// trying to start its part itself, and cannot say what comes of that.
    NotYet,
    Nothing,
}

impl Again {
    /// `on`: the phone is known to have this on. `down`: its part does not run,
    /// and may be started from here.
    fn next(&self, on: bool, down: bool, now: Instant) -> Next {
        if self.next.is_some_and(|at| now < at) {
            Next::Nothing
        } else if !self.looked {
            Next::Look
        } else if on && down && self.left(now) {
            Next::Start
        } else {
            Next::Nothing
        }
    }

    /// There are starts left.
    fn left(&self, now: Instant) -> bool {
        self.starts < AGAIN.len() || self.last.is_some_and(|at| now >= at + AGAIN_REST)
    }

    fn looked_at(&mut self, came: Came, now: Instant) {
        self.looks += (came == Came::Nothing) as u32;
        self.looked = came == Came::Answer || self.looks >= LOOKS;
        let wait = if came == Came::NotYet { NOT_YET } else { Duration::from_secs(30) };
        self.next = (!self.looked).then(|| now + wait);
    }

    fn started(&mut self, now: Instant) {
        if self.last.is_some_and(|at| now >= at + AGAIN_REST) {
            self.starts = 0;
        }
        self.starts += 1;
        self.last = Some(now);
        self.next = AGAIN.get(self.starts).map(|wait| now + *wait);
    }
}

#[derive(Default)]
struct State {
    kept: Kept,
    phones: HashMap<String, One>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

static CLOSING: AtomicBool = AtomicBool::new(false);

fn bell() -> &'static (Mutex<bool>, Condvar) {
    static BELL: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
    BELL.get_or_init(Default::default)
}

/// The keeper looks now, rather than in a few seconds.
fn wake() {
    let (rung, bell) = bell();
    *rung.lock().unwrap() = true;
    bell.notify_all();
}

/// Something the card shows has changed: it asks again.
fn changed(app: &AppHandle) {
    let _ = app.emit("phonelink:changed", ());
}

// ── this app's run ──

pub fn start(app: &AppHandle) {
    state().kept = load(app);
    let app = app.clone();
    let _ = std::thread::Builder::new().name("phonelink-keeper".into()).spawn(move || keep(app));
}

/// Whether a click is still at work. A window closed to the icon by the clock
/// waits for it (quit.rs): an install or a phone half told is not cut off.
pub(crate) fn busy() -> bool {
    state().phones.values().any(|one| one.doing.is_some())
}

/// This app is exiting: whatever is being done stops at its next step. The
/// phone goes on with what it was told. Where a click is ended before that (⌘Q
/// on a Mac and logging out do not wait for it as closing the window does), the
/// phone still hears "Turn off", and what our app there was given for a click
/// that comes to nothing goes back first, if that takes no longer than a few
/// seconds; else once this app is open again and the phone is here (keep_one).
pub fn stop() {
    CLOSING.store(true, Ordering::SeqCst);
    wake();
    let end = Instant::now() + LAST_CALLS;
    while owes(&state()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A click is at work that must not end here: "Turn off", or one for a phone
/// whose app was given something, and the phone has not said that this is on.
fn owes(st: &State) -> bool {
    st.phones.iter().any(|(phone, one)| match one.doing {
        Some(Doing::Off) => true,
        Some(_) => st.kept.given.contains(phone) && !st.kept.phones.contains_key(phone),
        None => false,
    })
}

/// Our app was put on the phone `serial` is a way to, for whatever part of
/// this app (adb.rs), or a desktop began or ended there, which stops our app
/// and starts it again. It may be another one now than what was seen before,
/// and a phone with this on is looked at once more when that has settled.
pub(crate) fn look_again(app: &AppHandle, serial: &str) {
    if CLOSING.load(Ordering::SeqCst) {
        return;
    }
    let (phone, _) = crate::send::phone_of(app, serial);
    let mut st = state();
    let on = st.kept.phones.contains_key(&phone);
    let one = st.phones.entry(phone).or_default();
    one.app = None;
    if on {
        one.again = Again { next: Some(Instant::now() + AFTER_A_DESKTOP), ..Default::default() };
    }
}

// ── the phone over adb ──

/// A phone, over whichever way it is attached at the moment of each call.
struct OverAdb {
    app: AppHandle,
    phone: String,
    /// The card hears about each step. Not for the keeper's work, which nobody asked for.
    told: bool,
    /// Its owner has said yes to a download over mobile data.
    mobile: bool,
}

impl OverAdb {
    /// For work that nobody waits for at the card.
    fn quietly(app: &AppHandle, phone: &str) -> OverAdb {
        OverAdb { app: app.clone(), phone: phone.to_string(), told: false, mobile: false }
    }
}

impl OverAdb {
    fn way(&self) -> Option<String> {
        let devices = adb::recent_devices(&self.app, Duration::from_secs(2));
        apps::best_serial(&devices, &self.phone)
    }

    /// One call at the door, and what was printed.
    fn call(&self, method: &str, arg: &Value, limit: Duration) -> Result<String, NoAnswer> {
        let serial = self.way().ok_or(NoAnswer::Gone)?;
        let mut args = vec!["-s".to_string(), serial.clone(), "shell".into()];
        args.extend(dexremote::usb::call_args(door::DOOR, method, arg));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = adb::run_adb_quiet_timeout(&self.app, &args, limit);
        // It was told, unless adb found no phone to say it to. With any other end nobody knows
        // whether it heard.
        if method == "on" && !out.as_ref().is_err_and(|e| crate::send::vanished(e)) {
            state().phones.entry(self.phone.clone()).or_default().told_on = true;
        }
        match out {
            // No door: the app is not there or too old, or nobody has unlocked the phone since it started.
            Ok(out) | Err(out) if dexremote::usb::no_provider(&out) => Err(if self.locked(&serial) { NoAnswer::Locked } else { NoAnswer::NoDoor }),
            Ok(out) => Ok(out),
            Err(e) if work::lost(&e) => Err(NoAnswer::Gone),
            Err(e) => Err(NoAnswer::Silent(e)),
        }
    }

    /// Look at our app on the phone, as Android has it at this moment.
    fn look_at_the_app(&self) -> Result<TheApp, String> {
        let brings = adb::bundled_launcher_sha256(&self.app);
        let serial = self.way().ok_or("the phone is not there")?;
        let printed = adb::run_adb_quiet_timeout(&self.app, &["-s", &serial, "shell", &part::question()], Duration::from_secs(20))?;
        let mut st = state();
        let State { kept, phones } = &mut *st;
        let one = phones.entry(self.phone.clone()).or_default();
        let app = match part::read(&printed) {
            None => TheApp::Missing,
            Some(build) => {
                one.update = build.is_outdated(brings.as_deref());
                one.refused = !build.may_set;
                one.linux = build.linux.clone();
                let put_there = kept.phones.get(&self.phone).map(|k| &k.app);
                match [brings.as_ref(), put_there].contains(&Some(&build.sha256)) {
                    true => TheApp::Known(build),
                    false if build.is_newer() => TheApp::Newer,
                    false => TheApp::Strange,
                }
            }
        };
        one.app = Some(app.clone());
        Ok(app)
    }

    /// It was looked at since the phone was attached, and is there. One that is not may come at any moment.
    fn app_was_seen(&self) -> bool {
        state().phones.get(&self.phone).is_some_and(|one| matches!(one.app, Some(TheApp::Strange | TheApp::Newer | TheApp::Known(_))))
    }

    fn locked(&self, serial: &str) -> bool {
        adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "am get-started-user-state 0"], STATUS_LIMIT).is_ok_and(|out| is_locked(&out))
    }

    /// What our app was given for this goes back; with the phone away, once
    /// that is here again (keep_one). Not under a click that came meanwhile:
    /// that one sees to it in the end.
    fn take_back(&self) {
        let Some(serial) = self.way() else { return };
        // The click whose own work this is does not count.
        let clicked = |st: &State| !self.told && st.phones.get(&self.phone).is_some_and(|one| one.doing.is_some());
        if !adb::take_back_after_texts(&self.app, &serial, || clicked(&state()), || desktop_open(&self.app, &self.phone)) {
            return;
        }
        let mut st = state();
        if !clicked(&st) {
            st.kept.given.remove(&self.phone);
            drop(st);
            save(&self.app);
        }
    }
}

/// Whether nobody has unlocked the phone since it started, by Android's word
/// for the state of its owner: also while it starts, and in the moment the
/// unlock takes.
fn is_locked(state: &str) -> bool {
    ["BOOTING", "RUNNING_LOCKED", "RUNNING_UNLOCKING", "is not started"].iter().any(|s| state.contains(s))
}

impl Phone for OverAdb {
    fn put_app(&self, may: May) -> Result<(), adb::NotPut> {
        let serial = self.way().ok_or_else(|| adb::NotPut::Failed(format!("device '{}' not found", self.phone)))?;
        let (app, phone) = (self.app.clone(), self.phone.clone());
        let asks = move || show(&app, &phone, Doing::Asks);
        // A Linux without a desktop has nothing open but Messages, which keeps what is being written.
        let linux_may_end = may.linux_may_end || is_small(&self.phone);
        let put = adb::ensure_launcher_for_texts(&self.app, &serial, linux_may_end, may.other_copy_goes, asks);
        // It may be another one now than what was seen before.
        state().phones.entry(self.phone.clone()).or_default().app = None;
        put
    }

    fn has_linux(&self) -> bool {
        let Some(serial) = self.way() else { return true };
        crate::remote::phone_remote_status(&self.app, &serial).map_or(true, |a| a.linux != "missing")
    }

    fn let_run(&self) {
        let Some(serial) = self.way() else { return };
        state().kept.given.insert(self.phone.clone());
        save(&self.app);
        adb::let_texts_run_alone(&self.app, &serial);
        // Some phones refuse a part of it: looked at beside the next question.
        state().phones.entry(self.phone.clone()).or_default().app = None;
        // Linux is more processes than Android lets an app have, unless it is told to.
        adb::child_limit_ready(&self.app, &serial, Duration::from_secs(8));
    }

    fn ask(&self, method: &str) -> Result<Said, NoAnswer> {
        let limit = if method == "status" { STATUS_LIMIT } else { DO_LIMIT };
        // An answer counts only with our app on the phone: where it is not, any other app
        // may have taken its door. Looked at beside the question, which takes as long.
        let answer = std::thread::scope(|both| {
            let look = (!self.app_was_seen()).then(|| both.spawn(|| self.look_at_the_app()));
            let arg = if method == "on" && self.mobile { json!({ "mobile": true }) } else { json!({}) };
            let answer = self.call(method, &arg, limit).and_then(|out| door::read(&out));
            match look.map(|look| look.join()) {
                Some(Ok(Ok(TheApp::Missing))) if answer.is_ok() => Err(NoAnswer::NoDoor),
                _ => answer,
            }
        });
        match &answer {
            Ok(said) => note(&self.app, &self.phone, said.clone()),
            Err(why) => {
                // No phone, no app on it yet: known from elsewhere, and asked again and again.
                if !matches!(why, NoAnswer::Gone | NoAnswer::NoDoor | NoAnswer::Locked) {
                    log::info!("texts: no answer to {method} ({why:?})");
                }
                not_heard(&self.app, &self.phone, why);
            }
        }
        answer
    }

    fn knows_app(&self) -> bool {
        matches!(self.look_at_the_app(), Ok(TheApp::Known(_)))
    }

    fn has_newer_app(&self) -> bool {
        match self.look_at_the_app() {
            Ok(TheApp::Known(build)) => build.is_newer(),
            app => app == Ok(TheApp::Newer),
        }
    }

    fn start(&self) -> Result<bool, String> {
        // Looked at anew each time: with every install the app lies somewhere else, and may be another one.
        let TheApp::Known(build) = self.look_at_the_app()? else {
            log::info!("texts: the app on the phone is no build of this computer's: not started");
            return Ok(false);
        };
        let serial = self.way().ok_or("the phone is not there")?;
        adb::run_adb_timeout(&self.app, &["-s", &serial, "shell", &build.start()], Duration::from_secs(20)).map(|_| true)
    }

    fn here(&self) -> bool {
        self.way().is_some()
    }

    fn doing(&self, what: Doing) {
        if self.told {
            show(&self.app, &self.phone, what);
        }
    }

    fn wait(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }

    fn called_off(&self) -> bool {
        CLOSING.load(Ordering::SeqCst) || state().phones.get(&self.phone).is_some_and(|one| one.called_off)
    }
}

/// Another step of the click, on the card. Not once the person has changed
/// their mind: from then on the card says that it is being switched off.
fn show(app: &AppHandle, phone: &str, what: Doing) {
    {
        let mut st = state();
        let one = st.phones.entry(phone.to_string()).or_default();
        if one.called_off && what == Doing::Asks {
            // The install that was called off has still to end, and hangs on this.
            one.ends_first = Some(what);
        } else if one.called_off && what != Doing::Off || one.doing == Some(what) {
            return;
        } else {
            one.doing = Some(what);
        }
    }
    log::info!("texts: {what:?}");
    changed(app);
}

/// What the phone said: for the card, and for what is remembered here. A phone
/// switched on or off from another computer is known from this.
fn note(app: &AppHandle, phone: &str, said: Said) {
    let (save_it, back, window) = {
        let mut st = state();
        let State { kept, phones } = &mut *st;
        let one = phones.entry(phone.to_string()).or_default();
        one.trouble = one.trouble.take().filter(|trouble| !is_over(trouble, &said));
        let switching_on = one.doing.is_some_and(|d| d != Doing::Off);
        let app = match &one.app {
            Some(TheApp::Known(build)) => Some(build.sha256.as_str()),
            _ => None,
        };
        let was_on = kept.phones.contains_key(phone);
        let remembered = remember(kept, phone, &one.name, app, &said, switching_on, dexremote::unix_now());
        // Switched off elsewhere, or a click that never got to "on". What our app was given goes
        // back then, but for as long as the phone needs that itself to put something back.
        let over = !said.on && one.doing.is_none() && (was_on || kept.given.contains(phone));
        let save_it = over && kept.given.insert(phone.to_string()) || remembered;
        let back = over && !said.left;
        let since = |yes: bool, before: Option<Instant>| yes.then(|| before.unwrap_or_else(Instant::now));
        one.left = since(said.left, one.left);
        one.closed = since(said.on && texts_are_there(&said) && said.linux == door::Linux::Installed, one.closed);
        one.down = since(said.on && said.linux == door::Linux::Installed, one.down);
        (one.no_door, one.locked, one.silent) = (false, false, 0);
        let up = said.linux == door::Linux::Running;
        one.said = Some(said);
        (save_it, back, one.window.clone().filter(|_| up))
    };
    // The phone was restarted under an open window: Messages is back in there before anybody clicks.
    if let Some(id) = window {
        crate::remote_desktop::runs(app, &id);
    }
    if save_it {
        save(app);
    }
    if back {
        // Beside whoever asked: it takes some calls to the phone.
        let p = OverAdb::quietly(app, phone);
        std::thread::spawn(move || p.take_back());
    }
}

/// The phone gave no answer: what that says about it, for the card and for
/// what is remembered here.
fn not_heard(app: &AppHandle, phone: &str, why: &NoAnswer) {
    let save_it = {
        let mut st = state();
        let State { kept, phones } = &mut *st;
        let one = phones.entry(phone.to_string()).or_default();
        match why {
            NoAnswer::NoDoor => {
                (one.no_door, one.said) = (true, None);
                if one.app == Some(TheApp::Missing) {
                    // Taken off the phone, and what was in it and what it was given with it.
                    kept.given.remove(phone) | kept.phones.remove(phone).is_some()
                } else {
                    // An older one is there, or it is being replaced at this moment.
                    kept.phones.get_mut(phone).is_some_and(|k| std::mem::take(&mut k.finished))
                }
            }
            NoAnswer::Locked => {
                one.locked = true;
                false
            }
            NoAnswer::Refused(_) | NoAnswer::Silent(_) => {
                one.silent += 1;
                false
            }
            // The phone list says so in a moment.
            NoAnswer::Gone => false,
        }
    };
    if save_it {
        save(app);
    }
}

/// Whether what stood in the way is over once the phone says this, however it was got round.
fn is_over(trouble: &Trouble, said: &Said) -> bool {
    match trouble {
        // It was to be off, and is: it was the answer that got lost.
        Trouble::StillOn => !said.on,
        // It was away for too long, and is here.
        Trouble::Gone | Trouble::Locked | Trouble::Silent => said.on,
        _ => said.on && texts_are_there(said),
    }
}

fn texts_are_there(said: &Said) -> bool {
    said.link == Link::Ready && matches!(said.linux, door::Linux::Installed | door::Linux::Running)
}

/// What is remembered of a phone that said this, whose `app` is this build that
/// this computer knows. True when it is to be written down.
///
/// A phone is never remembered on the word of an app that this computer does
/// not know: what is remembered has its part started without a click.
fn remember(kept: &mut Kept, phone: &str, name: &str, app: Option<&str>, said: &Said, switching_on: bool, now: u64) -> bool {
    if said.on {
        let new = !kept.phones.contains_key(phone);
        if new && app.is_none() {
            return false;
        }
        let k = kept.phones.entry(phone.to_string()).or_default();
        let finished = k.finished || texts_are_there(said);
        let alone = said.alone != k.alone;
        let named = !name.is_empty() && k.name != name;
        let app = app.filter(|app| k.app != *app);
        // The time to the hour is enough to know which phone was here last.
        let save_it = new || finished != k.finished || alone || named || app.is_some() || now > k.seen + 3600;
        if save_it {
            k.seen = now;
        }
        (k.finished, k.alone) = (finished, said.alone);
        if named {
            k.name = name.to_string();
        }
        if let Some(app) = app {
            k.app = app.to_string();
        }
        save_it
    } else if switching_on {
        // It says "off" until it was told, so it is not forgotten for that. But one that had
        // this on, and does not know of it, has got our app afresh, with all of the first
        // time before it.
        kept.phones.get_mut(phone).is_some_and(|k| std::mem::take(&mut k.finished))
    } else {
        kept.phones.remove(phone).is_some()
    }
}

// ── the click ──

#[derive(Clone, Copy, Debug)]
enum Job {
    On(May),
    Off,
}

/// Begin it for a phone. A second click while the first is at work joins it.
fn begin(app: &AppHandle, phone: &str, name: &str, job: Job) {
    let turn = {
        let mut st = state();
        let one = st.phones.entry(phone.to_string()).or_default();
        one.name = name.to_string();
        if one.doing.is_some() {
            return;
        }
        one.doing = Some(match job {
            Job::On(_) => Doing::App,
            Job::Off => Doing::Off,
        });
        (one.called_off, one.told_on, one.trouble, one.ends_first) = (false, false, None, None);
        one.turn.clone()
    };
    changed(app);
    let work = {
        let (app, phone) = (app.clone(), phone.to_string());
        move || {
            // The keeper may be starting the phone's part at this moment: after it.
            let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
            at_work(&app, &phone, job);
        }
    };
    if let Err(e) = std::thread::Builder::new().name("phonelink-work".into()).spawn(work) {
        log::error!("texts: no thread for the work: {e}");
        let mut st = state();
        let one = st.phones.entry(phone.to_string()).or_default();
        (one.doing, one.trouble) = (None, Some(Trouble::Failed));
    }
}

fn at_work(app: &AppHandle, phone: &str, job: Job) {
    let mobile = matches!(job, Job::On(may) if may.mobile);
    let p = OverAdb { app: app.clone(), phone: phone.to_string(), told: true, mobile };
    let mut end = match job {
        Job::On(may) => {
            log::info!("texts: switching them on ({may:?})");
            work::turn_on(&p, may)
        }
        Job::Off => switch_off(&p),
    };
    // Changed their mind on the way: whatever the phone was told already is taken back.
    let (called_off, told_on) = {
        let mut st = state();
        let one = st.phones.entry(phone.to_string()).or_default();
        // From here on it is an ordinary switching off, which waits for a phone that is away.
        one.ends_first = None;
        (std::mem::take(&mut one.called_off), one.told_on)
    };
    if called_off && matches!(job, Job::On(_)) {
        end = if told_on { switch_off(&p) } else { Err(Trouble::CalledOff) };
    }
    // Our app was given what it needs, and the phone never told "on", or it said no. Where it was
    // told and no answer came it may be on: the next answer says so (note).
    let for_nothing = {
        let st = state();
        let left = st.phones.get(phone).is_some_and(|one| one.left.is_some());
        st.kept.given.contains(phone) && !st.kept.phones.contains_key(phone) && !left
    };
    if for_nothing && (!told_on || matches!(&end, Ok(said) if !said.on)) {
        p.take_back();
    }
    log::info!("texts: {}", match &end {
        Ok(said) => format!("{} (linux {:?}, link {:?}, part {})", if said.on { "on" } else { "off" }, said.linux, said.link, said.helper),
        Err(Trouble::CalledOff) => "off".into(),
        Err(why) => format!("stopped: {why:?}"),
    });
    {
        let mut st = state();
        let one = st.phones.entry(phone.to_string()).or_default();
        one.doing = None;
        one.trouble = end.err().filter(|why| *why != Trouble::CalledOff);
        // The phone was just asked.
        one.again = Again { looked: true, ..Default::default() };
    }
    if !CLOSING.load(Ordering::SeqCst) {
        changed(app);
    }
}

/// Switch it off, and tidy up after it: what the phone's app was given for it
/// goes back.
fn switch_off(p: &OverAdb) -> Result<Said, Trouble> {
    // The window with Messages goes at once. Left open, it would say in a moment that somebody
    // has closed Linux on the phone.
    let window = state().phones.get_mut(&p.phone).and_then(|one| one.window.take());
    if let Some(id) = window {
        crate::remote_desktop::close_program(&p.app, &id);
    }
    match work::turn_off(p) {
        // A phone whose app does not know the texts has none switched on.
        ended @ (Ok(_) | Err(Trouble::NoDoor)) => {
            {
                let mut st = state();
                st.kept.phones.remove(&p.phone);
                // Before anything is taken back: from here on the phone may be gone at any moment.
                st.kept.given.insert(p.phone.clone());
            }
            save(&p.app);
            // While something is left there, the phone needs what it was given for that: later (Next::Tidy).
            if !ended.is_ok_and(|said| said.left) {
                p.take_back();
            }
            Err(Trouble::CalledOff)
        }
        // The phone did not hear it, and still has it on.
        Err(_) => Err(Trouble::StillOn),
    }
}

/// A desktop of ours is open on the phone, by any of the ways to it.
fn desktop_open(app: &AppHandle, phone: &str) -> bool {
    adb::recent_devices(app, Duration::from_secs(5))
        .iter()
        .filter(|d| apps::phone_id(d) == phone)
        .any(|d| crate::scrcpy::session_display_id(app, &format!("{}|desktop", d.serial)).is_some())
}

// ── the keeper ──

fn keep(app: AppHandle) {
    loop {
        {
            let (rung, bell) = bell();
            let (mut rung, _) = bell.wait_timeout_while(rung.lock().unwrap(), KEEP_EVERY, |r| !*r).unwrap();
            *rung = false;
        }
        if CLOSING.load(Ordering::SeqCst) {
            return;
        }
        let devices = adb::recent_devices(&app, Duration::from_secs(5));
        // Closed by its cross, a window waits for nothing any more. Asked before the lock is taken.
        let windows: Vec<String> = state().phones.values().filter_map(|one| one.window.clone()).collect();
        let gone: Vec<String> = windows.into_iter().filter(|id| !crate::remote_desktop::is_open(&app, id)).collect();
        let mut here: HashMap<String, String> = HashMap::new();
        for d in devices.iter().filter(|d| d.state == "device") {
            here.entry(apps::phone_id(d)).or_insert_with(|| apps::device_name(d));
        }
        let way = |phone: &str| {
            let serial = apps::best_serial(&devices, phone)?;
            let since = adb::attached_at(&serial)?;
            Some((serial, since))
        };
        {
            let mut st = state();
            for phone in here.keys() {
                st.phones.entry(phone.clone()).or_default();
            }
            for (phone, one) in st.phones.iter_mut() {
                one.attached(way(phone));
                one.window = one.window.take().filter(|id| !gone.contains(id));
            }
        }
        for (phone, name) in here {
            let Some((serial, since)) = way(&phone) else { continue };
            // Not over a cable that has not settled: a Samsung phone restarts adbd about 5 s
            // after it is plugged in, and that ends whatever adb just started.
            if since.elapsed() < apps::CABLE_SETTLE {
                continue;
            }
            let next = taken_on(&phone, &name);
            if next == Next::Nothing {
                continue;
            }
            // Each phone for itself: one that goes away in the middle is waited for, minutes
            // on end, and the others are not to wait with it.
            let app = app.clone();
            let work = move || {
                keep_one(&app, &phone, &serial, next);
                state().phones.entry(phone).or_default().keeping = false;
                changed(&app);
                // What there is to do about what was found is done now, and not at the next look round.
                wake();
            };
            if let Err(e) = std::thread::Builder::new().name("phonelink-keep-one".into()).spawn(work) {
                log::error!("texts: no thread for a phone: {e}");
            }
        }
    }
}

/// What there is to do for an attached phone. It is taken on with the answer:
/// a phone has one thing done to it at a time.
fn taken_on(phone: &str, name: &str) -> Next {
    let now = Instant::now();
    let mut st = state();
    let on = st.kept.phones.contains_key(phone);
    let one = st.phones.entry(phone.to_string()).or_default();
    one.name = name.to_string();
    if one.doing.is_some() || one.keeping {
        return Next::Nothing;
    }
    let next = match one.again.next(on, one.part_is_down(), now) {
        Next::Nothing if one.is_untidy(now) => Next::Tidy,
        Next::Nothing if on && !one.asking && one.window_waits(now) => Next::Look,
        next => next,
    };
    one.keeping = next != Next::Nothing;
    next
}

/// One attached phone: looked at once, and its part started if it does not run.
fn keep_one(app: &AppHandle, phone: &str, serial: &str, next: Next) {
    let p = OverAdb::quietly(app, phone);
    let (on, given, was_locked) = {
        let st = state();
        (st.kept.phones.contains_key(phone), st.kept.given.contains(phone), st.phones.get(phone).is_some_and(|one| one.locked))
    };
    match next {
        Next::Nothing => {}
        // Asking at the door starts our app on the phone, and wakes one its owner
        // had stopped. A phone nobody here switched this on for (another computer
        // may have) is asked only if its Linux is up.
        Next::Look if !on && !given && !adb::phone_linux_runs(app, serial) => looked_at(phone, Came::Answer),
        Next::Look => {
            // While it is locked, only whether it still is: that starts nothing on the phone.
            let answer = if was_locked && p.locked(serial) { Err(NoAnswer::Locked) } else { p.ask("status") };
            // Its cable went out in the middle of a click that was then called off, or right after
            // "Turn off". With the answer "off" everything goes back (note); an app that does not
            // know the texts any more still has it.
            if given && !on && answer == Err(NoAnswer::NoDoor) {
                p.take_back();
            }
            looked_at(phone, match answer {
                Err(NoAnswer::Locked) if on || given => Came::NotYet,
                Err(NoAnswer::NoDoor) if on => Came::NotYet,
                // Not every way over Wi-Fi ends with what the phone switched on for itself.
                Ok(said) if said.loan && work::part_is_down(&said) && !apps::on_cable(serial) => Came::NotYet,
                Err(NoAnswer::Silent(_) | NoAnswer::Gone | NoAnswer::Locked) => Came::Nothing,
                Ok(_) | Err(NoAnswer::NoDoor | NoAnswer::Refused(_)) => Came::Answer,
            });
        }
        Next::Start => {
            let (turn, said) = {
                let mut st = state();
                let one = st.phones.entry(phone.to_string()).or_default();
                one.starting = true;
                one.again.started(Instant::now());
                (one.turn.clone(), one.said.clone())
            };
            changed(app);
            log::info!("texts [{serial}] the phone's part does not run: starting it");
            {
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(said) = said {
                    let said = work::start_part(&p, said);
                    log::info!("texts [{serial}] the phone's part {}", if said.helper { "runs again" } else { "did not come up" });
                }
            }
            state().phones.entry(phone.to_string()).or_default().starting = false;
        }
        Next::Tidy => {
            state().phones.entry(phone.to_string()).or_default().tidied = Some(Instant::now());
            // By itself, as a rule: with that answer what our app was given goes back too (note).
            if p.ask("status").is_ok_and(|said| !said.left) {
                return;
            }
            log::info!("texts [{serial}] switched off, with something still to put back: starting the phone's part for it");
            if p.start().is_ok_and(|started| started) {
                // The phone puts it back at the next question that finds its part there. Not
                // once somebody has clicked, who is at the door from then on.
                for _ in 0..5 {
                    std::thread::sleep(Duration::from_secs(3));
                    let clicked = state().phones.get(phone).is_some_and(|one| one.doing.is_some());
                    if clicked || p.ask("status").is_ok_and(|said| !said.left) {
                        break;
                    }
                }
            }
        }
    }
}

fn looked_at(phone: &str, came: Came) {
    if let Some(one) = state().phones.get_mut(phone) {
        one.again.looked_at(came, Instant::now());
    }
}

// ── what the page asks ──

/// The view of `phone`; None for one there is nothing to say about.
fn view_of(phone: &str, here: bool) -> Option<View> {
    let st = state();
    let kept = st.kept.phones.get(phone);
    let one = st.phones.get(phone);
    if !here && kept.is_none() && one.is_none_or(|one| one.doing.is_none() && one.trouble.is_none()) {
        return None;
    }
    let name = one.map(|one| one.name.as_str()).filter(|n| !n.is_empty()).or(kept.map(|k| k.name.as_str())).unwrap_or("Your phone");
    let blank = One::default();
    let one = one.unwrap_or(&blank);
    let facts = Facts {
        here,
        doing: one.doing,
        trouble: one.trouble.as_ref(),
        said: one.said.as_ref(),
        no_door: one.no_door,
        // While it is being asked once more, the card says that, and not what came of it before.
        silent: one.silent > 0 && !one.asking,
        locked: one.locked,
        on: kept.is_some(),
        finished: kept.is_some_and(|k| k.finished),
        starting: one.starting || kept.is_some() && one.part_is_down() && one.again.left(Instant::now()),
        newer: one.app == Some(TheApp::Newer),
        closed: one.closed.is_some_and(|since| since.elapsed() >= CLOSED_AFTER),
        update: one.update,
        ends_first: one.ends_first,
        linux: one.linux.as_deref(),
        old_app: one.no_door && matches!(one.app, Some(TheApp::Strange | TheApp::Known(_))),
        refused: one.refused && matches!(one.app, Some(TheApp::Known(_))),
        alone: kept.is_some_and(|k| k.alone),
    };
    Some(view::view(phone, name, &facts))
}

/// What the card shows for the phone `serial` is a way to. With `ask` the phone
/// is asked first, unless it is being asked already or the click is at work,
/// which hears from it itself. Without a `serial`, no phone being attached: the
/// phone the click was at work for, else the one last seen here with this on.
#[tauri::command(async)]
pub fn phonelink_state(app: AppHandle, serial: Option<String>, ask: bool) -> Option<View> {
    let Some(serial) = serial else {
        let phone = {
            let st = state();
            let at_work = st.phones.iter().find(|(_, one)| one.doing.is_some()).map(|(phone, _)| phone.clone());
            at_work.or_else(|| st.kept.phones.iter().max_by_key(|(_, k)| k.seen).map(|(phone, _)| phone.clone()))
        };
        return phone.and_then(|phone| view_of(&phone, false));
    };
    let (phone, name) = crate::send::phone_of(&app, &serial);
    let asks = {
        let mut st = state();
        let one = st.phones.entry(phone.clone()).or_default();
        one.name = name;
        let asks = ask && one.doing.is_none() && !one.asking && !one.starting;
        one.asking |= asks;
        asks
    };
    if asks {
        let p = OverAdb::quietly(&app, &phone);
        let _ = p.ask("status");
        state().phones.entry(phone.clone()).or_default().asking = false;
        // Its part may be found down here first: the keeper starts it at once.
        wake();
    }
    view_of(&phone, is_here(&app, &phone))
}

fn is_here(app: &AppHandle, phone: &str) -> bool {
    apps::best_serial(&adb::recent_devices(app, Duration::from_secs(3)), phone).is_some()
}

/// Whether the phone at this Wi-Fi name is there only because it has switched
/// its Wireless debugging on for itself, for half a minute ([`Said::loan`]).
/// Nothing is opened on such a phone by itself: a desktop there would stop our
/// app, and with it the Linux that the phone is about to start its part for.
#[tauri::command(async)]
pub fn phonelink_on_loan(app: AppHandle, serial: String) -> bool {
    let mut args = vec!["-s".to_string(), serial, "shell".into()];
    args.extend(dexremote::usb::call_args(door::DOOR, "status", &json!({})));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    adb::run_adb_quiet_timeout(&app, &args, STATUS_LIMIT).is_ok_and(|out| door::read(&out).is_ok_and(|said| said.loan))
}

/// "Turn on", "Try again", "Update". `close_linux` and `replace`: what the
/// person said yes to in the card, for a phone that needs it ([`May`]). `mobile`:
/// "Use mobile data".
#[tauri::command(async)]
pub fn phonelink_on(app: AppHandle, serial: String, close_linux: bool, replace: bool, mobile: bool) -> Option<View> {
    let (phone, name) = crate::send::phone_of(&app, &serial);
    begin(&app, &phone, &name, Job::On(May { linux_may_end: close_linux, other_copy_goes: replace, mobile }));
    view_of(&phone, true)
}

/// "Turn off", and "Stop" while it is being switched on. By the phone's own id,
/// for its cable may be out at that moment.
#[tauri::command(async)]
pub fn phonelink_off(app: AppHandle, phone: String) -> Option<View> {
    let (at_work, name) = {
        let mut st = state();
        let one = st.phones.entry(phone.clone()).or_default();
        if one.doing.is_some_and(|d| !matches!(d, Doing::Off | Doing::OffBack | Doing::OffUnlock)) {
            // The work stops at its next step and switches off after itself (at_work).
            (one.called_off, one.ends_first, one.doing) = (true, one.doing, Some(Doing::Off));
        }
        (one.doing.is_some(), one.name.clone())
    };
    if at_work {
        changed(&app);
    } else {
        begin(&app, &phone, &name, Job::Off);
    }
    view_of(&phone, is_here(&app, &phone))
}

/// "Not now", for something that stood in the way: the card goes back to what
/// the phone says. By the phone's own id, for it may be away.
#[tauri::command(async)]
pub fn phonelink_dismiss(app: AppHandle, phone: String) -> Option<View> {
    if let Some(one) = state().phones.get_mut(&phone) {
        one.trouble = None;
    }
    view_of(&phone, is_here(&app, &phone))
}

/// "Forget this phone", for one that is not attached: sold, or set back to how
/// it was new. Nothing is told to it, and one that comes back with this on is
/// known again when it is looked at.
#[tauri::command(async)]
pub fn phonelink_forget(app: AppHandle, phone: String) -> Option<View> {
    if !is_here(&app, &phone) {
        let mut st = state();
        st.kept.phones.remove(&phone);
        st.kept.given.remove(&phone);
        st.phones.remove(&phone);
        drop(st);
        save(&app);
    }
    view_of(&phone, is_here(&app, &phone))
}

/// The program the texts come in, as it calls itself in Linux.
pub(crate) const PROGRAM: &str = "Messages";
/// ...and by its entry in Linux's menu, as the phone's list of Linux apps has it.
pub(crate) const PROGRAM_ID: &str = "oadx-messages";

/// "Open Messages": the screen of the phone's Linux in its own window here. It
/// is Messages and nothing else, or in a Linux with a desktop that desktop, with
/// Messages in front.
///
/// The window of the Linux tab (remote_desktop.rs), not the phone's Android
/// desktop: it is Linux and nothing else, straight from the phone's encoder
/// over the cable, and there is nothing to set up on the phone first. Remote
/// access stays as it is, off if it was off, and nothing is paired for this: the
/// phone is asked for its id each time (it has another one once our app was put
/// on it afresh), and the window finds it by that over adb. The window and the
/// phone's own start of Messages go side by side, since both take their moment.
///
/// `remote`: this computer cannot decode the phone's video, and the person said
/// yes to remote access for this phone, whose own page needs no decoder.
///
/// Its error is a word, which the page puts into a sentence.
#[tauri::command]
pub async fn phonelink_open(app: AppHandle, serial: String, remote: bool) -> Result<(), String> {
    let p = {
        let app = app.clone();
        let found = tauri::async_runtime::spawn_blocking(move || {
            let (phone, _) = crate::send::phone_of(&app, &serial);
            OverAdb::quietly(&app, &phone)
        });
        Arc::new(found.await.map_err(|e| e.to_string())?)
    };
    let messages = {
        let p = p.clone();
        tauri::async_runtime::spawn_blocking(move || messages_in_front(&p))
    };
    let way = {
        let p = p.clone();
        tauri::async_runtime::spawn_blocking(move || p.way()).await.map_err(|e| e.to_string())?.ok_or("gone")?
    };
    let id = if remote {
        crate::remote::remote_pair_usb(app.clone(), way, true).await.map(|phone| phone.id)
    } else {
        crate::remote::phone_on_adb(app.clone(), way).await
    };
    let no_window = |e: String| {
        log::warn!("texts: no window for the phone's Linux: {e}");
        "window".to_string()
    };
    let id = id.map_err(no_window)?;
    crate::remote_desktop::note_shows(&id, is_small(&p.phone).then_some(PROGRAM));
    crate::remote_desktop::remote_open_desktop(app.clone(), id.clone()).await.map_err(no_window)?;
    state().phones.entry(p.phone.clone()).or_default().window = Some(id);
    apps::emit_windows(&app);
    messages.await.map_err(|e| e.to_string())?
}

/// The phones whose Messages is open in a window here, for the dot under its icon in the Apps tab. With a
/// desktop that window shows the desktop, and the icon opens a window of Messages' own (apps/mod.rs).
pub(crate) fn shown(app: &AppHandle) -> Vec<String> {
    let windows = small_ones(&state().phones);
    windows.into_iter().filter(|(_, id)| crate::remote_desktop::is_open(app, id)).map(|(phone, _)| phone).collect()
}

/// The phones with a window onto a Linux that has no desktop, and the id that window goes by.
fn small_ones(phones: &HashMap<String, One>) -> Vec<(String, String)> {
    let small = phones.iter().filter(|(_, one)| one.said.as_ref().is_some_and(|said| said.small));
    small.filter_map(|(phone, one)| Some((phone.clone(), one.window.clone()?))).collect()
}

/// A window of this app has been closed. Where it showed a phone's Linux, it waits for nothing any more, and
/// the dot under the icon goes with it.
pub(crate) fn window_closed(app: &AppHandle, label: &str) {
    let ours = forget_window(&mut state().phones, label);
    if ours {
        apps::emit_windows(app);
    }
}

/// False when it was the window of nobody here.
fn forget_window(phones: &mut HashMap<String, One>, label: &str) -> bool {
    let this = |one: &&mut One| one.window.as_deref().is_some_and(|id| crate::remote_desktop::label_for(id) == label);
    phones.values_mut().find(this).and_then(|one| one.window.take()).is_some()
}

/// Whether the Linux on `phone` has no desktop, as the phone said last.
fn is_small(phone: &str) -> bool {
    state().phones.get(phone).and_then(|one| one.said.as_ref()).is_some_and(|said| said.small)
}

/// The phone's half of it: its Linux up, and Messages in front there.
/// An error is the page's word for why not.
fn messages_in_front(p: &OverAdb) -> Result<(), String> {
    let answer = p.call("open", &json!({ "what": "messages" }), DO_LIMIT).and_then(|out| door::read_ok(&out));
    answer.map_err(|why| {
        log::warn!("texts: Messages could not be opened on the phone ({why:?})");
        match why {
            NoAnswer::Refused(code) => code,
            NoAnswer::Gone => "gone".into(),
            NoAnswer::Locked => "locked".into(),
            NoAnswer::NoDoor | NoAnswer::Silent(_) => "silent".into(),
        }
    })
}

// ── phonelink.json ──

fn kept_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("phonelink.json"))
}

fn load(app: &AppHandle) -> Kept {
    kept_path(app).and_then(|p| std::fs::read(p).ok()).map(|b| parse_kept(&b)).unwrap_or_default()
}

/// phonelink.json as written, phone by phone: one that cannot be read is left
/// out, and the rest stand.
fn parse_kept(bytes: &[u8]) -> Kept {
    let mut kept = Kept::default();
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(bytes) else { return kept };
    for (key, v) in map {
        if key == "phones" {
            for (phone, v) in v.as_object().into_iter().flatten() {
                if let Ok(k) = serde_json::from_value(v.clone()) {
                    kept.phones.insert(phone.clone(), k);
                }
            }
        } else if key == "given" {
            kept.given.extend(v.as_array().into_iter().flatten().filter_map(|phone| phone.as_str().map(String::from)));
        } else {
            kept.other.insert(key, v);
        }
    }
    kept
}

fn save(app: &AppHandle) {
    static SAVING: Mutex<()> = Mutex::new(());
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let kept = state().kept.clone();
    let Some(path) = kept_path(app) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(&kept) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dot under Messages in the Apps tab: there while its window is, and only where that window is Messages.
    #[test]
    fn an_open_window_is_known_until_it_is_closed() {
        let one = |id: Option<&str>, small: bool| One {
            window: id.map(String::from),
            said: Some(door::read(&door::printed(&json!({"ok": true, "on": true, "linux": "running", "small": small}).to_string())).unwrap()),
            ..Default::default()
        };
        let mut phones = HashMap::from([
            ("N55".to_string(), one(Some("aa11"), true)),
            ("S24".to_string(), one(Some("bb22"), false)),
            ("S25".to_string(), one(None, true)),
            ("A13".to_string(), One { window: Some("cc33".into()), ..Default::default() }),
        ]);
        assert_eq!(small_ones(&phones), [("N55".to_string(), "aa11".to_string())]);
        assert!(!forget_window(&mut phones, "main"));
        assert!(!forget_window(&mut phones, &crate::remote_desktop::phone_label_for("aa11")), "the phone's own screen is another window");
        assert!(forget_window(&mut phones, &crate::remote_desktop::label_for("aa11")));
        assert_eq!(small_ones(&phones), []);
        assert!(!forget_window(&mut phones, &crate::remote_desktop::label_for("aa11")), "it is closed once");
        assert_eq!(phones["S24"].window.as_deref(), Some("bb22"));
    }

    #[test]
    fn what_is_remembered_survives_a_page_it_cannot_read() {
        let kept = parse_kept(
            br#"{"phones": {"R5": {"name": "Galaxy S24", "finished": true, "seen": 5}, "bad": 7, "new": {"later": true}}, "given": ["R5", 7], "future": {"x": 1}}"#,
        );
        assert_eq!(kept.phones.len(), 2);
        assert!(kept.given.contains("R5") && kept.given.len() == 1);
        assert!(kept.phones["R5"].finished && !kept.phones["new"].finished);
        assert_eq!(kept.other["future"], json!({"x": 1}));
        let back: Value = serde_json::from_slice(&serde_json::to_vec(&kept).unwrap()).unwrap();
        assert_eq!(back["future"], json!({"x": 1}));
        assert_eq!(parse_kept(&serde_json::to_vec(&kept).unwrap()), kept);
        assert_eq!(parse_kept(b"not json"), Kept::default());
    }

    #[test]
    fn a_phone_is_remembered_while_it_has_this_on() {
        let said = |json: Value| door::read(&door::printed(&json.to_string())).unwrap();
        let on = said(json!({"ok": true, "on": true, "linux": "running", "link": "ready", "helper": true}));
        let off = said(json!({"ok": true, "on": false, "linux": "missing"}));
        let mut kept = Kept::default();
        let mut hears = |said: &Said, switching_on, now| {
            let written = remember(&mut kept, "R5", "Galaxy S24", Some("a1"), said, switching_on, now);
            (written, kept.phones.get("R5").map(|k| (k.finished, k.seen)))
        };
        assert_eq!(hears(&on, false, 5000), (true, Some((true, 5000))));
        // The same again within the hour is not worth a write.
        assert_eq!(hears(&on, false, 8600), (false, Some((true, 5000))));
        assert_eq!(hears(&on, false, 8601), (true, Some((true, 8601))));
        // "Off" in the middle of a click: its app was put on it afresh, and all is before it again.
        assert_eq!(hears(&off, true, 8602), (true, Some((false, 8601))));
        assert_eq!(hears(&off, true, 8603), (false, Some((false, 8601))));
        // "Off" without one: somebody switched it off elsewhere.
        assert_eq!(hears(&off, false, 8604), (true, None));
        assert_eq!(hears(&off, false, 8605), (false, None));
    }

    #[test]
    fn a_trouble_ends_with_the_answer_that_ends_it() {
        let said = |json: Value| door::read(&door::printed(&json.to_string())).unwrap();
        let on = said(json!({"ok": true, "on": true, "linux": "installing", "link": "pc"}));
        let there = said(json!({"ok": true, "on": true, "linux": "running", "link": "ready", "helper": true}));
        let off = said(json!({"ok": true, "on": false, "linux": "installed"}));
        let over = |t: Trouble| [is_over(&t, &on), is_over(&t, &there), is_over(&t, &off)];
        // It was to be switched off, and the answer to that got lost.
        assert_eq!(over(Trouble::StillOn), [false, false, true]);
        assert_eq!(over(Trouble::Gone), [true, true, false]);
        assert_eq!(over(Trouble::LinuxRuns), [false, true, false]);
        assert_eq!(over(Trouble::Newer), [false, true, false]);
    }

    #[test]
    fn the_end_of_this_app_waits_for_what_is_to_go_back_and_nothing_else() {
        let mut st = State::default();
        st.phones.insert("R5".into(), One { doing: Some(Doing::On), ..Default::default() });
        assert!(!owes(&st), "nothing was given yet");
        st.kept.given.insert("R5".into());
        assert!(owes(&st));
        st.kept.phones.insert("R5".into(), KeptPhone::default());
        assert!(!owes(&st), "the phone said that it is on, and goes on with that");
        st.kept.phones.clear();
        st.phones.get_mut("R5").unwrap().doing = None;
        assert!(!owes(&st), "nobody is at it: it is done when this app is next open");
    }

    #[test]
    fn nobody_is_remembered_on_a_strangers_word() {
        let on = door::read(&door::printed(r#"{"ok": true, "on": true, "linux": "running", "link": "ready", "helper": false}"#)).unwrap();
        let mut kept = Kept::default();
        // An app this computer does not know says that texts are on: at the click too.
        for switching_on in [false, true] {
            assert!(!remember(&mut kept, "R5", "Galaxy S24", None, &on, switching_on, 5000));
            assert_eq!(kept.phones.len(), 0);
        }
        assert!(remember(&mut kept, "R5", "Galaxy S24", Some("a1"), &on, false, 5000));
        assert_eq!(kept.phones["R5"].app, "a1");
        // Another build of ours came there; then one that is not from here, which changes nothing.
        assert!(remember(&mut kept, "R5", "Galaxy S24", Some("b2"), &on, false, 5001));
        assert!(!remember(&mut kept, "R5", "Galaxy S24", None, &on, false, 5002));
        assert_eq!(kept.phones["R5"].app, "b2");
    }

    #[test]
    fn the_keeper_looks_once_and_starts_a_few_times() {
        let t = Instant::now();
        let mut a = Again::default();
        assert_eq!(a.next(false, false, t), Next::Look);
        a.looked_at(Came::Answer, t);
        // One look is enough for a phone whose part runs, or that does not have this on.
        assert_eq!(a.next(true, false, t), Next::Nothing);
        assert_eq!(a.next(false, true, t), Next::Nothing);
        // Its part is down: at once, after half a minute, after two more, and then no more.
        let mut now = t;
        for wait in [0, 30, 120] {
            if wait > 0 {
                assert_eq!(a.next(true, true, now + Duration::from_secs(wait - 1)), Next::Nothing);
            }
            now += Duration::from_secs(wait);
            assert_eq!(a.next(true, true, now), Next::Start);
            a.started(now);
        }
        assert!(!a.left(now));
        assert_eq!(a.next(true, true, now + Duration::from_secs(1799)), Next::Nothing);
        // A computer the phone stays plugged into for days does try again some time.
        now += AGAIN_REST;
        assert_eq!(a.next(true, true, now), Next::Start);
        a.started(now);
        assert_eq!((a.starts, a.left(now)), (1, true));
    }

    #[test]
    fn a_window_that_says_linux_is_closed_has_the_phone_asked_for_a_while() {
        let t = Instant::now();
        let waits = |window: Option<&str>, down: Option<Instant>, at: Duration| {
            One { window: window.map(String::from), down, ..Default::default() }.window_waits(t + at)
        };
        assert!(waits(Some("f00d"), Some(t), Duration::ZERO));
        assert!(waits(Some("f00d"), Some(t), WINDOW_WAITS - Duration::from_millis(1)));
        // Somebody has closed Linux on the phone, and left the window standing there.
        assert!(!waits(Some("f00d"), Some(t), WINDOW_WAITS));
        // Linux is up, or no window is there to come back.
        assert!(!waits(Some("f00d"), None, Duration::ZERO));
        assert!(!waits(None, Some(t), Duration::ZERO));
    }

    #[test]
    fn a_phone_that_does_not_answer_is_asked_three_times() {
        let t = Instant::now();
        let mut a = Again::default();
        for n in 0..3 {
            assert_eq!(a.next(true, false, t + Duration::from_secs(30 * n)), Next::Look);
            a.looked_at(Came::Nothing, t + Duration::from_secs(30 * n));
            assert_eq!(a.next(true, false, t + Duration::from_secs(30 * n + 1)), Next::Nothing);
        }
        assert_eq!(a.next(true, false, t + Duration::from_secs(9999)), Next::Nothing);
    }

    #[test]
    fn a_locked_phone_is_looked_at_for_as_long_as_it_takes() {
        let mut now = Instant::now();
        let mut a = Again::default();
        // Restarted in the evening, and unlocked in the morning.
        for _ in 0..500 {
            assert_eq!(a.next(true, false, now), Next::Look);
            a.looked_at(Came::NotYet, now);
            assert_eq!(a.next(true, false, now + NOT_YET - Duration::from_millis(1)), Next::Nothing);
            now += NOT_YET;
        }
        a.looked_at(Came::Answer, now);
        assert_eq!(a.next(true, true, now), Next::Start);
        for state in ["BOOTING", "RUNNING_LOCKED\r\n", "RUNNING_UNLOCKING", "User is not started: 0"] {
            assert!(is_locked(state), "{state}");
        }
        assert!(!is_locked("RUNNING_UNLOCKED\r\n"));
        assert!(!is_locked(""), "no word is no lock");
    }

    #[test]
    fn a_phone_is_tidied_up_once_in_a_while_and_no_more() {
        let off = Instant::now();
        let mut one = One { left: Some(off), ..Default::default() };
        // It does that itself, as a rule.
        assert!(!one.is_untidy(off + TIDIES_ITSELF - Duration::from_millis(1)));
        let now = off + TIDIES_ITSELF;
        assert!(one.is_untidy(now));
        one.tidied = Some(now);
        assert!(!one.is_untidy(now + Duration::from_secs(599)));
        assert!(one.is_untidy(now + TIDY_EVERY));
        // Never an app that is not from here.
        one.app = Some(TheApp::Strange);
        assert!(!one.is_untidy(now + TIDY_EVERY));
        assert!(!One::default().is_untidy(now));
    }

    #[test]
    fn only_a_part_of_an_app_from_here_is_started() {
        let said = door::read(&door::printed(r#"{"ok": true, "on": true, "helper": false}"#)).unwrap();
        let build = part::read(&part::printed(&"a1".repeat(32), 340)).unwrap();
        let down = |app| One { said: Some(said.clone()), app, ..Default::default() }.part_is_down();
        assert!(down(Some(TheApp::Known(build))));
        // Not looked at yet: that comes first (OverAdb::start).
        assert!(down(None));
        assert!(!down(Some(TheApp::Strange)));
        assert!(!down(Some(TheApp::Missing)));
        assert!(!One::default().part_is_down());
    }

    /// The phone has its Wireless debugging on for itself, and tries to start
    /// its part over that.
    #[test]
    fn a_phone_that_tries_itself_is_helped_on_a_cable_only() {
        let said = door::read(&door::printed(r#"{"ok": true, "on": true, "helper": false, "loan": true}"#)).unwrap();
        let down = |serial: &str, said: &Said| {
            let way = Some((serial.to_string(), Instant::now()));
            One { said: Some(said.clone()), way, ..Default::default() }.part_is_down()
        };
        assert!(down("PHONE1", &said));
        for wifi in ["adb-PHONE1-abCdEf._adb-tls-connect._tcp", "192.168.1.5:41234"] {
            assert!(!down(wifi, &said), "{wifi}");
            assert!(down(wifi, &Said { loan: false, ..said.clone() }), "{wifi}");
        }
        assert!(!down("PHONE1", &Said { helper: true, ..said.clone() }));
    }

    #[test]
    fn the_end_of_this_app_waits_for_a_click_that_must_not_end_there() {
        let owes = |doing: Doing, on: bool, given: bool| {
            let mut st = State::default();
            st.phones.insert("PHONE1".into(), One { doing: Some(doing), ..Default::default() });
            if on {
                st.kept.phones.insert("PHONE1".into(), KeptPhone::default());
            }
            if given {
                st.kept.given.insert("PHONE1".into());
            }
            super::owes(&st)
        };
        // "Turn off": from the click on, while the phone still has this on.
        assert!(owes(Doing::Off, true, true) && owes(Doing::Off, true, false));
        assert!(owes(Doing::On, false, true), "the app there keeps what it was given for nothing");
        assert!(!owes(Doing::App, false, false), "nothing was given yet");
        assert!(!owes(Doing::Start, true, true), "the phone goes on by itself");
        // One that is away does not hear it in these seconds either.
        assert!(!owes(Doing::OffBack, true, true));
        assert!(!super::owes(&State::default()));
    }
}
