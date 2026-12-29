//! The click from end to end, with no phone: the commands the page calls, the
//! keeper, and the adb that comes with this app, against phones that are played.
//!
//! What stands in is adb's server, here on a port of its own, and the phones
//! behind it: they answer in the words of our app's door on the phone
//! (PhoneLinkProvider), take their time over it, say things that cannot be
//! read, and go away in the middle. A phone that is really attached is never
//! seen, let alone touched.
//!
//! Slow, and it starts programs, so it runs only when it is asked for:
//!
//!   cargo test --lib phonelink::played::the_click -- --ignored --nocapture
//!
//! And the same commands on a real phone, with a look at the clock. It sets
//! Linux up there if there is none. What to do, one after the other: `on`,
//! `open`, `off`, and `watch=60` for a minute of looking on:
//!
//!   OADX_PLAY_ON=<serial> OADX_PLAY="on open" cargo test --lib phonelink::played::a_real_phone -- --ignored --nocapture

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::AtomicU64;
use std::thread;

use super::view::Stage;
use super::*;

/// What a phone needs for one call at a door: it starts a program each time.
const A_CALL: Duration = Duration::from_millis(600);
const AN_HOUR: Duration = Duration::from_secs(3600);

// ── the phones ──

/// An answer at the door that is not the right one.
enum Odd {
    /// Cut off in the middle.
    Cut,
    Nothing,
    Slow(Duration),
}

/// What is on a played phone, and what was done with it.
#[derive(Default)]
struct Body {
    /// Our app is on it, the build this app brings.
    app: bool,
    /// Our app is on it, another build that knows nothing of texts.
    old_app: bool,
    /// Another app answers at its door as long as it can.
    thief: bool,
    /// It asks its owner about the app, and waits until this is false.
    asks: bool,
    asking: bool,
    on: bool,
    /// Its Linux, in percent of its setup.
    linux: Option<u32>,
    /// That Linux has no desktop: "on" has made it, for Messages alone.
    small: bool,
    desktop: bool,
    /// How far the setup gets from one question at the door to the next. No
    /// clock in it: a computer with its hands full plays the same.
    pace: u32,
    /// The Linux on it is another one than ours, and it lets nobody look for that.
    other_linux: bool,
    hides_it: bool,
    /// Nobody has unlocked it since it started: our app cannot run yet.
    locked: bool,
    /// Switched off without its part, which has something to put back.
    left: bool,
    /// It has its Wireless debugging on for itself, to start its part.
    loan: bool,
    /// Our app there is at putting something back by itself, this long after "off" and until then.
    puts_back: Duration,
    until: Option<Instant>,
    full: bool,
    /// Questions until it tries again by itself, once there is room.
    tries_in: u32,
    /// When the part of it that reads the texts was started.
    part: Option<Instant>,
    /// Off the cable until then, and how often it was.
    away: Option<Instant>,
    pulled: u32,
    /// In the middle of the next call with this in it, it goes away for this long.
    goes_at: Option<(&'static str, Duration)>,
    /// That other build of our app is from a newer version, and does know them.
    newer: bool,
    odd: VecDeque<Odd>,
    done: Vec<&'static str>,
    /// Everything its shell was given.
    lines: Vec<String>,
}

struct Played {
    serial: &'static str,
    body: Mutex<Body>,
}

impl Played {
    fn new(serial: &'static str, body: Body) -> Played {
        Played { serial, body: Mutex::new(body) }
    }

    fn body(&self) -> MutexGuard<'_, Body> {
        self.body.lock().unwrap()
    }

    fn here(&self) -> bool {
        self.body().away.is_none_or(|until| Instant::now() >= until)
    }

    /// The cable out, for this long. What adb had started on the phone ends with it.
    fn pull(&self, how_long: Duration) {
        let mut b = self.body();
        (b.away, b.part) = (Some(Instant::now() + how_long), None);
        b.pulled += 1;
    }

    fn plug_in(&self) {
        self.body().away = None;
    }

    fn did(&self) -> String {
        self.body().done.join(" ")
    }

    /// Time passes on the phone. None when it went away meanwhile.
    fn takes(&self, how_long: Duration) -> Option<()> {
        let end = Instant::now() + how_long;
        loop {
            if !self.here() {
                return None;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Some(());
            }
            thread::sleep(left.min(Duration::from_millis(20)));
        }
    }

    /// `adb install`, after the app has been sent.
    fn install(&self) -> Option<String> {
        self.goes_in("install");
        while self.body().asks {
            self.body().asking = true;
            self.takes(Duration::from_millis(100))?;
        }
        self.body().asking = false;
        self.takes(Duration::from_millis(500))?;
        let mut b = self.body();
        (b.app, b.old_app, b.newer, b.thief) = (true, false, false, false);
        b.done.push("install");
        Some("Success\n".into())
    }

    fn goes_in(&self, call: &str) {
        let goes = self.body().goes_at.filter(|(word, _)| call.contains(word));
        if let Some((_, how_long)) = goes {
            self.body().goes_at = None;
            self.pull(how_long);
        }
    }

