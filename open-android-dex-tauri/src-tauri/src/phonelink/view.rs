//! What the card shows for a phone, worked out from what this computer is
//! doing for it, what stopped it, and what the phone last said. The words are
//! the page's (src/features/phonelink); here is only which of its states it is.

use serde::Serialize;

use super::door::{Cannot, Link, Linux, Problem, Said};
use super::work::{Doing, Trouble};

/// The card's states.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// The phone has not been asked yet.
    Looking,
    /// Not switched on: the offer.
    Off,
    /// This phone can never have it (`why`).
    Cannot,
    /// Another Linux is on the phone. Nothing is offered, and nothing is touched.
    OtherLinux,
    /// On its way: which part it is at (`at`), how far, and what it waits for (`why`).
    Working,
    /// It did not get on (`why`), at that part (`at`).
    Stuck,
    /// The phone was asked where it is, and gave no answer. Nothing was begun.
    Silent,
    /// On. `why` says what the texts wait for, when they do.
    On,
    /// Being switched off, and what that waits for (`why`).
    Leaving,
    /// The phone is not here, and has this on, or goes on with it by itself (`at`).
    Away,
}

/// The three parts of the way there, as the card lists them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    App,
    Linux,
    Texts,
}

/// Everything the card needs, in the page's own names.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// The phone by its own id, and what it is called.
    pub phone: String,
    pub name: String,
    /// On adb now.
    pub here: bool,
    pub stage: Stage,
    pub at: Option<Part>,
    pub why: Option<&'static str>,
    /// The setup of Linux: what it is at, and how far the whole of it is.
    pub step: Option<&'static str>,
    pub pct: u8,
    pub need_mb: u64,
    pub free_mb: u64,
    /// What is still to be downloaded for it, 0 when the phone does not say; and
    /// whether the phone has only mobile data for that.
    pub load_mb: u64,
    pub metered: bool,
    /// The Linux on the phone, by the phone's name for it.
    pub distro: Option<String>,
    /// It has no desktop: it is there for Messages alone, and goes with a "Turn off".
    /// Before there is one: "Turn on" would make such a one.
    pub small: bool,
    /// "Turn off" takes it off the phone with everything in it.
    pub goes: bool,
    /// Linux is on the phone, whether or not it is up.
    pub has_linux: bool,
    pub linux_up: bool,
    /// SIM cards; none while the phone has not said.
    pub sims: Option<u32>,
    /// This app brings a newer phone app than the one on the phone.
    pub update: bool,
    /// This computer is at it, and the phone does not go on by itself yet.
    pub busy: bool,
    /// The phone needs no computer for its texts, not even after a restart.
    pub alone: bool,
    /// But for a switch of its maker that keeps our app from starting then.
    pub no_autostart: bool,
    /// It would not need one, had the phone not refused our app the right for it.
    pub refused: bool,
    /// Our app there is too old to be asked whether it has a Linux, and which.
    pub linux_unknown: bool,
}

/// What the view is made of.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts<'a> {
    pub here: bool,
    pub doing: Option<Doing>,
    pub trouble: Option<&'a Trouble>,
    pub said: Option<&'a Said>,
    /// The phone has no such door: our app is not on it, or is an older one.
    pub no_door: bool,
    /// It was asked and gave no answer, ever.
    pub silent: bool,
    /// It was restarted and not unlocked since: nothing in it answers until then.
    pub locked: bool,
    /// Known here to have this on.
    pub on: bool,
    /// Texts have been in its Linux once: from then on a break is a break, and not the setup.
    pub finished: bool,
    /// This computer starts the phone's part again by itself, now or in a moment.
    pub starting: bool,
    /// It never does: the app there is from a newer version than this computer's.
    pub newer: bool,
    /// Linux is there and has not been up for a while: whoever closed it gets no new texts.
    pub closed: bool,
    pub update: bool,
    /// What was going on when the person said stop, while that still has to end.
    pub ends_first: Option<Doing>,
    /// The Linux in an app without the door, by its own name.
    pub linux: Option<&'a str>,
    /// There is such an app on it.
    pub old_app: bool,
    /// Our app there has not got the right to start its part by itself.
    pub refused: bool,
    /// Remembered of a phone that is away: it needs no computer.
    pub alone: bool,
}

