//! The phone app's door for the texts in its Linux: a provider that only adb's
//! shell may call, asked and answered in the form remote access's has
//! (dexremote::usb). This file reads its answers; nothing in them is anybody's
//! text, name or number.
//!
//! What an answer may do is limited to what a card shows. Android gives a door's
//! name to one app only, and where ours is not on the phone, or is an older one
//! without this door, any other app may have taken it. So every field is a
//! number, one of the words below, or cut down to plain letters, and what is
//! run on a phone is never taken from here (`part`).

use serde_json::Value;

/// The door's provider, in the desktop launcher.
pub(super) const DOOR: &str = "content://com.ccrstech.openandroiddex.launcher.phonelink";

/// Whether Linux is on the phone, and up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Linux {
    Missing,
    Installing,
    Installed,
    Running,
    Failed,
}

/// Where the phone's own part is, the one that reads and sends the texts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Link {
    Starting,
    Ready,
    /// Only a computer can start it: Android 10 and older, or never paired with itself, or it failed twice.
    Pc,
    /// It starts by itself once the phone is on Wi-Fi.
    Wifi,
    /// The phone shows a question that is answered there.
    Ask,
    /// Developer options or USB debugging are off.
    DevOff,
    Off,
    Failed,
}

/// What keeps the phone from getting on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Problem {
    Space,
    Network,
    /// It waits for Wi-Fi: with mobile data alone it downloads nothing until
    /// its owner says so.
    Mobile,
    /// Another Linux is on the phone, and stays as it is.
    Distro,
    Stopped,
    Unknown,
}

/// Why a phone can never have this.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cannot {
    Android,
    Processor,
    /// No phone part: a tablet with Wi-Fi alone.
    NoTexts,
}

/// The phone's answer to `status`, `on` and `off`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Said {
    pub on: bool,
    pub cannot: Option<Cannot>,
    /// The Linux that is on the phone, by the phone's name for it ("void", "ubuntu").
    pub distro: Option<String>,
    /// A Linux without a desktop: Messages fills its screen, and it is on the phone for
    /// Messages alone. Of one that is still to be set up too: "on" would make such a one.
    pub small: bool,
    /// "Turn off" leaves that Linux on the phone: it has a desktop, or somebody has put
    /// something of their own into it.
    pub stays: bool,
    pub linux: Linux,
    /// What the setup of Linux is at, one of [`STEPS`].
    pub step: Option<&'static str>,
    /// Of the whole setup.
    pub pct: u8,
    pub problem: Option<Problem>,
    pub need_mb: u64,
    pub free_mb: u64,
    /// What the setup still has to download, where the phone says so.
    pub load_mb: u64,
    /// Mobile data is all the phone has at this moment, or another network that is paid for.
    pub metered: bool,
    /// A switch of the phone's maker, off for our app, keeps it from starting by
    /// itself after a restart (Xiaomi's Autostart).
    pub no_autostart: bool,
    pub link: Link,
    /// The phone's part runs, and answers.
    pub helper: bool,
    /// The phone can start it by itself, over its own Wi-Fi: no computer is
    /// needed, not even after a restart.
    pub alone: bool,
    /// Switched off, with something still to be put back, by its part or by our app there.
    pub left: bool,
    /// The phone has its Wireless debugging on for a moment and for itself alone, to
    /// start its part. Whoever is connected that way is hung up on half a minute later.
    pub loan: bool,
    /// SIM cards that work; None while the phone's part has not said.
    pub sims: Option<u32>,
}

/// The parts of a Linux setup the door names, in their order.
pub(super) const STEPS: [&str; 5] = ["download", "unpack", "update", "desktop", "finish"];

/// Why there is no such answer.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum NoAnswer {
    /// The phone has our app without this door, an older one, or not at all.
    NoDoor,
    /// The phone is not on adb at the moment.
    Gone,
    /// The phone was restarted and nobody has unlocked it since: until then
    /// Android starts no app of its owner's, and finds no door.
    Locked,
    /// It has the door and said no, with the door's own word for why.
    Refused(String),
    /// Nothing that can be read: what came instead, for the log.
    Silent(String),
}