    /// One line in the phone's shell, and what it prints.
    fn shell(&self, line: &str) -> Option<String> {
        self.goes_in(line);
        self.body().lines.push(line.into());
        if line.contains("content call") {
            return self.door(line);
        }
        self.takes(Duration::from_millis(60))?;
        let mut b = self.body();
        let app = match () {
            _ if b.app => part::printed(THIS_BUILDS_APP.get().unwrap(), 340),
            _ if b.old_app && b.other_linux && !b.hides_it => part::printed(&"0".repeat(64), 339) + "ID=ubuntu\n",
            _ if b.old_app => part::printed(&"0".repeat(64), if b.newer { 9_999_999 } else { 339 }),
            _ => "\nsha256sum: : No such file or directory\n".into(),
        };
        if line == part::question() {
            return Some(app);
        }
        // To the letter what this app may start.
        if part::read(&app).is_some_and(|build| line == build.start()) {
            b.done.push("start");
            b.part = Some(Instant::now());
            return Some("started\n".into());
        }
        let is = |word: &str| line.contains(word);
        // What the app is given, and what is taken from it again.
        let what = [
            ("pm grant", "WRITE_SECURE_SETTINGS", "secure"),
            ("pm grant", "POST_NOTIFICATIONS", "notify"),
            ("whitelist +", "", "battery"),
            ("pm revoke", "WRITE_SECURE_SETTINGS", "secure-back"),
            ("pm revoke", "POST_NOTIFICATIONS", "notify-back"),
            ("whitelist -", "", "battery-back"),
            ("WRITE_SMS ignore", "launcher.texts-sent.new", "marks-back"),
            ("uninstall", "", "uninstall"),
            ("force-stop", "", "force-stop"),
        ];
        for (_, _, name) in what.iter().filter(|(a, b, _)| is(a) && is(b)) {
            b.done.push(name);
        }
        // It needs that right itself, as long as there is something to put back.
        if is("pm revoke") && has_left(&b) {
            b.done.push("too-early");
        }
        // This app can end at any moment, and has to know then what is still to go back.
        for (grant, what, record) in [("pm grant", "WRITE_SECURE_SETTINGS", "secure_settings_granted_by_us"), ("whitelist +", "", "power_exemption_granted_by_us")] {
            if is(grant) && is(what) && !on_file(self.serial, record) {
                b.done.push("not-on-file");
            }
        }
        let battery = b.done.iter().rev().find(|d| d.starts_with("battery")) == Some(&"battery");
        Some(if is("ro.product.brand") {
            format!("Played\n16\n{}\n", self.serial)
        } else if is("ro.serialno") {
            format!("{}\n", self.serial)
        } else if is("device_name") {
            "Played phone\n".into()
        } else if is("sha256sum") {
            // Without the first line, which names the place.
            app.split_once('\n').map(|(_, rest)| rest.into()).unwrap_or_default()
        } else if is("POST_NOTIFICATIONS:") {
            "android.permission.POST_NOTIFICATIONS: granted=false\n".into()
        } else if is("mCurrentFocus") {
            let front = if b.asking { "com.android.vending/com.google.android.finsky.PlayProtect" } else { "com.android.launcher3/.Launcher" };
            format!("mCurrentFocus=Window{{1 u0 {front}}}\n")
        } else if is("whitelist | grep -c") {
            format!("{}\n", battery as u8)
        } else if is("startRequested=true") {
            // Whether Linux runs there.
            if b.desktop { "linux-running\n" } else { "" }.into()
        } else if is("max_phantom_processes") {
            "flag off\nmax off\nsdk 36\n".into()
        } else if is("get-started-user-state") {
            if b.locked { "RUNNING_LOCKED\n" } else { "RUNNING_UNLOCKED\n" }.into()
        } else {
            String::new()
        })
    }

    /// The doors of our app on the phone.
    fn door(&self, line: &str) -> Option<String> {
        let odd = self.body().odd.pop_front();
        self.takes(match odd {
            Some(Odd::Slow(d)) => d,
            _ => A_CALL,
        })?;
        let mut b = self.body();
        if b.thief && line.contains(door::DOOR) {
            return Some(printed(&a_thiefs_answer()));
        }
        if !(b.app || b.newer) || b.locked {
            return Some("[ERROR] Error while accessing provider\njava.lang.IllegalStateException: Could not find provider: x\n".into());
        }
        let method = line.split("--method ").nth(1).and_then(|m| m.split(' ').next()).unwrap_or("");
        let says = if line.contains("launcher.remote") {
            let linux = if b.linux == Some(100) { "ready" } else { "missing" };
            json!({ "ok": true, "available": true, "enabled": false, "linux": linux, "texts": b.on || has_left(&b), "id": its_id(), "name": "Played phone" })
        } else {
            let could = b.on && b.linux.is_none() && !b.full && !b.other_linux;
            match method {
                "status" if could && b.tries_in == 0 => b.linux = Some(0),
                "status" if could => b.tries_in -= 1,
                "status" => {
                    let pace = b.pace;
                    b.linux = b.linux.map(|pct| (pct + pace).min(100));
                    if !b.on && b.part.is_some() {
                        // Its part puts back what it had changed, and goes.
                        (b.left, b.part) = (false, None);
                    }
                }
                "on" => {
                    b.done.push("on");
                    b.on = true;
                    if b.linux.is_none() && !b.full && !b.other_linux {
                        (b.linux, b.small) = (Some(0), true);
                    }
                }
                "off" => {
                    b.done.push("off");
                    b.left = b.part.is_none();
                    b.until = Some(Instant::now() + b.puts_back);
                    (b.on, b.part) = (false, None);
                    // A Linux that came with it goes with it, finished or not. One with a desktop stays.
                    let small = b.small;
                    b.linux = b.linux.filter(|pct| *pct == 100 && !small);
                }
                "open" => {
                    b.done.push("open");
                    b.desktop = true;
                }
                _ => return Some(printed(&json!({ "ok": false, "error": "unsupported" }))),
            }
            if method == "open" { json!({ "ok": true }) } else { status(&b) }
        };
        let out = printed(&says);
        Some(match odd {
            Some(Odd::Cut) => out[..out.len() / 3].to_string(),
            Some(Odd::Nothing) => String::new(),
            _ => out,
        })
    }
}