/// The one Linux that Messages goes into.
const OURS: &str = "void";

/// The view for `phone`, called `name`.
pub(super) fn view(phone: &str, name: &str, f: &Facts) -> View {
    let (stage, at, why) = stage(f);
    let said = f.said;
    View {
        phone: phone.to_string(),
        name: name.to_string(),
        here: f.here,
        stage,
        at,
        why,
        step: said.and_then(|s| s.step),
        // Where Linux is there, the phone says 100. That is an old answer once Linux was deleted
        // on the phone: the next setup would begin with "100%", until the phone is heard again.
        pct: said.filter(|s| !linux_there(s)).map_or(0, |s| s.pct),
        need_mb: said.map_or(0, |s| s.need_mb),
        free_mb: said.map_or(0, |s| s.free_mb),
        load_mb: said.map_or(0, |s| s.load_mb),
        metered: said.is_some_and(|s| s.metered),
        distro: said.and_then(|s| s.distro.clone()).or(f.linux.map(String::from)),
        // A phone without our app has no Linux of ours yet, and will get one without a desktop.
        small: said.map_or(f.no_door && !f.old_app, |s| s.small),
        goes: said.is_some_and(|s| s.small && !s.stays),
        has_linux: said.is_some_and(linux_there),
        linux_up: said.is_some_and(|s| s.linux == Linux::Running),
        sims: said.and_then(|s| s.sims),
        update: f.update,
        busy: f.doing.is_some(),
        alone: said.map_or(f.alone, |s| s.alone),
        no_autostart: said.is_some_and(|s| s.no_autostart),
        refused: f.refused && said.is_some_and(|s| s.on && !s.alone),
        linux_unknown: f.old_app && f.linux.is_none(),
    }
}

fn linux_there(s: &Said) -> bool {
    matches!(s.linux, Linux::Installed | Linux::Running)
}

