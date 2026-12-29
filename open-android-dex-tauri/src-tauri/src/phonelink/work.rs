//! The click, step by step: our app on the phone, what that app may do while
//! nobody looks at it, "on" at its door, and the phone's own part started,
//! which only a shell can. From then on the phone gets there by itself, with
//! this app closed and the cable out.
//!
//! The steps know the phone only as [`Phone`], so the tests can play one that
//! goes away in the middle, asks its owner something or has no room.

use std::time::Duration;

use super::door::{NoAnswer, Problem, Said};
use crate::adb::{install_no, InstallNo, NotPut};

/// How often a phone that is waited for, or that was told something, is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How many looks a phone that went away in the middle gets to come back:
/// three minutes, for somebody to put the cable back in.
const LOOKS_FOR_IT: u32 = 180;
/// How many times one step is begun again after the phone was away. A Samsung
/// phone restarts adbd about 5 s after it is plugged in, so a click right after
/// that loses its connection once or twice.
const TRIES: u32 = 5;
/// How many looks the phone's part gets to come up. The door asks after it at
/// most every 2 s, and a slow phone takes some seconds to start it.
const LOOKS_FOR_THE_PART: u32 = 15;

/// What the person said yes to in the card, on top of the click.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct May {
    /// Linux may close, so that the app under it can be updated.
    pub linux_may_end: bool,
    /// The copy of our app that is there may be taken off, and whatever is in it with it.
    pub other_copy_goes: bool,
    /// Linux may be downloaded over the phone's mobile data.
    pub mobile: bool,
}

/// What this computer is doing for a phone, for the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Doing {
    /// Putting our app on it.
    App,
    /// The same, and the phone has asked its owner something about it.
    Asks,
    /// Telling the app what it may do, and that this is on.
    On,
    /// Starting the phone's own part.
    Start,
    /// Waiting for the phone, which went away in the middle.
    Back,
    /// Waiting for somebody to unlock it, for the first time since it started.
    Unlock,
    /// Switching it off.
    Off,
    /// The same, and waiting for the phone.
    OffBack,
    OffUnlock,
}

/// Why it did not get where it was going.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Trouble {
    /// This copy of the app came without the phone's.
    NoApk,
    /// The phone asked its owner about the app, and got no answer, or a no.
    Asked,
    /// The phone takes no apps from a computer until its owner allows it.
    Restricted,
    NoRoom,
    /// A copy of our app is there that an update cannot replace, and there may be a Linux in it.
    OtherCopy,
    /// That copy was to go, and would not: another profile of the phone has it too.
    CopyStays,
    /// Linux is running on the phone, and the app under it is too old for this.
    LinuxRuns,
    /// The app there is from a newer version than this computer's, and stays.
    Newer,
    /// The phone went away and did not come back.
    Gone,
    /// It was restarted, and nobody unlocked it.
    Locked,
    /// It is there, and gives no answer that can be read.
    Silent,
    /// Its app does not know the texts, though it is the one this app brings.
    NoDoor,
    /// The app would not go on, for a reason adb gave no name.
    Failed,
    /// It was to be switched off, and the phone did not hear it.
    StillOn,
    /// The person changed their mind, or this app is closing.
    CalledOff,
}

/// The phone, as the work needs it: over adb in the app, played in the tests.
pub(super) trait Phone {
    /// This build's app on the phone, unless it is there already.
    fn put_app(&self, may: May) -> Result<(), NotPut>;
    /// Whether there is a Linux inside the app that is there now, or may be.
    fn has_linux(&self) -> bool;
    /// What the app needs to go on by itself.
    fn let_run(&self);
    fn ask(&self, method: &str) -> Result<Said, NoAnswer>;
    /// The app that is there now is a build this computer knows (`part`).
    fn knows_app(&self) -> bool;
    /// The app that is there now is from a newer version than this computer's.
    fn has_newer_app(&self) -> bool;
    /// Start the phone's own part. False when the app there is none that this
    /// computer knows: then nothing was started.
    fn start(&self) -> Result<bool, String>;
    /// On adb at this moment.
    fn here(&self) -> bool;
    /// Say so on the card.
    fn doing(&self, what: Doing);
    fn wait(&self, how_long: Duration);
    /// The person changed their mind, or this app is closing.
    fn called_off(&self) -> bool;
}