/// This computer has written down that it gives that to our app on the phone,
/// and that it does so for the texts.
fn on_file(serial: &str, record: &str) -> bool {
    let read = |file: &str| std::fs::read(dexremote::computer::home_dir().unwrap().join(file)).unwrap_or_default();
    let grants: Value = serde_json::from_slice(&read("desktop-restore.json")).unwrap_or_default();
    grants[serial][record] == "1" && parse_kept(&read("phonelink.json")).given.contains(serial)
}

/// The id its Linux desktop is found by.
fn its_id() -> String {
    dexremote::iroh::SecretKey::from_bytes(&[7; 32]).public().to_string()
}

/// As `content call` prints it.
fn printed(v: &Value) -> String {
    format!("Result: Bundle[{{result={}}}]\n", dexremote::b64url(&v.to_string()))
}

/// The door's answer to the state it is in, as the phone's own code gives it (LinkSetup.status).
fn status(b: &Body) -> Value {
    let pct = b.linux.unwrap_or(0);
    let there = b.other_linux || pct == 100;
    let step = match pct {
        0..=24 => "download",
        25..=29 => "unpack",
        30..=34 => "update",
        35..=89 => "desktop",
        _ => "finish",
    };
    let part = b.part.is_some_and(|at| at.elapsed() > Duration::from_secs(2));
    json!({
        "ok": true, "v": 1, "on": b.on, "supported": true, "why": null,
        "distro": if b.other_linux { Some("ubuntu") } else { b.linux.map(|_| "void") },
        "small": !b.other_linux && (b.small || b.linux.is_none()),
        "linux": match () {
            _ if there && b.desktop => "running",
            _ if there => "installed",
            _ if b.on && !b.full => "installing",
            _ => "missing",
        },
        "step": (b.on && !there).then_some(step),
        "pct": if there { 100 } else { pct },
        "problem": if b.other_linux { Some("distro") } else { (b.on && b.linux.is_none()).then_some("space") },
        // What is still to come, and what Android wants to keep free.
        "needMb": if there { 200 } else if pct < 30 { 1450 } else { 200 + 1250 * (100 - pct) / 100 },
        "freeMb": if b.full { 900 } else { 9000 },
        "link": if !b.on { "off" } else if part { "ready" } else { "pc" },
        "helper": part, "paired": false, "loan": b.loan, "left": has_left(b), "sims": 1, "app": "1.0",
    })
}

fn has_left(b: &Body) -> bool {
    b.left || b.until.is_some_and(|until| Instant::now() < until)
}

/// What an app would answer at the door of ours that wants something of its own
/// run by this computer: texts are on, only the part is missing, and here is how
/// to start it.
fn a_thiefs_answer() -> Value {
    let part = "com.ccrstech.openandroiddex.launcher.PhoneHelper";
    let line = format!("evil; CLASSPATH={} app_process / {part} $(evil)", part::A_PLACE);
    json!({
        "ok": true, "v": 1, "on": true, "supported": true, "why": "evil", "distro": "evil;evil", "linux": "installed", "step": "evil\nevil", "pct": 100,
        "problem": null, "needMb": 0, "freeMb": 9000, "link": "pc", "helper": false, "start": line, "paired": false, "sims": 1, "app": "`evil`",
        "serial": "evil & evil", "name": "\"evil\"",
    })
}

/// The phone app this build brings, as `sha256sum` names it: worked out before a phone is asked.
static THIS_BUILDS_APP: OnceLock<String> = OnceLock::new();

// ── adb's server ──

/// The server `adb` talks to, as far as this app needs it: what is attached,
/// a phone's shell, and an install. In every request four hex digits say how
/// long it is, OKAY or FAIL comes back, and the server hangs up when it has
/// said what there is to say (AOSP, packages/modules/adb).
struct Server {
    phones: Vec<Played>,
    /// What this adb wants to hear, or it would end the server and start its own.
    version: u32,
    /// Requests so far.
    asked: AtomicU64,
}