type Told = (Stage, Option<Part>, Option<&'static str>);

fn stage(f: &Facts) -> Told {
    // What this computer is doing goes before what the phone said earlier.
    if let Some(doing) = f.doing {
        let beyond = if f.said.is_some_and(|s| s.on && linux_there(s)) { Part::Texts } else { Part::Linux };
        return match doing {
            Doing::Off => (Stage::Leaving, None, match f.ends_first {
                Some(Doing::Asks) => Some("asks"),
                Some(Doing::App) => Some("app"),
                _ => None,
            }),
            Doing::OffBack => (Stage::Leaving, None, Some("gone")),
            Doing::OffUnlock => (Stage::Leaving, None, Some("locked")),
            Doing::App => (Stage::Working, Some(Part::App), None),
            Doing::Asks => (Stage::Working, Some(Part::App), Some("asks")),
            Doing::Back => (Stage::Working, Some(if f.said.is_some_and(|s| s.on) { beyond } else { Part::App }), Some("gone")),
            Doing::Unlock => (Stage::Working, Some(Part::App), Some("locked")),
            Doing::On | Doing::Start => (Stage::Working, Some(beyond), None),
        };
    }
    if let Some(t) = f.trouble {
        return stuck(t);
    }
    if !f.here {
        // What had stopped when it was last here does not go on by itself.
        let stopped = f.said.filter(|_| !f.finished).and_then(|s| match said(s, f) {
            (Stage::Stuck, _, why) => why,
            _ => None,
        });
        return (Stage::Away, Some(if f.finished { Part::Texts } else { Part::Linux }), stopped);
    }
    if f.locked && f.on {
        return (Stage::On, None, Some("locked"));
    }
    let Some(s) = f.said else {
        return if f.linux.is_some_and(|l| l != OURS) {
            (Stage::OtherLinux, None, None)
        } else if f.no_door || f.locked {
            (Stage::Off, None, None)
        } else if f.silent {
            (Stage::Silent, None, None)
        } else {
            (Stage::Looking, None, None)
        };
    };
    said(s, f)
}

/// What the phone's own words come to.
fn said(s: &Said, f: &Facts) -> Told {
    if let Some(cannot) = s.cannot {
        let why = match cannot {
            Cannot::Android => "android",
            Cannot::Processor => "processor",
            Cannot::NoTexts => "notexts",
        };
        return (Stage::Cannot, None, Some(why));
    }
    if s.problem == Some(Problem::Distro) {
        return (Stage::OtherLinux, None, None);
    }
    if !s.on {
        return (Stage::Off, None, None);
    }
    if !linux_there(s) {
        let at = Some(Part::Linux);
        return match s.problem {
            // The phone goes on by itself once it is online again.
            Some(Problem::Network) => (Stage::Working, at, Some("network")),
            // Or on Wi-Fi, or once its owner lets it use mobile data.
            Some(Problem::Mobile) => (Stage::Working, at, Some("mobile")),
            // And after a while with a run that failed or that Android ended, or that had no room and
            // has it now, as long as it calls it "installing".
            Some(Problem::Space | Problem::Stopped | Problem::Unknown) if s.linux == Linux::Installing => (Stage::Working, at, Some("again")),
            Some(Problem::Space) => (Stage::Stuck, at, Some("space")),
            Some(Problem::Stopped) => (Stage::Stuck, at, Some("stopped")),
            Some(Problem::Unknown) => (Stage::Stuck, at, Some("linux")),
            _ if s.linux == Linux::Failed => (Stage::Stuck, at, Some("linux")),
            _ => (Stage::Working, at, None),
        };
    }
    let why = match (s.problem, s.link) {
        // Linux is there, and Messages would not go into it.
        (Some(Problem::Space), _) => "full",
        (Some(Problem::Network | Problem::Mobile), _) => "network",
        (Some(_), _) => "program",
        (None, Link::Ready) => return (Stage::On, None, f.closed.then_some("closed")),
        (None, Link::Ask) => "ask",
        (None, Link::Starting) => "starting",
        // The way out of all of these is a start from here, which is on its way.
        _ if f.starting => "starting",
        (None, Link::Wifi) => "wifi",
        (None, Link::DevOff) => "devoff",
        (None, Link::Pc | Link::Off | Link::Failed) if f.newer => "newer",
        (None, Link::Pc | Link::Off | Link::Failed) => "part",
    };
    if f.finished {
        return (Stage::On, None, Some(why));
    }
    let at = Some(Part::Texts);
    match why {
        "starting" => (Stage::Working, at, None),
        "ask" | "wifi" | "network" => (Stage::Working, at, Some(why)),
        _ => (Stage::Stuck, at, Some(why)),
    }
}

/// Where a trouble of this computer's own work belongs, and its word.
fn stuck(t: &Trouble) -> Told {
    let app = |why| (Stage::Stuck, Some(Part::App), Some(why));
    match t {
        Trouble::NoApk => app("noapk"),
        Trouble::Asked => app("asked"),
        Trouble::Restricted => app("restricted"),
        Trouble::NoRoom => app("noroom"),
        Trouble::OtherCopy => app("othercopy"),
        Trouble::CopyStays => app("copystays"),
        Trouble::LinuxRuns => app("linuxruns"),
        Trouble::Newer => app("newer"),
        Trouble::Gone => app("gone"),
        Trouble::Locked => app("locked"),
        Trouble::Silent => app("silent"),
        Trouble::NoDoor => app("nodoor"),
        Trouble::Failed => app("failed"),
        Trouble::StillOn => (Stage::On, None, Some("stillon")),
        // Never shown: what was called off is over.
        Trouble::CalledOff => (Stage::Off, None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone_says() -> Said {
        Said {
            on: true,
            cannot: None,
            distro: Some("void".into()),
            small: true,
            stays: false,
            linux: Linux::Running,
            step: None,
            pct: 100,
            problem: None,
            need_mb: 0,
            free_mb: 0,
            link: Link::Ready,
            helper: true,
            alone: false,
            left: false,
            loan: false,
            sims: Some(1),
            load_mb: 0,
            metered: false,
            no_autostart: false,
        }
    }

    fn told(said: &Said) -> Told {
        stage(&Facts { here: true, said: Some(said), ..Default::default() })
    }

    #[test]
    fn a_phone_not_asked_yet_is_looked_at() {
        assert_eq!(stage(&Facts { here: true, ..Default::default() }).0, Stage::Looking);
        // Our app is not there, or too old: the offer, which brings it.
        assert_eq!(stage(&Facts { here: true, no_door: true, ..Default::default() }).0, Stage::Off);
        // Asked in vain is not the setup having stopped: nobody has begun one.
        assert_eq!(stage(&Facts { here: true, silent: true, ..Default::default() }), (Stage::Silent, None, None));
        // Another Linux in an app that knows nothing of texts: said before anybody closes it for an update.
        let ubuntu = Facts { here: true, no_door: true, linux: Some("ubuntu"), ..Default::default() };
        assert_eq!(stage(&ubuntu).0, Stage::OtherLinux);
        assert_eq!(view("R5", "Galaxy S24", &ubuntu).distro.as_deref(), Some("ubuntu"));
        assert_eq!(stage(&Facts { linux: Some("void"), ..ubuntu }).0, Stage::Off);
        // Where that can't be seen, the offer says which Linux it takes; with no app there, there is none.
        let unknown = |old_app, linux| view("R5", "Galaxy S24", &Facts { here: true, no_door: true, old_app, linux, ..Default::default() }).linux_unknown;
        assert_eq!((unknown(true, None), unknown(true, Some("void")), unknown(false, None)), (true, false, false));
        // The Linux that comes with the click has no desktop. An older app may have one with a desktop.
        let small = |old_app| view("R5", "Galaxy S24", &Facts { here: true, no_door: true, old_app, ..Default::default() }).small;
        assert_eq!((small(false), small(true)), (true, false));
        // Restarted and not unlocked: one that has this on says so, any other gets the offer.
        let locked = Facts { here: true, locked: true, ..Default::default() };
        assert_eq!(stage(&locked).0, Stage::Off);
        assert_eq!(stage(&Facts { on: true, ..locked }), (Stage::On, None, Some("locked")));
    }

    #[test]
    fn what_the_phone_says_is_one_state_each() {
        let ready = phone_says();
        assert_eq!(told(&ready), (Stage::On, None, None));
        assert_eq!(told(&Said { on: false, ..ready.clone() }), (Stage::Off, None, None));
        // Before the click or after it: another Linux is another Linux.
        for on in [false, true] {
            let other = Said { on, problem: Some(Problem::Distro), distro: Some("ubuntu".into()), ..ready.clone() };
            assert_eq!(told(&other), (Stage::OtherLinux, None, None));
        }
        assert_eq!(told(&Said { cannot: Some(Cannot::Processor), ..ready.clone() }), (Stage::Cannot, None, Some("processor")));
        let setup = Said { linux: Linux::Installing, step: Some("unpack"), pct: 30, link: Link::Pc, helper: false, ..ready.clone() };
        assert_eq!(told(&setup), (Stage::Working, Some(Part::Linux), None));
        let problem = |p| told(&Said { problem: Some(p), ..setup.clone() });
        assert_eq!(problem(Problem::Network), (Stage::Working, Some(Part::Linux), Some("network")));
        // The phone tries again by itself, until it gives up: then somebody has to press.
        assert_eq!(problem(Problem::Stopped), (Stage::Working, Some(Part::Linux), Some("again")));
        assert_eq!(problem(Problem::Unknown), (Stage::Working, Some(Part::Linux), Some("again")));
        // There was no room, and now there is.
        assert_eq!(problem(Problem::Space), (Stage::Working, Some(Part::Linux), Some("again")));
        let failed = |p| told(&Said { linux: Linux::Failed, problem: p, ..setup.clone() });
        assert_eq!(failed(Some(Problem::Space)), (Stage::Stuck, Some(Part::Linux), Some("space")));
        assert_eq!(failed(Some(Problem::Stopped)), (Stage::Stuck, Some(Part::Linux), Some("stopped")));
        assert_eq!(failed(Some(Problem::Unknown)), (Stage::Stuck, Some(Part::Linux), Some("linux")));
        assert_eq!(failed(None), (Stage::Stuck, Some(Part::Linux), Some("linux")));
        // Linux is there, and Messages would not go into it.
        let program = |p| told(&Said { problem: Some(p), ..ready.clone() });
        assert_eq!(program(Problem::Network), (Stage::Working, Some(Part::Texts), Some("network")));
        assert_eq!(program(Problem::Space), (Stage::Stuck, Some(Part::Texts), Some("full")));
        assert_eq!(program(Problem::Unknown), (Stage::Stuck, Some(Part::Texts), Some("program")));
    }

    /// The click comes, and the phone's last word is from before its Linux was deleted.
    #[test]
    fn a_setup_does_not_begin_with_the_end_of_the_last_one() {
        let shown = |said: &Said, doing| {
            let v = view("R5", "Galaxy S24", &Facts { here: true, doing, said: Some(said), ..Default::default() });
            (v.stage, v.at, v.pct)
        };
        let before = Said { on: false, linux: Linux::Installed, link: Link::Starting, helper: false, ..phone_says() };
        let linux = Some(Part::Linux);
        for doing in [Doing::On, Doing::Start] {
            assert_eq!(shown(&before, Some(doing)), (Stage::Working, linux, 0), "{doing:?}");
        }
        let setup = Said { on: true, linux: Linux::Installing, step: Some("unpack"), pct: 30, ..before };
        assert_eq!(shown(&setup, None), (Stage::Working, linux, 30));
        // Where it has stopped, the bar stays where it was.
        assert_eq!(shown(&Said { linux: Linux::Failed, problem: Some(Problem::Space), ..setup }, None), (Stage::Stuck, linux, 30));
    }

    /// The door's own words from the first look to the last, as the phone's code gives
    /// them when its tests bring all of it about (LinkSetupTest), and the card's.
    #[test]
    fn the_doors_own_words() {
        use super::super::door;
        use serde_json::{json, Value};
        let card = |on: bool, distro: &str, at: &str, problem: &str, need: u32, free: u32, link: &str| {
            let or_null = |w: &str| if matches!(w, "" | "-") { Value::Null } else { w.into() };
            let at: Vec<&str> = at.split('/').collect();
            let answer = json!({
                "ok": true, "v": 1, "on": on, "supported": true, "why": null, "distro": or_null(distro),
                "linux": at[0], "step": or_null(at[1]), "pct": at[2].parse::<u8>().unwrap(), "problem": or_null(problem),
                "needMb": need, "freeMb": free, "link": link, "helper": false, "paired": false, "sims": 1, "app": "1.0",
            });
            told(&door::read(&door::printed(&answer.to_string())).unwrap())
        };
        let (off, linux) = ((Stage::Off, None, None), Some(Part::Linux));
        assert_eq!(card(false, "", "missing/-/0", "", 1450, 10000, "off"), off, "as it comes");
        assert_eq!(card(false, "void", "installed/-/100", "", 200, 10000, "off"), off, "its Linux is there");
        assert_eq!(card(false, "ubuntu", "installed/-/100", "distro", 200, 10000, "off"), (Stage::OtherLinux, None, None));
        for at in ["download/0", "download/25", "unpack/25", "update/32", "desktop/60", "finish/93"] {
            assert_eq!(card(true, "void", &format!("installing/{at}"), "", 1450, 10000, "pc"), (Stage::Working, linux, None), "{at}");
        }
        assert_eq!(card(true, "", "missing/download/0", "space", 1450, 900, "pc"), (Stage::Stuck, linux, Some("space")), "no room");
        assert_eq!(card(true, "", "installing/download/0", "space", 1450, 5000, "pc"), (Stage::Working, linux, Some("again")), "room again");
        assert_eq!(card(true, "void", "failed/desktop/80", "space", 450, 300, "pc"), (Stage::Stuck, linux, Some("space")), "full on the way");
        assert_eq!(card(true, "void", "installing/download/12", "network", 1450, 10000, "pc"), (Stage::Working, linux, Some("network")));
        assert_eq!(card(true, "void", "installing/download/0", "unknown", 1450, 10000, "pc"), (Stage::Working, linux, Some("again")), "failed once");
        assert_eq!(card(true, "void", "failed/download/0", "unknown", 1450, 10000, "pc"), (Stage::Stuck, linux, Some("linux")), "for good");
        assert_eq!(card(true, "void", "installing/update/34", "", 200, 10000, "pc"), (Stage::Working, linux, None), "after an update");
        assert_eq!(card(true, "void", "installed/-/100", "space", 200, 90, "pc"), (Stage::Stuck, Some(Part::Texts), Some("full")));
        assert_eq!(card(true, "void", "installed/-/100", "unknown", 200, 10000, "pc"), (Stage::Stuck, Some(Part::Texts), Some("program")));
        assert_eq!(card(true, "void", "installed/-/100", "", 200, 10000, "ready"), (Stage::On, None, None), "there");
        assert_eq!(card(true, "void", "running/-/100", "", 200, 10000, "ready"), (Stage::On, None, None), "and its desktop is up");
        assert_eq!(card(false, "", "missing/-/0", "", 1450, 10000, "off"), off, "switched off on the way: its Linux goes again");
    }

    #[test]
    fn a_break_after_the_first_time_is_not_the_setup_again() {
        let broken = |link, starting, finished| {
            let s = Said { link, helper: false, ..phone_says() };
            stage(&Facts { here: true, said: Some(&s), starting, finished, ..Default::default() })
        };
        // The first time: the last of the three steps.
        assert_eq!(broken(Link::Starting, false, false), (Stage::Working, Some(Part::Texts), None));
        assert_eq!(broken(Link::Pc, true, false), (Stage::Working, Some(Part::Texts), None));
        assert_eq!(broken(Link::Ask, false, false), (Stage::Working, Some(Part::Texts), Some("ask")));
        assert_eq!(broken(Link::Pc, false, false), (Stage::Stuck, Some(Part::Texts), Some("part")));
        // Later: it is on, and says what it waits for.
        assert_eq!(broken(Link::Starting, false, true), (Stage::On, None, Some("starting")));
        assert_eq!(broken(Link::Failed, true, true), (Stage::On, None, Some("starting")));
        assert_eq!(broken(Link::Wifi, false, true), (Stage::On, None, Some("wifi")));
        assert_eq!(broken(Link::DevOff, false, true), (Stage::On, None, Some("devoff")));
        assert_eq!(broken(Link::Pc, false, true), (Stage::On, None, Some("part")));
        // Everything is there but for Linux, which somebody has closed.
        let shut = Said { linux: Linux::Installed, ..phone_says() };
        for finished in [false, true] {
            assert_eq!(stage(&Facts { here: true, said: Some(&shut), closed: true, finished, ..Default::default() }), (Stage::On, None, Some("closed")));
        }
        // Under an app from a newer version it is no start from here that helps.
        let newer = |link, finished| stage(&Facts { here: true, said: Some(&Said { link, helper: false, ..phone_says() }), newer: true, finished, ..Default::default() });
        assert_eq!(newer(Link::Pc, false), (Stage::Stuck, Some(Part::Texts), Some("newer")));
        assert_eq!(newer(Link::Off, true), (Stage::On, None, Some("newer")));
        assert_eq!(newer(Link::Wifi, true), (Stage::On, None, Some("wifi")), "the phone does it by itself there");
        assert_eq!(newer(Link::Ready, true), (Stage::On, None, None));
    }

    #[test]
    fn what_this_computer_does_goes_first() {
        let s = Said { linux: Linux::Missing, on: false, ..phone_says() };
        let doing = |d, said: Option<&Said>| stage(&Facts { here: true, doing: Some(d), said, ..Default::default() });
        assert_eq!(doing(Doing::App, Some(&s)), (Stage::Working, Some(Part::App), None));
        assert_eq!(doing(Doing::Asks, None), (Stage::Working, Some(Part::App), Some("asks")));
        assert_eq!(doing(Doing::On, Some(&s)), (Stage::Working, Some(Part::Linux), None));
        // With Linux there already, only the texts are left to do.
        assert_eq!(doing(Doing::Start, Some(&phone_says())), (Stage::Working, Some(Part::Texts), None));
        assert_eq!(doing(Doing::Back, None), (Stage::Working, Some(Part::App), Some("gone")));
        assert_eq!(doing(Doing::Off, Some(&phone_says())), (Stage::Leaving, None, None));
        assert_eq!(doing(Doing::OffBack, Some(&phone_says())), (Stage::Leaving, None, Some("gone")));
        assert_eq!(doing(Doing::OffUnlock, Some(&phone_says())), (Stage::Leaving, None, Some("locked")));
        // Stopped in the middle of the install: that has to end first, and may hang on a question.
        for (was, why) in [(Doing::Asks, Some("asks")), (Doing::App, Some("app")), (Doing::Start, None)] {
            let f = Facts { here: true, doing: Some(Doing::Off), ends_first: Some(was), ..Default::default() };
            assert_eq!(stage(&f), (Stage::Leaving, None, why));
        }
        let f = Facts { here: true, trouble: Some(&Trouble::Restricted), said: Some(&s), ..Default::default() };
        assert_eq!(stage(&f), (Stage::Stuck, Some(Part::App), Some("restricted")));
    }

    #[test]
    fn a_phone_that_is_not_here_goes_on_by_itself() {
        let f = Facts { on: true, ..Default::default() };
        assert_eq!(stage(&f), (Stage::Away, Some(Part::Linux), None));
        assert_eq!(stage(&Facts { finished: true, ..f.clone() }), (Stage::Away, Some(Part::Texts), None));
        // Unless it had stopped when it was last here.
        let full = Said { linux: Linux::Missing, problem: Some(Problem::Space), ..phone_says() };
        assert_eq!(stage(&Facts { said: Some(&full), ..f }), (Stage::Away, Some(Part::Linux), Some("space")));
        // Waited for in the middle of the work: that is what the card says.
        let f = Facts { doing: Some(Doing::Back), ..Default::default() };
        assert_eq!(stage(&f), (Stage::Working, Some(Part::App), Some("gone")));
    }

    #[test]
    fn the_page_gets_plain_words() {
        let v = view("R5", "Galaxy S24", &Facts { here: true, said: Some(&phone_says()), update: true, ..Default::default() });
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["stage"], "on");
        assert_eq!((&json["hasLinux"], &json["linuxUp"], &json["sims"], &json["update"]), (&true.into(), &true.into(), &1.into(), &true.into()));
        assert_eq!((&json["busy"], &json["alone"], &json["small"]), (&false.into(), &false.into(), &true.into()));
        // What the card says before a "Turn off": only what came with it goes with it.
        let goes = |small, stays| view("R5", "Galaxy S24", &Facts { here: true, said: Some(&Said { small, stays, ..phone_says() }), ..Default::default() }).goes;
        assert_eq!((goes(true, false), goes(true, true), goes(false, true), goes(false, false)), (true, false, false, false));
        let v = view("R5", "Galaxy S24", &Facts { here: true, doing: Some(Doing::App), ..Default::default() });
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!((&json["stage"], &json["at"], &json["needMb"]), (&"working".into(), &"app".into(), &0.into()));
        // Not to be left alone yet, and nothing is claimed of a Linux that nobody has asked about.
        assert_eq!((&json["busy"], &json["small"]), (&true.into(), &false.into()));
        // A right that the phone refused is a word about a phone that has this on and needs the computer.
        let refused = |said: Said| view("R5", "Redmi", &Facts { here: true, said: Some(&said), refused: true, ..Default::default() }).refused;
        let on = phone_says();
        assert_eq!((refused(on.clone()), refused(Said { alone: true, ..on.clone() }), refused(Said { on: false, ..on })), (true, false, false));
    }
}