/// Switch it on. Called again, it goes on where it stopped: each step looks at
/// what is there first.
pub(super) fn turn_on(p: &impl Phone, may: May) -> Result<Said, Trouble> {
    put_app(p, may)?;
    p.doing(Doing::On);
    // A phone that can never have this, or has another Linux, is told nothing
    // and given nothing. Told "on" it would remember it, and begin with a Linux
    // of its own the day the other one goes.
    let said = ask(p, "status", Doing::On)?;
    if not_for_it(&said) {
        return Ok(said);
    }
    // Before "on": Android refuses an app in the background the service that
    // sets Linux up, unless the app may run on.
    p.let_run();
    let said = ask(p, "on", Doing::On)?;
    Ok(start_part(p, said))
}

/// This phone cannot have it, or has another Linux on it, which stays as it is.
pub(super) fn not_for_it(said: &Said) -> bool {
    said.cannot.is_some() || said.problem == Some(Problem::Distro)
}

/// It is on, and the phone's own part does not run.
pub(super) fn part_is_down(said: &Said) -> bool {
    said.on && !said.helper && !not_for_it(said)
}

/// Switch it off. Linux stays.
pub(super) fn turn_off(p: &impl Phone) -> Result<Said, Trouble> {
    p.doing(Doing::Off);
    // What the phone's part changed there (the shell's right to mark a text as read, the
    // phone's own key in its list of computers) only that part can put back, and the
    // phone's answer waits for that. One that does not run is started for it.
    if p.ask("status").is_ok_and(|said| part_is_down(&said)) {
        if let Err(e) = p.start() {
            log::warn!("texts: the phone's part could not be started for the end: {e}");
        }
    }
    ask(p, "off", Doing::Off)
}

fn put_app(p: &impl Phone, mut may: May) -> Result<(), Trouble> {
    let mut last = Trouble::Gone;
    for _ in 0..TRIES {
        if p.called_off() {
            return Err(Trouble::CalledOff);
        }
        p.doing(Doing::App);
        // The one of another computer that was updated first, or put there by hand. The older
        // one does not go over it: it need not know what the newer one has written there.
        if p.has_newer_app() {
            return if p.knows_app() { Ok(()) } else { Err(Trouble::Newer) };
        }
        let failed = match p.put_app(may) {
            Ok(()) => return Ok(()),
            Err(NotPut::NoApk) => return Err(Trouble::NoApk),
            Err(NotPut::Asked) => return Err(Trouble::Asked),
            // The app that is there is another build than ours. One that this computer
            // put there earlier will do if it knows the texts: the update can wait until
            // Linux is closed. Any other gets nothing from here, neither rights nor a start.
            Err(NotPut::LinuxRuns) if !p.knows_app() => return Err(Trouble::LinuxRuns),
            Err(NotPut::LinuxRuns) => {
                return match ask(p, "status", Doing::App) {
                    Ok(_) => Ok(()),
                    Err(Trouble::NoDoor) => Err(Trouble::LinuxRuns),
                    Err(why) => Err(why),
                }
            }
            Err(NotPut::Failed(e)) => e,
        };
        match install_no(&failed) {
            InstallNo::Restricted => return Err(Trouble::Restricted),
            InstallNo::NoRoom => return Err(Trouble::NoRoom),
            InstallNo::Newer => return Err(Trouble::Newer),
            InstallNo::OtherCopy if may.other_copy_goes => return Err(Trouble::CopyStays),
            // Nothing in it that would be missed: off it goes, as it does when a desktop starts.
            InstallNo::OtherCopy if !p.has_linux() => may.other_copy_goes = true,
            InstallNo::OtherCopy => return Err(Trouble::OtherCopy),
            // The phone's own no, which it would say again, or a phone that hangs.
            InstallNo::Else if ["INSTALL_", "Failure [", "stopped responding"].iter().any(|w| failed.contains(w)) => {
                return Err(Trouble::Failed);
            }
            InstallNo::Else if lost(&failed) || !p.here() => {
                last = Trouble::Gone;
                if !back(p, Doing::App) {
                    return Err(gone(p));
                }
            }
            // Most likely the way to it broke in the middle: of that adb says no more
            // than that it failed, and the phone list says so a moment later.
            InstallNo::Else => {
                last = Trouble::Failed;
                p.wait(LOOK_EVERY * 2);
            }
        }
    }
    Err(last)
}