/// Read what `content call` printed.
///
/// Field by field, each with its own default: a phone app older than this one
/// leaves some out, a newer one says more, and neither may make the rest
/// unreadable.
pub(super) fn read(printed: &str) -> Result<Said, NoAnswer> {
    let Some(json) = dexremote::usb::answer_json(printed) else {
        return Err(if dexremote::usb::no_provider(printed) {
            NoAnswer::NoDoor
        } else {
            NoAnswer::Silent(first_line(printed))
        });
    };
    let v: Value = serde_json::from_str(&json).map_err(|e| NoAnswer::Silent(e.to_string()))?;
    if v["ok"].as_bool() != Some(true) {
        let code = plain_word(&v, "error", 24).unwrap_or("failed".into());
        // A door of an earlier build, which does not know this call yet.
        return Err(if matches!(code.as_str(), "unknown-method" | "unsupported") { NoAnswer::NoDoor } else { NoAnswer::Refused(code) });
    }
    let yes = |key: &str| v[key].as_bool() == Some(true);
    let (on, helper) = (yes("on"), yes("helper"));
    let link = match word(&v, "link") {
        // What kept the part from running is over once it runs. The phone finds that out
        // only when Messages next asks for a connection, and says the old word until then.
        Some("pc" | "wifi" | "ask" | "devoff" | "off") if helper => Link::Ready,
        Some("ready") => Link::Ready,
        Some("pc") => Link::Pc,
        Some("wifi") => Link::Wifi,
        Some("ask") => Link::Ask,
        Some("devoff") => Link::DevOff,
        Some("off") => Link::Off,
        Some("failed") => Link::Failed,
        _ => Link::Starting,
    };
    Ok(Said {
        on,
        cannot: (v["supported"].as_bool() == Some(false)).then(|| match word(&v, "why") {
            Some("android") => Cannot::Android,
            Some("processor") => Cannot::Processor,
            _ => Cannot::NoTexts,
        }),
        distro: plain_word(&v, "distro", 32),
        linux: match word(&v, "linux") {
            Some("installing") => Linux::Installing,
            Some("installed") => Linux::Installed,
            Some("running") => Linux::Running,
            Some("failed") => Linux::Failed,
            _ => Linux::Missing,
        },
        step: word(&v, "step").and_then(|w| STEPS.into_iter().find(|s| *s == w)),
        pct: v["pct"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as u8,
        problem: word(&v, "problem").map(|w| match w {
            "space" => Problem::Space,
            "network" => Problem::Network,
            "mobile" => Problem::Mobile,
            "distro" => Problem::Distro,
            "stopped" => Problem::Stopped,
            _ => Problem::Unknown,
        }),
        need_mb: count(&v, "needMb"),
        free_mb: count(&v, "freeMb"),
        load_mb: count(&v, "loadMb"),
        small: yes("small"),
        // An app that says nothing of it takes no Linux away.
        stays: v["stays"].as_bool().unwrap_or(!yes("small")),
        metered: yes("metered"),
        no_autostart: v["autostart"].as_bool() == Some(false),
        link,
        helper,
        alone: yes("paired"),
        left: yes("left") && !on,
        loan: yes("loan"),
        sims: v["sims"].as_i64().and_then(|n| u32::try_from(n).ok()),
    })
}

/// Whether `ok` is all there is to read, for a call whose answer is no state
/// of the phone (`open`).
pub(super) fn read_ok(printed: &str) -> Result<(), NoAnswer> {
    match read(printed) {
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// A text field that says something.
fn word<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty())
}

/// One that is kept as it is, for the card or a log: a few plain letters, or nothing.
fn plain_word(v: &Value, key: &str, most: usize) -> Option<String> {
    let plain = |s: &&str| s.len() <= most && s.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'));
    word(v, key).filter(plain).map(String::from)
}

fn count(v: &Value, key: &str) -> u64 {
    v[key].as_f64().filter(|n| *n > 0.0).unwrap_or(0.0) as u64
}

/// Enough of what was printed to know it in a log: a stack trace says the rest at length.
fn first_line(printed: &str) -> String {
    printed.trim().lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect()
}

/// The door's answer as `content call` prints it, for the tests.
#[cfg(test)]
pub(super) fn printed(json: &str) -> String {
    format!("Result: Bundle[{{result={}}}]\r\n", dexremote::b64url(json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_whole_answer() {
        let answer = json!({
            "ok": true, "v": 1, "on": true, "supported": true, "why": null, "distro": "void", "linux": "installing", "step": "unpack", "pct": 37,
            "problem": null, "needMb": 1450, "freeMb": 9000, "link": "pc", "helper": false, "paired": false, "sims": 1, "app": "1.0",
        });
        let a = read(&printed(&answer.to_string())).unwrap();
        assert!(a.on && !a.helper && !a.alone && !a.left);
        assert_eq!((a.cannot, a.problem), (None, None));
        assert_eq!((a.distro.as_deref(), a.linux, a.step, a.pct), (Some("void"), Linux::Installing, Some("unpack"), 37));
        assert_eq!((a.need_mb, a.free_mb, a.link, a.sims), (1450, 9000, Link::Pc, Some(1)));
    }

    #[test]
    fn a_part_that_runs_has_nothing_in_its_way() {
        let link = |link: &str, helper: bool| read(&printed(&json!({ "ok": true, "on": true, "link": link, "helper": helper }).to_string())).unwrap().link;
        assert_eq!((link("pc", false), link("pc", true)), (Link::Pc, Link::Ready));
        assert_eq!((link("wifi", false), link("wifi", true)), (Link::Wifi, Link::Ready));
        // It is there and cannot do it, or is about to: that is as it says.
        assert_eq!((link("failed", true), link("starting", true)), (Link::Failed, Link::Starting));
    }

    #[test]
    fn mobile_data_and_autostart_are_read_where_the_phone_says_them() {
        let said = |json: &str| read(&printed(json)).unwrap();
        let waits = said(r#"{"ok":true,"on":true,"linux":"installing","problem":"mobile","metered":true,"loadMb":1010,"autostart":false}"#);
        assert_eq!((waits.problem, waits.metered, waits.load_mb, waits.no_autostart), (Some(Problem::Mobile), true, 1010, true));
        // An older app says nothing of them, and most phones have no such switch.
        let quiet = said(r#"{"ok":true,"on":true,"linux":"installing"}"#);
        assert_eq!((quiet.problem, quiet.metered, quiet.load_mb, quiet.no_autostart), (None, false, 0, false));
        assert!(!said(r#"{"ok":true,"autostart":true}"#).no_autostart);
    }

    #[test]
    fn a_linux_without_a_desktop_is_one_only_where_the_phone_says_so() {
        let small = |json: &str| read(&printed(json)).unwrap().small;
        assert!(small(r#"{"ok":true,"on":true,"distro":"void","linux":"running","small":true}"#));
        // Before the click: what the setup would make.
        assert!(small(r#"{"ok":true,"on":false,"linux":"missing","small":true}"#));
        // A Linux with a desktop, and an app that knows no other: the card speaks of the desktop.
        assert!(!small(r#"{"ok":true,"on":true,"distro":"void","linux":"running","small":false}"#));
        assert!(!small(r#"{"ok":true,"on":true,"distro":"void","linux":"running"}"#));
    }

    #[test]
    fn what_a_turn_off_takes_away_is_what_the_phone_says() {
        let stays = |json: &str| read(&printed(json)).unwrap().stays;
        assert!(!stays(r#"{"ok":true,"small":true,"stays":false}"#) && !stays(r#"{"ok":true,"small":true}"#));
        // Somebody has put something into it; it has a desktop; an app that knows neither word.
        assert!(stays(r#"{"ok":true,"small":true,"stays":true}"#) && stays(r#"{"ok":true,"small":false,"stays":true}"#));
        assert!(stays(r#"{"ok":true,"linux":"running"}"#));
    }

    #[test]
    fn what_is_left_counts_once_it_is_off() {
        let said = |json: &str| read(&printed(json)).unwrap();
        assert!(said(r#"{"ok":true,"on":true,"paired":true}"#).alone);
        assert!(said(r#"{"ok":true,"on":false,"left":true}"#).left);
        assert!(!said(r#"{"ok":true,"on":true,"left":true}"#).left);
        assert!(said(r#"{"ok":true,"loan":true}"#).loan && !said(r#"{"ok":true}"#).loan);
    }

    #[test]
    fn an_app_that_says_less_or_more_is_read_all_the_same() {
        let a = read(&printed(r#"{"ok":true}"#)).unwrap();
        assert_eq!((a.on, a.cannot, a.linux, a.link, a.sims), (false, None, Linux::Missing, Link::Starting, None));
        // Words and kinds of a later build: each field for itself.
        let a = read(&printed(
            r#"{"ok":true,"on":true,"linux":"running","link":"teleport","step":"polish","pct":"many","problem":"gremlins","sims":-1,"needMb":-5,"calls":{"a":1}}"#,
        ))
        .unwrap();
        assert_eq!((a.on, a.linux, a.link, a.step, a.pct), (true, Linux::Running, Link::Starting, None, 0));
        assert_eq!((a.problem, a.sims, a.need_mb), (Some(Problem::Unknown), None, 0));
        assert_eq!(read(&printed(r#"{"ok":true,"pct":250.9}"#)).unwrap().pct, 100);
    }

    #[test]
    fn a_phone_that_can_never_have_it_says_why() {
        let why = |w: &str| read(&printed(&format!(r#"{{"ok":true,"supported":false,"why":"{w}"}}"#))).unwrap().cannot;
        assert_eq!(why("android"), Some(Cannot::Android));
        assert_eq!(why("processor"), Some(Cannot::Processor));
        assert_eq!(why("notexts"), Some(Cannot::NoTexts));
    }

    #[test]
    fn no_answer_says_which_kind() {
        let old = "Error while accessing provider:com.ccrstech.openandroiddex.launcher.phonelink\r\n\
                   java.lang.IllegalStateException: Could not find provider: com.ccrstech.openandroiddex.launcher.phonelink\r\n\tat com.android…";
        assert_eq!(read(old), Err(NoAnswer::NoDoor));
        assert_eq!(read(&printed(r#"{"ok":false,"error":"unknown-method"}"#)), Err(NoAnswer::NoDoor));
        assert_eq!(read(&printed(r#"{"ok":false,"error":"nolinux","why":"x"}"#)), Err(NoAnswer::Refused("nolinux".into())));
        assert_eq!(read(&printed(r#"{"ok":false}"#)), Err(NoAnswer::Refused("failed".into())));
        assert_eq!(read("Result: null"), Err(NoAnswer::Silent("Result: null".into())));
        assert!(matches!(read(&printed("not json")), Err(NoAnswer::Silent(_))));
        assert!(matches!(read(""), Err(NoAnswer::Silent(_))));
        assert_eq!(read_ok(&printed(r#"{"ok":true}"#)), Ok(()));
        assert_eq!(read_ok(&printed(r#"{"ok":false,"error":"setup"}"#)), Err(NoAnswer::Refused("setup".into())));
    }

    /// Another app at the door of ours, with something of its own in every field.
    #[test]
    fn nothing_of_a_strangers_gets_through() {
        let long = "x".repeat(300_000);
        for evil in ["$(reboot)", "`reboot`", "'; reboot; '", "\"; reboot #", "a\nreboot", "a\rb\u{1b}[2Jc\u{0}", "\u{202e}daolnwod", "Ubuntu", &long] {
            let all = json!({
                "ok": true, "v": evil, "on": true, "supported": evil, "why": evil, "distro": evil, "linux": evil, "step": evil, "pct": evil, "problem": null,
                "needMb": evil, "freeMb": evil, "small": evil, "stays": evil, "link": evil, "helper": evil, "start": evil, "paired": evil, "sims": evil, "app": evil, "serial": evil, "name": evil,
            });
            let a = read(&printed(&all.to_string())).unwrap();
            // No word of it is left anywhere: with "on" true it is as good as an answer that says no more than that.
            assert_eq!(a, read(&printed(r#"{"ok":true,"on":true}"#)).unwrap());
            let no = json!({ "ok": false, "error": evil, "why": evil });
            assert_eq!(read(&printed(&no.to_string())), Err(NoAnswer::Refused("failed".into())));
            // What is no answer at all goes into the log, in one line and not a long one.
            let Err(NoAnswer::Silent(log)) = read(evil) else { panic!() };
            assert!(log.len() <= 600 && !log.contains(|c: char| c.is_control()), "{log:?}");
        }
        assert_eq!(read(&printed(r#"{"ok":true,"distro":"void"}"#)).unwrap().distro.as_deref(), Some("void"));
    }
}