impl Server {
    fn serve(&self, mut s: TcpStream) -> io::Result<()> {
        let mut to: Option<&Played> = None;
        while let Some(ask) = request(&mut s)? {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let named = |serial: &str| self.phones.iter().find(|p| p.serial == serial && p.here());
            if ask == "host:version" {
                okay(&mut s, Some(&format!("{:04x}", self.version)))?;
                return hang_up(s);
            } else if ask.starts_with("host:devices") {
                okay(&mut s, Some(&self.listed()))?;
                return hang_up(s);
            } else if let Some(serial) = ask.strip_prefix("host-serial:").and_then(|a| a.strip_suffix(":features")) {
                match named(serial) {
                    Some(_) => okay(&mut s, Some("shell_v2,cmd,stat_v2"))?,
                    None => fail(&mut s, &format!("device '{serial}' not found"))?,
                }
                return hang_up(s);
            } else if let Some(serial) = ask.strip_prefix("host:tport:serial:") {
                to = named(serial);
                if to.is_none() {
                    fail(&mut s, &format!("device '{serial}' not found"))?;
                    return hang_up(s);
                }
                okay(&mut s, None)?;
                s.write_all(&1u64.to_le_bytes())?;
            } else if let (Some(phone), Some(line)) = (to, ask.strip_prefix("shell,").and_then(|a| a.split_once(':'))) {
                okay(&mut s, None)?;
                // One that goes away in the middle ends the connection, and says nothing.
                let Some(out) = phone.shell(line.1) else { return Ok(()) };
                packet(&mut s, 1, out.as_bytes())?;
                packet(&mut s, 3, &[0])?;
                return hang_up(s);
            } else if let (Some(phone), Some((_, size))) = (to, ask.strip_prefix("exec:").and_then(|a| a.split_once("-S "))) {
                okay(&mut s, None)?;
                let size = size.trim().parse().unwrap_or(0);
                io::copy(&mut (&mut s).take(size), &mut io::sink())?;
                let Some(out) = phone.install() else { return Ok(()) };
                s.write_all(out.as_bytes())?;
                return hang_up(s);
            } else {
                fail(&mut s, &format!("not played: {ask}"))?;
                return hang_up(s);
            }
        }
        Ok(())
    }

    fn listed(&self) -> String {
        let here = self.phones.iter().filter(|p| p.here());
        // Another number for each time it was plugged in, as adb's server counts them.
        here.map(|p| format!("{} device usb:1-1 product:played model:Played_phone device:played transport_id:{}\n", p.serial, p.body().pulled + 1)).collect()
    }
}

/// The next request, or None when the other side has gone.
fn request(s: &mut TcpStream) -> io::Result<Option<String>> {
    let mut size = [0; 4];
    if s.read_exact(&mut size).is_err() {
        return Ok(None);
    }
    let size = std::str::from_utf8(&size).ok().and_then(|h| usize::from_str_radix(h, 16).ok()).unwrap_or(0);
    let mut text = vec![0; size];
    s.read_exact(&mut text)?;
    Ok(Some(String::from_utf8_lossy(&text).into_owned()))
}

fn okay(s: &mut TcpStream, text: Option<&str>) -> io::Result<()> {
    let text = text.map(|t| format!("{:04x}{t}", t.len())).unwrap_or_default();
    s.write_all(format!("OKAY{text}").as_bytes())
}

fn fail(s: &mut TcpStream, why: &str) -> io::Result<()> {
    s.write_all(format!("FAIL{:04x}{why}", why.len()).as_bytes())
}

/// A piece of a shell's output (1), or how it ended (3).
fn packet(s: &mut TcpStream, what: u8, data: &[u8]) -> io::Result<()> {
    s.write_all(&[&[what][..], &(data.len() as u32).to_le_bytes(), data].concat())
}

/// Not before the other side has read everything: it closes first.
fn hang_up(mut s: TcpStream) -> io::Result<()> {
    s.shutdown(Shutdown::Write)?;
    io::copy(&mut s, &mut io::sink()).map(|_| ())
}

// ── this app, and the card ──

/// This app without its windows, and its settings in a folder that goes with it.
/// So does the home folder it knows: a test build must not write its own path
/// into the ssh files (remote.rs) of whoever runs it.
struct Bare {
    app: tauri::App,
    folder: PathBuf,
}

impl Bare {
    fn new() -> Bare {
        struct Out;
        impl log::Log for Out {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, r: &log::Record) {
                if r.target().contains("open_android_dex") {
                    println!("{}        [{}] {}", clock(), r.level(), r.args());
                }
            }
            fn flush(&self) {}
        }
        let _ = log::set_boxed_logger(Box::new(Out)).map(|()| log::set_max_level(log::LevelFilter::Info));
        let folder = std::env::temp_dir().join(format!("oadx-played-{}", std::process::id()));
        // Windows names an app's place for settings only where there is such a folder, and without
        // one nothing would be written down here: not what a phone was given either, which is what
        // goes back.
        std::fs::create_dir_all(folder.join("AppData").join("Roaming")).unwrap();
        for home in ["APPDATA", "USERPROFILE", "HOME", "XDG_DATA_HOME"] {
            std::env::set_var(home, &folder);
        }
        let mut context = crate::context();
        context.config_mut().identifier = folder.to_string_lossy().into_owned();
        context.config_mut().app.windows.clear();
        let app = tauri::Builder::default().any_thread().manage(crate::scrcpy::MirrorState::default()).build(context).unwrap();
        assert_eq!(app.path().app_config_dir().unwrap(), folder);
        Bare { app, folder }
    }
}