/// Ask at the door, again when the phone was away in between or gave nothing
/// that could be read. `during` is what the card goes back to saying.
fn ask(p: &impl Phone, method: &str, during: Doing) -> Result<Said, Trouble> {
    let mut last = Trouble::Silent;
    for _ in 0..TRIES {
        if p.called_off() && method != "off" {
            return Err(Trouble::CalledOff);
        }
        match p.ask(method) {
            Ok(said) => return Ok(said),
            Err(NoAnswer::NoDoor) => return Err(Trouble::NoDoor),
            Err(NoAnswer::Gone) => {
                if !back(p, during) {
                    return Err(gone(p));
                }
                p.doing(during);
                last = Trouble::Gone;
            }
            Err(NoAnswer::Locked) => {
                if !unlocked(p, during) {
                    return Err(if p.called_off() { Trouble::CalledOff } else { Trouble::Locked });
                }
                p.doing(during);
                last = Trouble::Locked;
            }
            // A phone just out of an install, or with its hands full: a moment, and again.
            Err(NoAnswer::Refused(_) | NoAnswer::Silent(_)) => {
                last = Trouble::Silent;
                p.wait(LOOK_EVERY * 2);
            }
        }
    }
    Err(last)
}

/// Start the phone's own part if the phone says that it does not run, and
/// return what the phone says afterwards. A part that does not come up is no
/// failure of the click: Linux goes on being set up without it, the keeper
/// tries again, and the card says so if it stays away.
///
/// Twice, since a phone that restarts adbd takes with it what adb just started.
pub(super) fn start_part(p: &impl Phone, mut said: Said) -> Said {
    for _ in 0..2 {
        if !part_is_down(&said) {
            return said;
        }
        p.doing(Doing::Start);
        match p.start() {
            Ok(true) => {}
            Ok(false) => return said,
            Err(e) => log::warn!("texts: the phone's part could not be started: {e}"),
        }
        for _ in 0..LOOKS_FOR_THE_PART {
            p.wait(LOOK_EVERY);
            if p.called_off() {
                return said;
            }
            match p.ask("status") {
                Ok(now) => {
                    said = now;
                    if said.helper || !said.on {
                        return said;
                    }
                }
                Err(NoAnswer::Gone) => {
                    if !back(p, Doing::Start) {
                        return said;
                    }
                    // Whatever took the phone away took its part with it.
                    break;
                }
                Err(_) => {}
            }
        }
    }
    said
}

/// Wait for a phone that went away in the middle of `during`: the cable
/// pulled, or adbd starting again on it. False when it did not come back.
fn back(p: &impl Phone, during: Doing) -> bool {
    p.doing(if during == Doing::Off { Doing::OffBack } else { Doing::Back });
    for _ in 0..LOOKS_FOR_IT {
        p.wait(LOOK_EVERY);
        if p.called_off() {
            return false;
        }
        if p.here() {
            return true;
        }
    }
    false
}

/// Wait for somebody to unlock a phone that was restarted. False when nobody did.
fn unlocked(p: &impl Phone, during: Doing) -> bool {
    p.doing(if during == Doing::Off { Doing::OffUnlock } else { Doing::Unlock });
    for _ in 0..LOOKS_FOR_IT / 3 {
        p.wait(LOOK_EVERY * 3);
        if p.called_off() {
            return false;
        }
        if p.ask("status") != Err(NoAnswer::Locked) {
            return true;
        }
    }
    false
}

/// Why a phone was not waited for any longer.
fn gone(p: &impl Phone) -> Trouble {
    if p.called_off() {
        Trouble::CalledOff
    } else {
        Trouble::Gone
    }
}

/// What adb says when the way to the phone broke, rather than the phone
/// refusing something.
pub(super) fn lost(e: &str) -> bool {
    crate::send::vanished(e) || ["error: closed", "failed to read response", "protocol fault", "connection reset", "device still"].iter().any(|w| e.contains(w))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::super::door::{Cannot, Link, Linux};
    use super::*;

    fn said() -> Said {
        Said {
            on: false,
            cannot: None,
            distro: None,
            small: true,
            stays: false,
            linux: Linux::Missing,
            step: None,
            pct: 0,
            problem: None,
            need_mb: 0,
            free_mb: 0,
            link: Link::Pc,
            helper: false,
            alone: false,
            left: false,
            loan: false,
            sims: None,
            load_mb: 0,
            metered: false,
            no_autostart: false,
        }
    }

    /// A phone that does what it is told to, and keeps a list of what was done with it.
    #[derive(Default)]
    struct Played {
        puts: RefCell<VecDeque<Result<(), NotPut>>>,
        answers: RefCell<VecDeque<Result<Said, NoAnswer>>>,
        /// On adb, look by look; there when the list is empty.
        here: RefCell<VecDeque<bool>>,
        linux_inside: bool,
        /// The app on it is none this computer knows.
        strange: bool,
        /// And from a newer version.
        newer: bool,
        /// How many starts it takes until the part answers.
        part_after: u32,
        starts: Cell<u32>,
        off_after: Option<usize>,
        log: RefCell<Vec<String>>,
        waited: Cell<u64>,
    }

    impl Played {
        fn did(&self) -> String {
            self.log.borrow().join(" ")
        }
    }

    impl Phone for Played {
        fn put_app(&self, may: May) -> Result<(), NotPut> {
            self.log.borrow_mut().push(format!("put{}{}", if may.linux_may_end { "+end" } else { "" }, if may.other_copy_goes { "+replace" } else { "" }));
            self.puts.borrow_mut().pop_front().unwrap_or(Ok(()))
        }
        fn has_linux(&self) -> bool {
            self.linux_inside
        }
        fn let_run(&self) {
            self.log.borrow_mut().push("grants".into());
        }
        fn ask(&self, method: &str) -> Result<Said, NoAnswer> {
            self.log.borrow_mut().push(method.into());
            if let Some(a) = self.answers.borrow_mut().pop_front() {
                return a;
            }
            Ok(Said { on: method != "off", helper: self.starts.get() >= self.part_after, ..said() })
        }
        fn knows_app(&self) -> bool {
            !self.strange
        }
        fn has_newer_app(&self) -> bool {
            self.newer
        }
        fn start(&self) -> Result<bool, String> {
            if self.strange {
                return Ok(false);
            }
            self.starts.set(self.starts.get() + 1);
            self.log.borrow_mut().push("start".into());
            Ok(true)
        }
        fn here(&self) -> bool {
            self.here.borrow_mut().pop_front().unwrap_or(true)
        }
        fn doing(&self, what: Doing) {
            self.log.borrow_mut().push(format!("[{what:?}]"));
        }
        fn wait(&self, how_long: Duration) {
            self.waited.set(self.waited.get() + how_long.as_secs());
        }
        fn called_off(&self) -> bool {
            self.off_after.is_some_and(|n| self.log.borrow().len() >= n)
        }
    }

    fn gone_away() -> Result<Said, NoAnswer> {
        Err(NoAnswer::Gone)
    }

    #[test]
    fn one_click_does_it_all_in_order() {
        let p = Played { part_after: 1, ..Default::default() };
        let s = turn_on(&p, May::default()).unwrap();
        assert!(s.on && s.helper);
        // The grants before "on": without them Android refuses the setup its service.
        assert_eq!(p.did(), "[App] put [On] status grants on [Start] start status");
    }

    #[test]
    fn a_part_that_runs_already_is_left_alone() {
        let p = Played::default();
        assert!(turn_on(&p, May::default()).unwrap().helper);
        assert_eq!(p.did(), "[App] put [On] status grants on");
    }

    #[test]
    fn a_phone_that_cannot_have_it_is_told_nothing() {
        for no in [Said { problem: Some(Problem::Distro), ..said() }, Said { cannot: Some(Cannot::Processor), ..said() }] {
            let p = Played { answers: RefCell::new([Ok(no.clone())].into()), ..Default::default() };
            assert_eq!(turn_on(&p, May::default()), Ok(no));
            assert_eq!(p.did(), "[App] put [On] status");
        }
    }

    #[test]
    fn the_part_is_started_twice_and_no_more() {
        let p = Played { part_after: 2, ..Default::default() };
        assert!(turn_on(&p, May::default()).unwrap().helper);
        assert_eq!(p.starts.get(), 2);
        // It never comes: the click has still done its work, and the phone goes on with Linux.
        let p = Played { part_after: 99, ..Default::default() };
        let s = turn_on(&p, May::default()).unwrap();
        assert!(s.on && !s.helper);
        assert_eq!(p.starts.get(), 2);
        assert!(p.waited.get() <= 40, "{} s", p.waited.get());
    }

    #[test]
    fn an_app_this_computer_does_not_know_is_not_started() {
        // Its part is down, and it stays so: no start, and no wait for one.
        let p = Played { part_after: 1, strange: true, ..Default::default() };
        let s = start_part(&p, Said { on: true, ..said() });
        assert!(!s.helper);
        assert_eq!((p.did().as_str(), p.waited.get()), ("[Start]", 0));
        // With Linux open it cannot be replaced unasked, and is given nothing meanwhile, whatever it answers.
        let p = Played { puts: RefCell::new([Err(NotPut::LinuxRuns)].into()), strange: true, ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::LinuxRuns));
        assert_eq!(p.did(), "[App] put");
    }

    #[test]
    fn a_newer_app_is_never_replaced_by_the_older_one() {
        // Not on a yes to anything either: nothing is put there, given or told.
        let yes = May { linux_may_end: true, other_copy_goes: true, mobile: true };
        for may in [May::default(), yes] {
            let p = Played { newer: true, strange: true, ..Default::default() };
            assert_eq!(turn_on(&p, may), Err(Trouble::Newer));
            assert_eq!(p.did(), "[App]");
        }
        // This computer put it there itself, before it went back to an older version: it will do.
        let p = Played { newer: true, ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] [On] status grants on");
        // Android had not said which version it is, and says it now.
        let p = Played { puts: RefCell::new([Err(NotPut::Failed("Failure [INSTALL_FAILED_VERSION_DOWNGRADE]".into()))].into()), ..Default::default() };
        assert_eq!(turn_on(&p, yes), Err(Trouble::Newer));
        // Switching off needs no app of this computer's.
        assert!(!turn_off(&Played { newer: true, strange: true, ..Default::default() }).unwrap().on);
    }

    #[test]
    fn a_part_is_down_where_it_is_wanted_and_missing() {
        let on = Said { on: true, ..said() };
        assert!(part_is_down(&on));
        assert!(!part_is_down(&Said { helper: true, ..on.clone() }));
        assert!(!part_is_down(&said()));
        assert!(!part_is_down(&Said { problem: Some(Problem::Distro), ..on.clone() }));
        assert!(!part_is_down(&Said { cannot: Some(Cannot::Android), ..on }));
    }

    #[test]
    fn the_ways_the_app_does_not_go_on() {
        let put = |r: NotPut| turn_on(&Played { puts: RefCell::new([Err(r)].into()), linux_inside: true, ..Default::default() }, May::default());
        let failed = |e: &str| put(NotPut::Failed(e.into()));
        assert_eq!(put(NotPut::NoApk), Err(Trouble::NoApk));
        assert_eq!(put(NotPut::Asked), Err(Trouble::Asked));
        assert_eq!(failed("Failure [INSTALL_FAILED_USER_RESTRICTED: x]"), Err(Trouble::Restricted));
        assert_eq!(failed("Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]"), Err(Trouble::NoRoom));
        assert_eq!(failed("INSTALL_FAILED_UPDATE_INCOMPATIBLE"), Err(Trouble::OtherCopy));
        assert_eq!(failed("Failure [INSTALL_PARSE_FAILED_NOT_APK]"), Err(Trouble::Failed));
    }

    #[test]
    fn a_copy_with_nothing_in_it_is_replaced_without_a_question() {
        let other = || RefCell::new([Err(NotPut::Failed("INSTALL_FAILED_UPDATE_INCOMPATIBLE".into()))].into());
        let p = Played { puts: other(), ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] put [App] put+replace [On] status grants on");
        // One with a Linux in it only after a yes; and if it would not go even then, that is said.
        let yes = May { other_copy_goes: true, ..Default::default() };
        let p = Played { puts: other(), linux_inside: true, ..Default::default() };
        assert_eq!(turn_on(&p, yes), Err(Trouble::CopyStays));
    }

    #[test]
    fn a_running_linux_is_not_closed_unasked() {
        let runs = || RefCell::new([Err(NotPut::LinuxRuns)].into());
        // The app there is from this computer and knows the texts: on with it, and the update can wait.
        let p = Played { puts: runs(), ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] put status [On] status grants on");
        // It does not: the person decides.
        let p = Played { puts: runs(), answers: RefCell::new([Err(NoAnswer::NoDoor)].into()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::LinuxRuns));
        let p = Played::default();
        assert!(turn_on(&p, May { linux_may_end: true, ..Default::default() }).is_ok());
        assert!(p.did().starts_with("[App] put+end"));
    }

    #[test]
    fn a_phone_that_goes_away_is_waited_for() {
        // In the middle of the install, and again at the door.
        let p = Played {
            puts: RefCell::new([Err(NotPut::Failed("adb: device 'X' not found".into()))].into()),
            answers: RefCell::new([Ok(said()), gone_away()].into()),
            here: RefCell::new([false, false, true, false, true].into()),
            ..Default::default()
        };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] put [Back] [App] put [On] status grants on [Back] [On] on");
        assert_eq!(p.waited.get(), 5);
        // One that stays away is not waited for for ever.
        let p = Played { answers: RefCell::new([gone_away()].into()), here: RefCell::new(vec![false; 500].into()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::Gone));
        assert_eq!(p.waited.get(), 180);
        // Nor one that comes and goes.
        let p = Played { answers: RefCell::new((0..50).map(|_| gone_away()).collect()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::Gone));
    }

    #[test]
    fn an_install_that_broke_off_is_begun_again() {
        // All that adb says when the cable goes out while the phone installs.
        let broke = || Err(NotPut::Failed("adb.exe: failed to install C:\\x\\openandroiddex-launcher.apk:".into()));
        let p = Played { puts: RefCell::new([broke()].into()), ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] put [App] put [On] status grants on");
        let p = Played { puts: RefCell::new((0..50).map(|_| broke()).collect()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::Failed));
        assert_eq!(p.waited.get(), 10);
        // One that hung is not waited for again and again: it took minutes already.
        let p = Played { puts: RefCell::new([Err(NotPut::Failed("adb stopped responding after 300s: adb install".into()))].into()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::Failed));
    }

    #[test]
    fn a_phone_that_restarts_adbd_loses_the_part_and_gets_it_again() {
        let on = Said { on: true, ..said() };
        let p = Played { part_after: 2, answers: RefCell::new([Ok(said()), Ok(on), gone_away()].into()), ..Default::default() };
        assert!(turn_on(&p, May::default()).unwrap().helper);
        assert_eq!(p.did(), "[App] put [On] status grants on [Start] start status [Back] [Start] start status");
    }

    #[test]
    fn no_answer_is_not_waited_for_for_ever() {
        let silent = || Err(NoAnswer::Silent("Result: null".into()));
        let p = Played { answers: RefCell::new((0..50).map(|_| silent()).collect()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::Silent));
        let p = Played { answers: RefCell::new([silent()].into()), ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok(), "once is no trouble");
        let p = Played { answers: RefCell::new([Err(NoAnswer::NoDoor)].into()), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::NoDoor));
    }

    #[test]
    fn a_phone_nobody_unlocked_yet_is_waited_for() {
        let locked = |n: usize| RefCell::new((0..n).map(|_| Err(NoAnswer::Locked)).collect());
        let p = Played { answers: locked(3), ..Default::default() };
        assert!(turn_on(&p, May::default()).is_ok());
        assert_eq!(p.did(), "[App] put [On] status [Unlock] status status status [On] status grants on");
        assert_eq!(turn_on(&Played { answers: locked(500), ..Default::default() }, May::default()), Err(Trouble::Locked));
    }

    #[test]
    fn called_off_it_stops_where_it_is() {
        // Before it began, while the app went on, and while the phone was waited for.
        assert_eq!(turn_on(&Played { off_after: Some(0), ..Default::default() }, May::default()), Err(Trouble::CalledOff));
        let p = Played { off_after: Some(2), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::CalledOff));
        assert!(!p.did().contains(" on"), "{}", p.did());
        let p = Played { answers: RefCell::new([gone_away()].into()), here: RefCell::new(vec![false; 500].into()), off_after: Some(5), ..Default::default() };
        assert_eq!(turn_on(&p, May::default()), Err(Trouble::CalledOff));
        assert!(p.waited.get() < 5);
        // Switching off is what calls the rest off: it goes through.
        assert!(!turn_off(&Played { off_after: Some(0), ..Default::default() }).unwrap().on);
    }

    #[test]
    fn a_part_that_is_down_is_started_for_the_end() {
        // It alone can put back what it had changed on the phone.
        let p = Played { part_after: 1, answers: RefCell::new([Ok(Said { on: true, ..said() })].into()), ..Default::default() };
        assert!(!turn_off(&p).unwrap().on);
        assert_eq!(p.did(), "[Off] status start off");
        let p = Played::default();
        assert!(turn_off(&p).is_ok());
        assert_eq!(p.did(), "[Off] status off", "it runs");
        // The phone goes away in between: the card goes on about switching off, not about the setup.
        let p = Played { answers: RefCell::new([gone_away(), gone_away()].into()), here: RefCell::new([false, true].into()), ..Default::default() };
        assert!(turn_off(&p).is_ok());
        assert_eq!(p.did(), "[Off] status off [OffBack] [Off] off");
    }
}