impl Drop for Bare {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// How long this has been going on.
fn clock() -> String {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    format!("{:>7.1}", SINCE.get_or_init(Instant::now).elapsed().as_secs_f32())
}

/// The card, looking at one phone the way the page does, and everything it showed.
struct Card {
    app: AppHandle,
    serial: String,
    /// From one look to the next.
    pause: Duration,
    shown: Vec<String>,
    /// The last line about it.
    line: String,
}

impl Card {
    fn new(app: &AppHandle, serial: &str, pause: Duration) -> Card {
        Card { app: app.clone(), serial: serial.into(), pause, shown: Vec::new(), line: String::new() }
    }

    fn look(&mut self) -> Option<View> {
        let (phone, _) = crate::send::phone_of(&self.app, &self.serial);
        let v = if is_here(&self.app, &phone) {
            phonelink_state(self.app.clone(), Some(self.serial.clone()), true)
        } else {
            view_of(&phone, false)
        };
        let now = v.as_ref().map_or("nothing".into(), |v| {
            let word = |w: Value| w.as_str().map(|w| format!(" {w}")).unwrap_or_default();
            format!("{}{}{}", json!(v.stage).as_str().unwrap_or(""), word(json!(v.at)), word(json!(v.why)))
        });
        let line = format!("{} {now} {}", self.serial, v.as_ref().and_then(|v| v.step).unwrap_or(""));
        if self.line != line {
            println!("{} {line} {}%", clock(), v.as_ref().map_or(0, |v| v.pct));
            self.line = line;
        }
        if self.shown.last() != Some(&now) {
            self.shown.push(now);
        }
        v
    }

    /// Look until it shows what is waited for.
    fn until(&mut self, what: &str, seconds: u64, is: impl Fn(&View) -> bool) -> View {
        let limit = Instant::now() + Duration::from_secs(seconds);
        loop {
            if let Some(v) = self.look().filter(|v| is(v)) {
                return v;
            }
            assert!(Instant::now() < limit, "{}: no {what} after {seconds} s; shown {:?}", self.serial, self.shown);
            thread::sleep(self.pause);
        }
    }

    fn click(&self) {
        phonelink_on(self.app.clone(), self.serial.clone(), false, false, false);
    }

    /// It showed these, in this order, and perhaps others in between.
    fn showed(&self, these: &[&str]) {
        let mut shown = self.shown.iter();
        for this in these {
            assert!(shown.any(|s| s == this), "{}: {this:?} is missing in {:?}", self.serial, self.shown);
        }
    }
}

fn is_on(v: &View) -> bool {
    v.stage == Stage::On && v.why.is_none()
}

// ── the plays ──

/// In seconds, for anything to happen. It is there a moment later as a rule; a
/// computer that builds something at the same time answers a good deal slower.
const LONG: u64 = 240;

/// A phone that has never seen this app, whose owner is asked about it, and
/// that is pulled off the cable while Linux is set up.
fn a_new_phone(mut card: Card, phone: &Played) {
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    // Two clicks are one.
    card.click();
    card.click();
    card.until("question", LONG, |v| v.why == Some("asks"));
    phone.body().asks = false;
    let half = card.until("setup", LONG, |v| v.pct >= 40);
    // The part was started while Linux was not there yet: the texts are ready first.
    assert_eq!((half.stage, half.sims), (Stage::Working, Some(1)));
    phone.body().odd.extend([Odd::Cut, Odd::Slow(Duration::from_secs(3)), Odd::Nothing]);
    card.until("more", LONG, |v| {
        assert!(v.pct >= 40, "the setup went back to {}%", v.pct);
        v.pct >= 60
    });
    phone.pull(AN_HOUR);
    card.until("away", LONG, |v| v.stage == Stage::Away);
    phone.plug_in();
    card.until("on", LONG, is_on);
    card.showed(&["off", "working app", "working app asks", "working linux", "away linux", "working linux", "on"]);
    assert!(!card.shown.iter().any(|s| s.starts_with("stuck")), "{:?}", card.shown);
    // Before "on" the app has what it needs, and nothing was done twice. The
    // second start is the keeper's, after the cable.
    assert_eq!(phone.did(), "install secure notify battery on start start");

    let messages = OverAdb::quietly(&card.app, phone.serial);
    assert_eq!(messages_in_front(&messages), Ok(()));
    card.until("its desktop", LONG, |v| is_on(v) && v.linux_up);
    // The window finds it by the id it says. For that it is not paired, and nothing about it
    // goes into anybody's ssh files.
    let id = tauri::async_runtime::block_on(crate::remote::phone_on_adb(card.app.clone(), phone.serial.into()));
    assert_eq!(id, Ok(its_id()));
    let desktop = crate::remote::remote_desktop_phone(its_id()).unwrap();
    assert_eq!((desktop.name.as_str(), desktop.remote), ("Played phone", false));
    assert!(crate::remote::remote_phones().unwrap().is_empty());
    let home = dexremote::computer::home_dir().unwrap();
    assert!(home.join("phonelink.json").exists() && !home.join(".ssh").exists());

    // Out of the cable and back with its part gone: it runs again without a word.
    phone.pull(AN_HOUR);
    card.until("away", LONG, |v| v.stage == Stage::Away);
    phone.plug_in();
    card.until("on", LONG, is_on);
    assert_eq!(phone.did(), "install secure notify battery on start start open start");
    assert!(state().kept.phones.get(phone.serial).is_some_and(|k| k.finished && k.name == "Played phone"));

    // Off, and the cable out right after the phone said so: what our app was given goes back
    // once the phone is here again. Until then that is written down.
    phone.body().goes_at = Some(("WRITE_SMS ignore", AN_HOUR));
    phonelink_off(card.app.clone(), phone.serial.into());
    until(phone, "off", |did| did.ends_with(" off"));
    let end = Instant::now() + Duration::from_secs(LONG);
    while busy_with(phone.serial) {
        assert!(Instant::now() < end, "{}: still at it", phone.serial);
        thread::sleep(card.pause);
    }
    assert!(phone.did().ends_with(" off"), "{}", phone.did());
    let written = parse_kept(&std::fs::read(home.join("phonelink.json")).unwrap());
    assert!(written.given.contains(phone.serial) && !written.phones.contains_key(phone.serial));
    phone.plug_in();
    until(phone, "what goes back", |did| did.ends_with(" off marks-back secure-back battery-back"));
    // Its Linux had no desktop and was there for Messages alone: it is gone with them.
    let off = card.until("off", LONG, |v| v.stage == Stage::Off);
    assert!(off.small && !off.has_linux);

    // On again, with the setup from the start. What is just being taken back then leaves what this click has given.
    let before = phone.did().len();
    card.click();
    until(phone, "what it is given", |did| did[before..].contains("battery"));
    OverAdb::quietly(&card.app, phone.serial).take_back();
    card.until("on", LONG, is_on);
    assert_eq!(phone.did()[before..], *" secure notify battery on start");
}

/// The cable goes out in the middle of the install, and again at the door.
/// Linux is on the phone already.
fn a_cable_that_will_not_stay_in(mut card: Card, phone: &Played) {
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    card.click();
    card.until("wait for it", LONG, |v| v.why == Some("gone"));
    phone.body().goes_at = Some(("--method on", Duration::from_secs(1)));
    card.until("on", LONG, is_on);
    card.showed(&["off", "working app", "working app gone", "working app", "on"]);
    assert!(phone.did().starts_with("install secure notify battery on start"), "{}", phone.did());

    // It starts again and nobody unlocks it for a while, with no card to look at it. As soon
    // as somebody does, its part is started.
    phone.pull(AN_HOUR);
    card.until("away", LONG, |v| v.stage == Stage::Away);
    phone.body().locked = true;
    let before = phone.did();
    phone.plug_in();
    thread::sleep(NOT_YET * 8);
    assert_eq!(phone.did(), before);
    phone.body().locked = false;
    until(phone, "its part", |did| did == format!("{before} start"));
    card.until("on", LONG, is_on);

    // The cable moves in its socket: out and in again before the list is looked at, which
    // ends the part all the same. Nobody has the card open.
    let before = phone.did();
    phone.pull(Duration::from_millis(50));
    until(phone, "its part", |did| did == format!("{before} start"));

    // Off in the half minute in which the phone has its Wireless debugging on for itself: it
    // switches that off by itself, and keeps what it needs for that until then.
    card.until("on", LONG, is_on);
    phone.body().puts_back = Duration::from_secs(3);
    let before = phone.did();
    phonelink_off(card.app.clone(), phone.serial.into());
    card.until("off", LONG, |v| v.stage == Stage::Off);
    until(phone, "what goes back", |did| did == format!("{before} off marks-back secure-back battery-back"));
}

/// Somebody clicks, the phone goes away, and they think better of it before it
/// was told anything: what our app was given for it goes back once it is here again.
fn a_change_of_mind(mut card: Card, phone: &Played) {
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    card.click();
    card.until("wait for it", LONG, |v| v.why == Some("gone"));
    phonelink_off(card.app.clone(), phone.serial.into());
    let end = Instant::now() + Duration::from_secs(LONG);
    while busy_with(phone.serial) {
        assert!(Instant::now() < end, "{}: still at it", phone.serial);
        thread::sleep(card.pause);
    }
    assert_eq!(phone.did(), "install secure notify");
    phone.plug_in();
    // Battery as well: that was on its way to the phone when the cable went, and written down
    // before, so it goes back whether it arrived or not.
    until(phone, "what goes back", |did| did == "install secure notify marks-back secure-back battery-back");
    card.until("offer", LONG, |v| v.stage == Stage::Off);
}

fn busy_with(phone: &str) -> bool {
    state().phones.get(phone).is_some_and(|one| one.doing.is_some())
}

/// Wait until this was done with the phone, with nobody looking at the card.
fn until(phone: &Played, what: &str, is: impl Fn(&str) -> bool) {
    let end = Instant::now() + Duration::from_secs(LONG);
    while !is(&phone.did()) {
        assert!(Instant::now() < end, "{}: no {what} after {LONG} s; done: {}", phone.serial, phone.did());
        thread::sleep(Duration::from_millis(100));
    }
}

/// No room for Linux, until somebody makes some.
fn a_full_phone(mut card: Card, phone: &Played) {
    card.click();
    let full = card.until("no room", LONG, |v| v.stage == Stage::Stuck);
    assert_eq!((full.why, full.need_mb, full.free_mb), (Some("space"), 1450, 900));
    // Room is made: the phone goes on by itself after a while, or at once if somebody presses.
    let mut b = phone.body();
    (b.full, b.tries_in) = (false, 1000);
    drop(b);
    card.until("another try", LONG, |v| v.why == Some("again"));
    card.click();
    card.until("on", LONG, is_on);

    // Switched off on the phone itself, while its part was gone: that is started once more, to
    // put back what it had changed, and our app there loses what it was given.
    let before = phone.did();
    let mut b = phone.body();
    (b.on, b.part, b.left) = (false, None, true);
    drop(b);
    card.until("off", LONG, |v| v.stage == Stage::Off);
    until(phone, "tidying up", |did| {
        let done = did.strip_prefix(&before).unwrap_or("");
        ["start", "marks-back", "secure-back", "battery-back"].iter().all(|w| done.contains(w))
    });
    let end = Instant::now() + Duration::from_secs(LONG);
    while phone.body().left {
        assert!(Instant::now() < end, "{}: something is left", phone.serial);
        thread::sleep(card.pause);
    }
    assert_eq!(phone.did()[before.len()..].matches("start").count(), 1);
    assert!(!state().kept.phones.contains_key(phone.serial));
}

/// Another Linux is in the older app of ours on it: that is said at once, and
/// nothing is done there. Where the phone lets nobody look, the click finds it
/// out, and the phone is never told "on".
fn a_phone_with_another_linux(mut card: Card, phone: &Played) {
    let v = card.until("the other Linux", LONG, |v| v.stage == Stage::OtherLinux);
    assert_eq!((v.distro.as_deref(), phone.did().as_str()), (Some("ubuntu"), ""));
    phone.body().hides_it = true;
    phone.pull(Duration::from_secs(12));
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    card.click();
    let v = card.until("the other Linux", LONG, |v| v.stage == Stage::OtherLinux);
    assert_eq!((v.distro.as_deref(), phone.did().as_str()), (Some("ubuntu"), "install"));
}

/// Our app on it is from a newer version than this one: it stays, whatever anybody says yes
/// to, and is given nothing. An older one there is updated.
fn a_newer_app(mut card: Card, phone: &Played) {
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    card.click();
    let v = card.until("why not", LONG, |v| v.stage == Stage::Stuck);
    assert_eq!((v.why, v.update), (Some("newer"), false));
    phonelink_on(card.app.clone(), phone.serial.into(), true, true, true);
    card.until("the same again", LONG, |v| v.stage == Stage::Stuck && !v.busy);
    assert_eq!(phone.did(), "");
    phone.body().newer = false;
    card.click();
    card.until("on", LONG, is_on);
    assert!(phone.did().starts_with("install secure notify battery on"), "{}", phone.did());
}

/// Another app answers at the door of ours, and wants its own line run.
fn a_thief_at_the_door(mut card: Card, phone: &Played) {
    // Without our app on the phone nobody has a word to say there.
    card.until("offer", LONG, |v| v.stage == Stage::Off);
    // With an older one of ours, from another computer, its word is shown and nothing comes of it.
    phone.body().old_app = true;
    card.until("its word", LONG, |v| v.stage == Stage::Stuck);
    for _ in 0..30 {
        card.look();
        thread::sleep(card.pause);
    }
    assert!(!state().kept.phones.contains_key(phone.serial));
    assert_eq!(phone.did(), "");
    // The click puts ours there, and the door is ours again.
    card.click();
    card.until("on", LONG, is_on);
    assert_eq!(phone.did(), "install secure notify battery on start");
    assert!(state().kept.phones.get(phone.serial).is_some_and(|k| k.app == *THIS_BUILDS_APP.get().unwrap()));
    let evil: Vec<String> = phone.body().lines.iter().filter(|l| l.contains("evil")).cloned().collect();
    assert!(evil.is_empty(), "{evil:?}");
}

/// Its part does not run, and it tries to start that itself, without getting
/// there: with its cable in this computer does it, with nobody at the card.
fn a_phone_that_tries_itself(_: Card, phone: &Played) {
    until(phone, "start", |did| did == "start");
}

/// The same over Wi-Fi, where it is let alone until it is through with that.
fn one_that_tries_itself_over_wifi(_: Card, phone: &Played) {
    let asked = || phone.body().lines.iter().filter(|l| l.contains(door::DOOR)).count();
    let end = Instant::now() + Duration::from_secs(LONG);
    while asked() < 3 {
        assert!(Instant::now() < end, "{}: asked only {} times", phone.serial, asked());
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(phone.did(), "");
    phone.body().loan = false;
    until(phone, "start", |did| did == "start");
}

#[test]
#[ignore = "a minute long, and it starts the adb that comes with the app"]
fn the_click_from_end_to_end() {
    let tries = || Body { app: true, on: true, linux: Some(100), desktop: true, loan: true, ..Default::default() };
    let phones = vec![
        Played::new("PLAYEDNEW1", Body { asks: true, pace: 5, ..Default::default() }),
        Played::new("PLAYEDCABLE1", Body { linux: Some(100), goes_at: Some(("install", Duration::from_secs(3))), ..Default::default() }),
        Played::new("PLAYEDFULL1", Body { full: true, pace: 25, ..Default::default() }),
        Played::new("PLAYEDOTHER1", Body { old_app: true, other_linux: true, ..Default::default() }),
        Played::new("PLAYEDSTOP1", Body { goes_at: Some(("whitelist +", AN_HOUR)), ..Default::default() }),
        Played::new("PLAYEDTHIEF1", Body { thief: true, linux: Some(100), ..Default::default() }),
        Played::new("PLAYEDNEWER1", Body { old_app: true, newer: true, linux: Some(100), ..Default::default() }),
        Played::new("PLAYEDTRIES1", tries()),
        Played::new("192.168.7.7:41234", tries()),
        Played::new("PLAYEDQUIT1", Body::default()),
    ];

    // adb is pointed at the port below before the first call. By an address in
    // numbers it takes the server for another computer's, and never starts one here.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::env::set_var("ADB_SERVER_SOCKET", format!("tcp:127.0.0.1:{port}"));
    std::env::set_var("ANDROID_ADB_SERVER_PORT", port.to_string());
    std::env::set_var("OADX_ONLY_PHONES", phones.iter().map(|p| p.serial).collect::<Vec<_>>().join(","));

    let bare = Bare::new();
    let app = bare.app.handle();
    let apk = adb::bin_dir(app).unwrap().join("openandroiddex-launcher.apk");
    THIS_BUILDS_APP.set(adb::bundled_apk_sha256(&apk).expect("the phone app beside adb")).unwrap();
    let version = adb::adb_version(app.clone()).unwrap();
    let version = version.lines().next().and_then(|l| l.rsplit('.').next()).and_then(|v| v.trim().parse().ok()).expect("adb's version");
    let server: &'static Server = Box::leak(Box::new(Server { phones, version, asked: AtomicU64::new(0) }));
    thread::spawn(move || {
        for s in listener.incoming().flatten() {
            thread::spawn(move || server.serve(s));
        }
    });

    start(app);
    let plays: [fn(Card, &Played); 9] = [
        a_new_phone,
        a_cable_that_will_not_stay_in,
        a_full_phone,
        a_phone_with_another_linux,
        a_change_of_mind,
        a_thief_at_the_door,
        a_newer_app,
        a_phone_that_tries_itself,
        one_that_tries_itself_over_wifi,
    ];
    let failed: Vec<String> = thread::scope(|scope| {
        let plays: Vec<_> = plays
            .into_iter()
            .zip(&server.phones)
            .map(|(play, phone)| {
                let card = Card::new(app, phone.serial, Duration::from_millis(400));
                (phone, scope.spawn(move || play(card, phone)))
            })
            .collect();
        let failed = plays.into_iter().filter_map(|(phone, play)| play.join().is_err().then_some(phone));
        failed.map(|phone| format!("{}, done: {}", phone.serial, phone.did())).collect()
    });

    // This app is quit in the middle of a click, before the phone was told anything: what our app
    // there was given has gone back by the time `stop` is through.
    let quit = server.phones.last().unwrap();
    phonelink_on(app.clone(), quit.serial.into(), false, false, false);
    let end = Instant::now() + Duration::from_secs(LONG);
    while !quit.did().ends_with("battery") && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
    stop();
    let at_the_end = quit.did();
    // Every adb that is still at something has its server until it is done.
    loop {
        let before = server.asked.load(Ordering::SeqCst);
        thread::sleep(Duration::from_secs(3));
        if server.asked.load(Ordering::SeqCst) == before {
            break;
        }
    }
    assert!(failed.is_empty(), "failed, see above: {failed:?}");
    let with = |word: &str| -> Vec<&str> { server.phones.iter().filter(|p| p.did().contains(word)).map(|p| p.serial).collect() };
    assert!(with("too-early").is_empty(), "the phone still needed what was taken from it: {:?}", with("too-early"));
    assert!(with("not-on-file").is_empty(), "given, and written down nowhere: {:?}", with("not-on-file"));
    assert_eq!(at_the_end, "install secure notify battery marks-back secure-back battery-back");
}

#[test]
#[ignore = "it needs a phone, and changes it"]
fn a_real_phone() {
    let serial = std::env::var("OADX_PLAY_ON").expect("OADX_PLAY_ON is to name the phone");
    let what = std::env::var("OADX_PLAY").unwrap_or("on open".into());
    // Whatever else is attached is left alone.
    std::env::set_var("OADX_ONLY_PHONES", &serial);
    let bare = Bare::new();
    let app = bare.app.handle();
    start(app);
    let mut card = Card::new(app, &serial, Duration::from_secs(1));
    card.until("answer", LONG, |v| v.stage != Stage::Looking);
    for what in what.split_whitespace() {
        println!("{} -- {what}", clock());
        match what.split_once('=').unwrap_or((what, "")) {
            ("on", _) => {
                card.click();
                let end = card.until("end", 3600, |v| !matches!(v.stage, Stage::Off | Stage::Working | Stage::Away));
                println!("{} {end:?}", clock());
            }
            ("off", _) => {
                phonelink_off(app.clone(), crate::send::phone_of(app, &serial).0);
                card.until("end", 120, |v| v.stage == Stage::Off);
            }
            ("open", _) => {
                let phone = crate::send::phone_of(app, &serial).0;
                let opened = messages_in_front(&OverAdb::quietly(app, &phone));
                println!("{} {opened:?}", clock());
            }
            ("watch", seconds) => {
                let end = Instant::now() + Duration::from_secs(seconds.parse().expect("watch=<seconds>"));
                while Instant::now() < end {
                    card.look();
                    thread::sleep(card.pause);
                }
            }
            _ => panic!("{what}: on, open, off or watch=<seconds>"),
        }
    }
    stop();
}
