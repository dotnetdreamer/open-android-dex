//! Every program on this computer online through the phone.
//!
//! The tab's own way points Windows' proxy setting at the relay, and a
//! program that does not follow that setting goes out by this computer's own
//! network: with its own address, past the phone and past the phone's VPN.
//! With "Every program" on, every program's traffic goes to the phone, and
//! the phone's half of the app sends it through the same relay.
//!
//! No administrator's approval is asked for, and nothing is installed. Windows
//! lets no program add a network adapter or a route without one (an adapter
//! of this computer's own was built first and thrown out for that), so the
//! adapter is the phone's: its USB tethering, which Windows makes an adapter
//! of by itself and prefers to Wi-Fi. What Android's tethering would do with
//! this computer's packets (send them out the plain way, past the phone's
//! VPN, as shared traffic) is taken over by the phone's tap
//! (openandroiddex-wmd, NetTap): the packets come to this computer over adb,
//! are made into connections again (openandroiddex-tun) and handed to the
//! relay. This file is the app's end of that:
//!
//! - **The session through the app comes first.** The tap is brought up for a
//!   session that is on with the phone there to carry, and taken down when
//!   the session waits for the phone or ends
//! - **The phone's USB port is switched by the app and switched back.** The
//!   port is set to sharing before the session's relay starts (on some phones
//!   the switch restarts the phone's adb service, and everything adb started
//!   with it), and set back to what it was when the session ends. A port the
//!   person had set to sharing themselves is left sharing
//! - **Never the plain way.** While the port shares and the tap is not up,
//!   Android sends this computer's traffic out as plain tethering. So the
//!   port goes back as soon as the tap is taken down, and the tap itself sets
//!   the port back when the app goes away without a word. With the phone's
//!   VPN on, the start keeps the phone's Wi-Fi and mobile data off from
//!   before the sharing comes up until the sharing is on the tap
//!   ([`protected_start`]); with the VPN off, the quiet start leaves the
//!   sharing the plain way for a few seconds on a phone whose adb service
//!   restarts at the switch (no VPN to go around then)
//! - **What does not work is said, and the session goes on** for the programs
//!   that follow the proxy setting
//!
//! What a session calls for is worked out by the tab (`mod.rs`, `every_wants`)
//! and handed to [`reconcile`] a few times a second.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::adapters::{self, Adapter, Own, PhoneSays};

/// What the session calls for now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub session: u64,
    /// The relay's port on this computer.
    pub relay_port: u16,
    /// The phone is there to carry: every program's traffic is to go through it.
    pub carry: bool,
    /// The session's phone, as adb names it.
    pub serial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Every {
    /// This computer can do this at all.
    pub supported: bool,
    /// - "off": nothing is set up
    /// - "starting": `why` says what is being done
    /// - "on": the phone hands this computer's traffic to the app
    /// - "failed": `why` says what did not work. The session goes on for the
    ///   programs that follow the proxy setting
    pub state: &'static str,
    pub why: Option<String>,
    /// "on": Windows sends a new connection out by the phone's network first.
    /// False: another network comes first here, and a program that does not
    /// follow the proxy setting leaves by that one.
    pub first: bool,
    /// The network Windows prefers instead, as Windows names it ("Ethernet 2").
    pub other: Option<String>,
    /// Turning this phone on to the app's way needs its own networks off and
    /// on for a few seconds (Android 16 and later). The page warns before the start.
    pub blips: bool,
    /// Connections handed to the relay this way, and the ones the relay did not take.
    pub carried: u64,
    pub refused: u64,
    /// A phone an earlier run of the app left in airplane mode, whose airplane
    /// mode is not turned off yet ([`recover_airplane`]): the page says why.
    pub recovery: Option<RecoveryNote>,
}

impl Every {
    fn of(state: &'static str) -> Every {
        Every { supported: true, state, why: None, first: false, other: None, blips: false, carried: 0, refused: 0, recovery: None }
    }
}

/// A phone's airplane mode (or Wi-Fi) left off by an earlier run of the app
/// and not given back yet, and why ([`recover_airplane`]):
/// - "usb": the phone's USB port still shares, so the phone's own networks
///   would carry the sharing around the phone's VPN
/// - "unread": the phone did not say what its note, its USB port, its
///   airplane mode or its Wi-Fi is
/// - "note": a note there the phone did not read out
/// - "owner": the note is not shown to be this phone's
/// - "refused": the phone did not give the radio back when asked
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryNote {
    pub serial: String,
    /// The phone as the page names it.
    pub name: String,
    pub why: &'static str,
    /// "airplane": airplane mode is still on; "wifi": Wi-Fi is still off.
    pub radio: &'static str,
}

/// The phone's own note that the app has turned airplane mode on, kept on the
/// phone from before airplane mode goes on until airplane mode reads back as
/// off: what a later run of the app turns airplane mode off by, where this run
/// ended in the middle ([`recover_airplane`]). NetTap writes and removes the
/// same file.
pub const AIRPLANE_NOTE: &str = "/data/local/tmp/oadx-airplane";

/// The phone's own note that the phone's tap turned the phone's Wi-Fi off
/// (NetTap's `WIFI_NOTE`): with its network gone and the USB interface still
/// shared, on a phone that keeps Wi-Fi on in airplane mode. Never written by
/// the app; given back by the app's next run as the airplane note is
/// ([`recover_airplane`]).
pub const WIFI_NOTE: &str = "/data/local/tmp/oadx-wifi";

/// The file every change of a note is made with locked (`flock`), the app's
/// scripts and NetTap's alike: a removal by line never takes a note written
/// in between, and a write never lands in the middle of a removal.
pub const NOTE_LOCK: &str = "/data/local/tmp/oadx-airplane.lock";

/// `body` for the phone's shell, run with the notes' lock held
/// ([`NOTE_LOCK`]); where the lock is not had within 5 s nothing is done and
/// the shell says `oadx-no-lock`.
fn locked_script(body: &str) -> String {
    format!("{{ timeout 5 flock -x 9 || {{ echo oadx-no-lock; exit 3; }}; {body}; }} 9>>{NOTE_LOCK}")
}

/// The note's line: the phone as the app named it, who turned airplane mode
/// on ("app", or "tap" where the phone's tap did on its own), and which run
/// of the app.
pub fn note_line(serial: &str, by: &str, run: &str) -> String {
    format!("{AIRPLANE_HEAD} serial={serial} by={by} run={run}")
}

/// The first word of an airplane note's line, and of a Wi-Fi note's.
const AIRPLANE_HEAD: &str = "oadx-airplane";
const WIFI_HEAD: &str = "oadx-wifi";

/// The phone's note on airplane mode (or on Wi-Fi), read ([`note_line`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub serial: String,
    pub by: String,
    pub run: String,
}

/// The airplane note in what the phone printed; None where no whole note is there.
pub fn note_in(text: &str) -> Option<Note> {
    note_of(text, AIRPLANE_HEAD)
}

/// The note whose line begins with `head` in what the phone printed.
fn note_of(text: &str, head: &str) -> Option<Note> {
    let line = line_of(text, head)?;
    let (mut serial, mut by, mut run) = (None, None, None);
    for word in line.split_whitespace().skip(1) {
        match word.split_once('=') {
            Some(("serial", v)) if !v.is_empty() => serial = Some(v),
            Some(("by", v)) if !v.is_empty() => by = Some(v),
            Some(("run", v)) if !v.is_empty() => run = Some(v),
            _ => {}
        }
    }
    Some(Note { serial: serial?.to_string(), by: by?.to_string(), run: run?.to_string() })
}

/// The note's own line in what the phone printed, anything else printed
/// with it left out: the line a removal of the note asks for by.
fn the_note_line(text: &str) -> Option<&str> {
    line_of(text, AIRPLANE_HEAD)
}

/// The first line beginning with `head` and a space.
fn line_of<'a>(text: &'a str, head: &str) -> Option<&'a str> {
    text.lines().map(str::trim).find(|l| l.strip_prefix(head).is_some_and(|rest| rest.starts_with(' ')))
}

/// The phone's answer for a note there and not read out ([`Gear::airplane_note`]).
pub const NOTE_NOT_READ_OUT: &str = "the phone has a note it did not read out";

/// A note of this run's, its line one of a kind (the start's own number in
/// it): a note removed by its line is never a later start's of the same run.
fn own_note_line(serial: &str) -> String {
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    format!("{} start={}", note_line(serial, "app", this_run()), WRITTEN.fetch_add(1, AtomicOrdering::SeqCst) + 1)
}

/// What the phone answered when asked for its note (the real gear's
/// question prints a word of its own after the note: none, unreadable, read):
/// Ok(None) for no note, Ok(Some) for the note's text, Err for a note there
/// and not read, or no whole answer at all. A note there and not read is
/// never taken for no note.
pub fn note_answer_in(out: &str) -> Result<Option<String>, String> {
    if out.contains("oadx-note-unreadable") {
        return Err(NOTE_NOT_READ_OUT.into());
    }
    if let Some((note, _)) = out.split_once("oadx-note-read") {
        return Ok(Some(note.trim().to_string()));
    }
    if out.contains("oadx-note-absent") {
        return Ok(None);
    }
    Err("no answer".into())
}

/// The phone's shell removing the note `line` from the file `note`: only
/// where the file has that line whole (another note in its place is left),
/// then a word of its own: gone (no note `line` there now, read so), kept
/// (still there), unreadable (a file there and not read). All of it with the
/// notes' lock held ([`NOTE_LOCK`]): NetTap's own writes of a note take the
/// same lock, so a note written between the shell's read of the note and its
/// removal is never the one removed. The shell's own words and toybox's
/// `flock` and `timeout`, which every phone with a tap has (Android 11 on).
/// None for a line the shell cannot take as it is.
pub fn clear_note_script(note: &str, line: &str) -> Option<String> {
    if line.is_empty() || line.contains(['\'', '\n', '\r']) {
        return None;
    }
    Some(locked_script(&format!(
        "n={note}; has() {{ f=; while IFS= read -r l || [ -n \"$l\" ]; do [ \"$l\" = '{line}' ] && f=1; done < $n; [ -n \"$f\" ]; }}; \
         if [ -e $n ] && [ -r $n ] && has; then rm -f $n; fi; \
         if [ ! -e $n ]; then echo oadx-note-gone; elif [ ! -r $n ]; then echo oadx-note-unreadable; elif has; then echo oadx-note-kept; else echo oadx-note-gone; fi"
    )))
}

/// The phone's shell writing the note `line` to the file `note` whole (a new
/// file put in the note's place, so a read never finds half a note), with the
/// notes' lock held, then printing the note as it reads now. None for a line
/// the shell cannot take as it is.
pub fn write_note_script(note: &str, line: &str) -> Option<String> {
    if line.is_empty() || line.contains(['\'', '\n', '\r']) {
        return None;
    }
    Some(locked_script(&format!("n={note}; echo '{line}' > $n.w && mv -f $n.w $n && cat $n")))
}

/// Whether the phone's Wi-Fi is on, by the words the phone prints: "Wifi is
/// enabled" (`cmd wifi status`) or "Wi-Fi is disabled" (`dumpsys wifi`).
/// None for neither.
pub fn wifi_word(out: &str) -> Option<bool> {
    let lower = out.to_ascii_lowercase();
    let at = ["wifi is ", "wi-fi is "].iter().filter_map(|w| lower.find(w).map(|i| i + w.len())).min()?;
    let rest = &lower[at..];
    if rest.starts_with("enabled") {
        Some(true)
    } else if rest.starts_with("disabled") {
        Some(false)
    } else {
        None
    }
}

/// The shell's word after [`clear_note_script`]: true for gone, and only then.
pub fn note_cleared_in(out: &str) -> bool {
    out.contains("oadx-note-gone") && !out.contains("oadx-note-kept") && !out.contains("oadx-note-unreadable")
}

/// One change of the phones' radios or USB ports at a time, as a whole: a
/// protected start from its note to its end, the quiet switch, the recovery
/// of an earlier run's airplane mode from its read of the note to the note
/// gone, the Android 16 blink, the look's second ask to remove a note, and
/// the tab's own USB tethering button. Without it a recovery could read an
/// earlier run's note, a new start then turn airplane mode on and see the
/// networks down, and the recovery then turn airplane mode off and remove
/// the new start's note, with the new start about to switch the port.
///
/// One turn for all phones together, not one per phone: adb names a phone
/// reached by cable and by Wi-Fi debugging twice, and which names are one
/// phone is not known without asking each phone, so a turn per name could
/// let a start by the cable and a recovery by Wi-Fi of the same phone run at
/// once. Two phones changed at the same moment wait for each other, a few
/// seconds at most. Taken before [`one_port_change`] and the state's lock,
/// never while either is held (the set back's own look at airplane mode, and
/// the look's second ask to remove a note, only try it).
pub fn phones_turn() -> Turn {
    PHONES_TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

static PHONES_TURN: Mutex<()> = Mutex::new(());

/// The phones' turn held ([`phones_turn`]).
pub type Turn = MutexGuard<'static, ()>;

/// The phones' turn where nobody has it now; None where somebody does.
fn try_phones_turn() -> Option<Turn> {
    match PHONES_TURN.try_lock() {
        Ok(turn) => Some(turn),
        Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// This run of the app, as the phone's note names it: a note with another
/// run's name is a leftover of an earlier run.
pub fn this_run() -> &'static str {
    static RUN: OnceLock<String> = OnceLock::new();
    RUN.get_or_init(|| {
        let mut b = [0u8; 8];
        crate::wireless::fill_random(&mut b);
        b.iter().map(|x| format!("{x:02x}")).collect()
    })
}

/// This computer's network adapter of the phone's USB tethering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    pub index: u32,
    pub name: String,
    pub ipv4: Ipv4Addr,
    pub gateway: Ipv4Addr,
}

/// The phone's networks, as the phone's part answers (NetTap `--networks`,
/// or the tap's `V`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Nets {
    /// The relay's own connections go through a VPN: the phone's default
    /// network is one (NetRelay asks the same way for the page).
    pub vpn: bool,
    /// The phone's default network has the internet, as Android checked.
    pub validated: bool,
    /// The networks with the internet that are no VPN and no test network
    /// ("wifi", "cellular"): what tethering could share by the plain way.
    /// Listed from the moment Android has one, still connecting too.
    pub plain: Vec<String>,
    /// The plain ones Android has checked for the internet (validated): back
    /// and working. On the Redmi 9A (2026-11-27) Wi-Fi was in `plain` 2 s
    /// after airplane mode went off, and the session's first connection still
    /// found no route. Empty from a phone part with no word on this.
    pub ready: Vec<String>,
}

/// A phone's answer to `--networks` or `V`: the line that begins "OK vpn=",
/// wherever it is in what the phone printed (MIUI prints a warning of its own
/// before it). None for no such line: the phone did not say.
pub fn nets_in(said: &str) -> Option<Nets> {
    let line = said.lines().map(str::trim).find(|l| l.starts_with("OK vpn="))?;
    let mut nets = Nets::default();
    let kinds = |v: &str| -> Vec<String> {
        if v == "-" {
            Vec::new()
        } else {
            v.split(',').filter(|t| !t.is_empty()).map(str::to_string).collect()
        }
    };
    for word in line.split_whitespace().skip(1) {
        match word.split_once('=') {
            Some(("vpn", v)) => nets.vpn = v == "1",
            Some(("validated", v)) => nets.validated = v == "1",
            Some(("plain", v)) => nets.plain = kinds(v),
            Some(("ready", v)) => nets.ready = kinds(v),
            _ => {}
        }
    }
    Some(nets)
}

/// The phone's networks are back after the start's airplane mode, as they
/// were before it (`was`): the VPN covering the relay again, and under it a
/// network Android has checked for the internet, where one was checked before
/// the start. Where none was (a network whose check never passes, or a phone
/// part with no word on it), a network at all.
fn back_as_before(now: &Nets, was: &Nets) -> bool {
    now.vpn && if was.ready.is_empty() { !now.plain.is_empty() } else { !now.ready.is_empty() }
}

/// Android's tethering, by its own record (`dumpsys tethering`): what it
/// shares by now, and each upstream it has found, with the phone's time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Upstreams {
    /// The interfaces it shares by now; none while it shares by nothing.
    pub current: Vec<String>,
    /// Each upstream found, in order: the phone's local time to the
    /// millisecond ("2026-11-27T16:53:15.603"), and the interfaces.
    pub found: Vec<(String, Vec<String>)>,
}

impl Upstreams {
    /// The upstreams found from `since` on (the phone's time, as `found` writes it).
    pub fn found_since<'a>(&'a self, since: &'a str) -> impl Iterator<Item = &'a (String, Vec<String>)> + 'a {
        self.found.iter().filter(move |(at, _)| at.as_str() >= since)
    }
}

/// `dumpsys tethering`'s lines "Current upstream interface(s): [testtun13]"
/// and "2026-11-27T16:29:43.874 - Found upstream interface(s): [testtun13]"
/// (Android 11; Android 16 writes the time to the microsecond, and may name
/// two interfaces: "[seth_lte0,v4-seth_lte0]"). None for an answer with no
/// current upstream line in it: the phone did not say.
pub fn upstreams_in(dump: &str) -> Option<Upstreams> {
    let interfaces = |text: &str| -> Vec<String> {
        let text = text.trim();
        let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else { return Vec::new() };
        inner.split(',').map(str::trim).filter(|i| !i.is_empty()).map(str::to_string).collect()
    };
    let mut up = Upstreams::default();
    let mut said = false;
    for line in dump.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Current upstream interface(s):") {
            said = true;
            up.current = interfaces(rest);
        } else if let Some((at, rest)) = line.split_once(" - Found upstream interface(s):") {
            let at: String = at.trim().chars().take(23).collect();
            if at.len() == 23 && at.as_bytes()[10] == b'T' {
                up.found.push((at, interfaces(rest)));
            }
        }
    }
    said.then_some(up)
}

/// An interface of the tap's own test network ("testtun13"): the one
/// upstream that keeps the phone's sharing off the plain way.
pub fn the_taps(interface: &str) -> bool {
    interface.starts_with("testtun")
}

/// The engine at work on one link to the phone's tap.
pub trait Carry: Send {
    /// The link has ended by itself.
    fn ended(&self) -> bool;
    /// Connections carried through the relay, and the ones the relay did not take.
    fn counts(&self) -> (u64, u64);
    fn stop(&mut self);
}

/// The phone and this computer, as "Every program" needs them: the real ones
/// (adb, Windows), or a test's.
pub trait Gear: Send + Sync + 'static {
    /// What the phone's USB port is set to ("mtp,adb", "rndis,adb").
    fn usb_state(&self, serial: &str) -> Result<String, String>;
    /// Sets the phone's USB port: "rndis" for sharing, or what the port had before.
    fn set_usb(&self, serial: &str, functions: &str) -> Result<(), String>;
    /// The phone answers over adb.
    fn phone_there(&self, serial: &str) -> bool;
    /// This computer's network adapters as Windows has them, each USB
    /// tethering one with the serial number of the phone its device is part
    /// of. Which one is the phone's is worked out from this and the phone's
    /// own word ([`adapters::own_usb_tether`]), never by the gear.
    fn adapters(&self) -> Vec<Adapter>;
    /// The phone's own word on its networks: the addresses it holds and the
    /// computers next to it (`adapters::ask`; the phone first tries `all`'s
    /// USB tethering addresses). None when the phone did not answer.
    fn phone_says(&self, serial: &str, all: &[Adapter]) -> Option<PhoneSays>;
    /// The tap runs on the phone, its test network up.
    fn tap_alive(&self, serial: &str) -> bool;
    /// Asks the tap something, so the tap knows this computer is there: a tap
    /// with no word from the computer for 20 s while no link is made takes
    /// itself for left behind, ends, and sets the USB port back (NetTap's
    /// `ALONE_MS`). False where no tap answered.
    fn tap_touch(&self, serial: &str) -> bool;
    fn tap_start(&self, serial: &str) -> Result<(), String>;
    /// The tap's test network, brought up before the port is switched.
    fn tap_net(&self, serial: &str) -> Result<(), String>;
    /// What the tap sets the USB port back to when the app goes away without a word.
    fn tap_keep(&self, serial: &str, back: Option<&str>);
    /// The packet link to the tap, with the engine at work on it. `restart`:
    /// the tap is to start the phone's sharing again, so Android picks the
    /// tap's network.
    fn tap_link(&self, serial: &str, restart: bool, relay_port: u16) -> Result<Box<dyn Carry>, String>;
    fn tap_stop(&self, serial: &str);
    /// A name asked at the phone through the adapter is answered by the
    /// engine: the phone hands this computer's traffic to the app.
    fn carried_through(&self, adapter: &Shared) -> bool;
    /// Turns the phone's own networks off and on for a moment (airplane mode).
    /// Android picks a tethering upstream again when its network changes, and
    /// with only the app's test network left while the phone's own are off it
    /// picks that one, and keeps it when the phone's networks return. This is
    /// the one way to move the upstream on Android 16 and later, where the
    /// quiet restart of the sharing is a no-op. The phone is offline for a few
    /// seconds, and a VPN on the phone reconnects.
    fn airplane_blip(&self, serial: &str) -> Result<(), String>;
    /// The phone's Android version, to choose the way the upstream is moved.
    fn android_sdk(&self, serial: &str) -> Option<u32>;
    /// The phone's networks now ([`Nets`]): asked of the tap while one runs,
    /// else of the phone's part started for the one question. None when the
    /// phone did not say.
    fn networks(&self, serial: &str) -> Option<Nets>;
    /// Airplane mode on or off (`cmd connectivity airplane-mode`). Ok only
    /// once the phone says it is so.
    fn set_airplane(&self, serial: &str, on: bool) -> Result<(), String>;
    /// Whether airplane mode is on, as the phone says. None when it did not say.
    fn airplane(&self, serial: &str) -> Option<bool>;
    /// Android's own record of the sharing's upstream ([`Upstreams`]).
    fn upstreams(&self, serial: &str) -> Option<Upstreams>;
    /// The phone's local time as its upstream record writes it ("2026-11-27T16:53:15.603").
    fn phone_time(&self, serial: &str) -> Option<String>;
    /// Tells the tap that airplane mode is on for the start, the start's note
    /// on the phone being `Some(line)` (the tap turns that airplane mode off if
    /// the app goes away, once the port shares no more and while the note is
    /// still that line), or (None) that airplane mode is the app's own to turn off.
    fn tap_airplane(&self, serial: &str, note: Option<&str>);
    /// Writes the phone's note on airplane mode ([`AIRPLANE_NOTE`], `line`),
    /// and reads the note back: Ok only once the phone has the note.
    fn note_airplane(&self, serial: &str, line: &str) -> Result<(), String>;
    /// The phone's note on airplane mode: Ok(None) where the phone has none,
    /// Err where the phone did not say, or has a note it did not read out.
    fn airplane_note(&self, serial: &str) -> Result<Option<String>, String>;
    /// Removes the note, only where the note is still `line` (another note
    /// in its place is left): true once the phone reads no note `line`.
    fn clear_airplane_note(&self, serial: &str, line: &str) -> bool;
    /// The tap's note that it turned Wi-Fi off ([`WIFI_NOTE`]), as
    /// [`Gear::airplane_note`] reads the airplane note.
    fn wifi_note(&self, serial: &str) -> Result<Option<String>, String>;
    /// Removes the Wi-Fi note by its line, as [`Gear::clear_airplane_note`].
    fn clear_wifi_note(&self, serial: &str, line: &str) -> bool;
    /// Wi-Fi on or off. Ok only once the phone says it is so.
    fn set_wifi(&self, serial: &str, on: bool) -> Result<(), String>;
    /// Whether Wi-Fi is on, as the phone says. None when it did not say.
    fn wifi(&self, serial: &str) -> Option<bool>;
    /// The phone's own serial number (`ro.serialno`): whether a note is this phone's.
    fn serial_number(&self, serial: &str) -> Option<String>;
    /// The network Windows sends a new connection out by first: its index and name.
    fn first_choice(&self) -> Option<(u32, String)>;
    /// Windows forgets the names it has looked up: the engine's answers among them.
    fn forget_names(&self);
}

/// Android 16 (the "Baklava" release): the quiet restart of the sharing stops
/// working here, and the upstream is moved with [`Gear::airplane_blip`] instead.
const FIRST_NO_QUIET_RESTART: u32 = 36;

const fn ms(real: u64, test: u64) -> Duration {
    Duration::from_millis(if cfg!(test) { test } else { real })
}

/// The phone is back on adb within this of its USB port changing.
const PHONE_BACK: Duration = ms(25_000, 400);
/// The session is on again within this, where the port's change took the session's own link with it.
const SESSION_BACK: Duration = ms(45_000, 400);
/// Windows has the adapter up, with an address, within this.
const ADAPTER_UP: Duration = ms(25_000, 400);
/// The phone hands this computer's traffic over within this of being asked to.
const PASSED: Duration = ms(10_000, 200);
const POLL: Duration = ms(300, 5);
/// How often Windows' first choice of network is looked at while on.
const LOOK_AGAIN: Duration = ms(3_000, 30);
/// A link that ends by itself is made again this many times for a session.
const TRIES: u32 = 3;
/// A USB port that could not be set back is tried again after this, not at every look.
const TRY_AGAIN: Duration = ms(5_000, 200);
/// Airplane mode on, and the phone's Wi-Fi and mobile data gone, within this.
const NETWORKS_OFF: Duration = ms(10_000, 300);
/// The sharing on the tap's network, once the tap's network is up, within this.
const PICKED: Duration = ms(15_000, 300);
/// The phone's VPN back, with a network under it, once airplane mode is off, within this.
const VPN_BACK: Duration = ms(30_000, 300);
/// What the page's question before a start is kept for ([`start_for`]): it asks often.
const START_KEPT: Duration = ms(8_000, 0);
/// While a session's start goes on with the phone's tap up and no link to it
/// yet, the tap is asked something this often ([`keep_tap`]): a tap with no
/// word from this computer for 20 s takes itself for left behind, ends, and
/// sets the USB port back (NetTap's `ALONE_MS`).
const KEEP_TAP: Duration = ms(5_000, 20);
/// And for no longer than this: past it, the tap's own wait takes over.
const KEEP_TAP_FOR: Duration = ms(180_000, 3_000);

pub const NOT_CABLE: &str = "Every program needs the phone on a USB cable";
pub const PHONE_SILENT: &str = "No answer came from the phone after the USB port was switched to sharing";
pub const NO_ADAPTER: &str = "Windows did not bring up the network of the phone's USB cable";
/// A network over a USB cable is up, and nothing shows it to be this phone's:
/// every program's traffic is never sent into another phone's network.
pub const NOT_OWN: &str = "The network of the USB cable could not be shown to be this phone's. Another phone may be sharing a connection with this computer too";
pub const NOT_PASSED: &str = "This phone's Android did not hand the traffic of the USB cable to the app";
pub const LINK_ENDED: &str = "The link to the phone for every program kept ending";
/// The start's choice needs the phone's word on its VPN, and none came.
pub const NO_VPN_WORD: &str = "No answer came from the phone on whether the phone's VPN is on";
pub const VPN_NOT_BACK: &str = "The phone's VPN did not come back after the phone's Wi-Fi and mobile data were off";
pub const NOT_ON_THE_TAP: &str = "The phone's sharing did not take the app's network while the phone's Wi-Fi and mobile data were off";
pub const NO_RECORD: &str = "The phone did not show what the sharing goes out by, so the start could not be shown safe for the phone's VPN";
/// The phone's USB port shared before the start, with the phone's VPN on:
/// the sharing went by whatever Android picked meanwhile, maybe around the
/// VPN, and nothing here can show otherwise. Nothing is changed on the phone.
pub const SHARING_BEFORE: &str = "The phone's USB port was sharing before the start, so the sharing may have gone around the phone's VPN. Turn off USB tethering on the phone, then try again";
/// The phone did not keep the note a later run of the app would turn airplane
/// mode off by: airplane mode is not turned on without it.
pub const NOTE_NOT_KEPT: &str = "The phone did not keep the app's note on airplane mode, so the start could not be made safe for the phone's VPN";
/// The phone has a note on airplane mode it did not read out, with airplane
/// mode on or not said: whose the airplane mode is cannot be told, and the
/// start leaves the radios alone. With airplane mode turned off by the
/// person, the next start goes on (airplane mode read as off is nobody's).
pub const NOTE_UNREAD: &str = "The phone did not show whose airplane mode is on, so the app leaves airplane mode alone. Turn off airplane mode on the phone, then try again";
/// The Android 16 blink with airplane mode on already: the blink would end
/// with airplane mode off, the person's airplane mode turned off.
pub const BLINK_OVER_AIRPLANE: &str = "The phone is in airplane mode, so the app leaves airplane mode alone. Turn off airplane mode on the phone, then try again";
/// Airplane mode not saying whether it is on, with no note of the app's
/// naming it: an airplane mode on (the person's) would be taken over, and
/// turned off at the end. The protected start and the Android 16 blink
/// leave airplane mode alone then.
pub const AIRPLANE_UNREAD: &str = "The phone did not say whether airplane mode is on, so the app leaves airplane mode alone. Try again in a moment";
/// How often a phone's pending recovery of airplane mode is looked at again.
const RECOVERY_AGAIN: Duration = ms(10_000, 30);
const CANCELLED: &str = "cancelled";

/// The phone's USB port, switched to sharing by the app: what the port had
/// before. Kept until the port reads as set back.
struct Switched {
    serial: String,
    before: String,
    /// A set back that did not take is tried again from this moment on.
    next_try: Option<Instant>,
}

struct Up {
    session: u64,
    serial: String,
    carry: Box<dyn Carry>,
    adapter: Shared,
    first: bool,
    other: Option<String>,
    looked: Instant,
}

enum Run {
    Off,
    Starting { number: u64, session: u64, step: String },
    Up(Up),
    Failed { session: u64, why: String },
}

struct State {
    run: Run,
    /// Counts the starts: one that finds another number in place was called off.
    number: u64,
    enabled: bool,
    want: Option<Want>,
    switched: Option<Switched>,
    /// The session whose link ended by itself, and how many times.
    ended: (u64, u32),
    /// A session whose USB port was switched to sharing before its relay is up
    /// ([`before_start`]). The port is switched before the relay so a phone
    /// that restarts its adb service at the switch does so before the session
    /// has a relay running on it. Until the relay is up the session calls for
    /// nothing yet (no proxy to carry to), so this marks the switched port as
    /// the starting session's, and keeps the look from setting the port back
    /// as a leftover.
    pending: Option<u64>,
    /// The phone of the last start needs its networks off and on to come on
    /// (its VPN on, or Android 16 and later).
    blips: bool,
    /// A session whose start could not be shown safe for the phone's VPN
    /// ([`before_start`]), and why: Every program stays off for it until the
    /// person asks again ([`again`]).
    refused: Option<(u64, String)>,
    /// A session whose start had the phone's networks off: the sharing is on
    /// the tap's network already, and nothing more is to blink.
    protected: Option<u64>,
    /// The newest session that has ended ([`rest`]; sessions are numbered up):
    /// a start that comes for it after its end (a Stop pressed in the moment
    /// before the start took the port) switches nothing.
    rested: u64,
    /// The phone whose airplane mode a called-off start left on, its USB port
    /// still sharing with nothing shown to hold the sharing on the tap's
    /// network ([`protected_start`]): with the phone's networks back, Android
    /// would share by them, around the VPN. Airplane mode goes off once the
    /// port reads as set back ([`port_back`]), never before; with the time of
    /// the next try where the phone did not turn it off at once, and the line
    /// of the note the start wrote.
    airplane_left: Option<(String, Option<Instant>, String)>,
    /// A note of this run's whose airplane mode read back as off, and that the
    /// phone did not remove when asked: asked again by the look, by its line,
    /// so the note does not outlive the app's airplane mode ([`clear_note`]).
    note_left: Option<(String, String, Instant)>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            Mutex::new(State {
                run: Run::Off,
                number: 0,
                enabled: false,
                want: None,
                switched: None,
                ended: (0, 0),
                pending: None,
                blips: false,
                refused: None,
                protected: None,
                rested: 0,
                airplane_left: None,
                note_left: None,
            })
        })
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn gear_cell() -> &'static Mutex<Option<Arc<dyn Gear>>> {
    static GEAR: OnceLock<Mutex<Option<Arc<dyn Gear>>>> = OnceLock::new();
    GEAR.get_or_init(|| Mutex::new(None))
}

fn gear() -> Option<Arc<dyn Gear>> {
    gear_cell().lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// The phone and this computer to work with: the real ones at the app's
/// start, a test's own in a test.
pub fn set_gear(gear: Option<Arc<dyn Gear>>) {
    *gear_cell().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = gear;
}

static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// What to call when the page should look again.
pub fn when_changed(f: impl Fn() + Send + Sync + 'static) {
    let _ = CHANGED.set(Box::new(f));
}

fn tell_changed() {
    if let Some(f) = CHANGED.get() {
        f();
    }
}

/// The process whose word on which program a connection belongs to the relay
/// takes (proxy.rs): this one, where the engine runs.
pub fn trusted_pid() -> Option<u32> {
    Some(std::process::id())
}

/// Every program's new connections go through the phone now.
pub fn carrying() -> bool {
    matches!(&state().run, Run::Up(up) if up.first)
}

pub fn status() -> Every {
    let supported = gear().is_some();
    let s = state();
    let every = match &s.run {
        Run::Off => Every::of("off"),
        Run::Starting { step, .. } => Every { why: Some(step.clone()), ..Every::of("starting") },
        Run::Up(up) => {
            let (carried, refused) = up.carry.counts();
            Every { first: up.first, other: up.other.clone(), carried, refused, ..Every::of("on") }
        }
        Run::Failed { why, .. } => Every { why: Some(why.clone()), ..Every::of("failed") },
    };
    let blips = s.blips;
    // Never the two locks at once.
    drop(s);
    Every { supported, blips, recovery: pending_recovery(), ..every }
}

/// Where the app stands, this run, with a phone's note on airplane mode
/// ([`recover_airplane`]).
#[derive(Debug, Clone)]
enum Recovery {
    /// A look on its way.
    Looking,
    /// Nothing more to do until the phone comes back: no note, this run's own
    /// note (this run's start sees to that), or airplane mode back off and
    /// the note gone.
    Done,
    /// A note of an earlier run, its radio not given back yet: why, which
    /// radio ("airplane", "wifi"), the phone as the page names it, and when to
    /// look again.
    Pending { why: &'static str, radio: &'static str, name: String, again: Instant },
}

fn recoveries() -> MutexGuard<'static, Vec<(String, Recovery)>> {
    static RECOVERIES: Mutex<Vec<(String, Recovery)>> = Mutex::new(Vec::new());
    RECOVERIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn pending_recovery() -> Option<RecoveryNote> {
    recoveries().iter().find_map(|(serial, r)| match r {
        Recovery::Pending { why, radio, name, .. } => Some(RecoveryNote { serial: serial.clone(), name: name.clone(), why, radio }),
        _ => None,
    })
}

/// The phones adb has ready, `(serial, name)`, from each look at the device
/// list: a phone that an earlier run of the app left in airplane mode, its
/// note on the phone ([`AIRPLANE_NOTE`]) says so, gets its networks back here
/// ([`recover_one`]). Looked at once per plug-in, on a thread of its own, and
/// again every few seconds while the recovery is pending.
pub fn recover_airplane(phones: &[(String, String)]) {
    let Some(gear) = gear() else { return };
    let mut due = Vec::new();
    {
        let mut all = recoveries();
        // A phone gone from adb is looked at again when it comes back.
        all.retain(|(serial, _)| phones.iter().any(|(p, _)| p == serial));
        let now = Instant::now();
        for (serial, name) in phones {
            match all.iter_mut().find(|(s, _)| s == serial) {
                None => {
                    all.push((serial.clone(), Recovery::Looking));
                    due.push((serial.clone(), name.clone()));
                }
                Some((_, r)) => {
                    if matches!(r, Recovery::Pending { again, .. } if now >= *again) {
                        *r = Recovery::Looking;
                        due.push((serial.clone(), name.clone()));
                    }
                }
            }
        }
    }
    for (serial, name) in due {
        let gear = gear.clone();
        let spawned = thread::Builder::new().name("net-every-recover".into()).spawn(move || {
            let outcome = recover_one(&*gear, &serial);
            let was_pending = pending_recovery().is_some();
            {
                let mut all = recoveries();
                if let Some((_, r)) = all.iter_mut().find(|(s, _)| *s == serial) {
                    *r = match outcome {
                        Ok(()) => Recovery::Done,
                        Err((why, radio)) => Recovery::Pending { why, radio, name, again: Instant::now() + RECOVERY_AGAIN },
                    };
                }
            }
            if was_pending != pending_recovery().is_some() || outcome.is_err() {
                tell_changed();
            }
        });
        if let Err(e) = spawned {
            log::warn!("internet: every program: no thread to look at a phone's airplane mode ({e})");
        }
    }
}

/// One phone's notes left by an earlier run of the app: the airplane note
/// ([`recover_airplane_note`]) and the tap's Wi-Fi note
/// ([`recover_wifi_note`]), each looked at whatever the other's look found.
/// The whole look is the phones' turn ([`phones_turn`]): no start, switch or
/// blink of the app's comes between the read of a note and the note gone.
/// Err with why and the radio, for the page: airplane mode's where both are
/// held.
fn recover_one(gear: &dyn Gear, serial: &str) -> Result<(), (&'static str, &'static str)> {
    let _turn = phones_turn();
    let airplane = recover_airplane_note(gear, serial);
    let wifi = recover_wifi_note(gear, serial);
    airplane.map_err(|why| (why, "airplane")).and(wifi.map_err(|why| (why, "wifi")))
}

/// One phone's note on airplane mode left by an earlier run of the app.
/// Airplane mode is turned off only after a fresh read of the phone's USB
/// port says the port shares no more, with no change of the port between the
/// read and airplane mode off ([`one_port_change`]); the note goes only once
/// airplane mode reads back as off, and only the note read (another one in
/// its place stays). Where the note, the port or airplane mode cannot be
/// read, or the note is not shown to be this phone's, the radios are left
/// alone: Err with why, for the page. In the caller's turn.
fn recover_airplane_note(gear: &dyn Gear, serial: &str) -> Result<(), &'static str> {
    let text = match gear.airplane_note(serial) {
        // A note there and not read out: whose airplane mode is on cannot be told.
        Err(e) if e == NOTE_NOT_READ_OUT => return Err("note"),
        Err(_) => return Err("unread"),
        Ok(None) => return Ok(()),
        Ok(Some(text)) => text,
    };
    // The note's line as read, the one removed at the end and no other.
    let Some(line) = the_note_line(&text) else { return Err("owner") };
    let Some(note) = note_in(line) else { return Err("owner") };
    if note.run == this_run() {
        // This run's own: the start that wrote the note, and the look after, see to it.
        return Ok(());
    }
    if !note_is_this_phones(gear, serial, &note) {
        log::warn!("internet: every program: {serial} has a note on airplane mode for {}, not shown to be this phone's: airplane mode left alone", note.serial);
        return Err("owner");
    }
    let _one = one_port_change().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match gear.airplane(serial) {
        None => return Err("unread"),
        Some(false) => log::info!("internet: every program: {serial}'s airplane mode, left on by an earlier run of the app ({}), is off already", note.by),
        Some(true) => {
            match gear.usb_state(serial) {
                Err(_) => return Err("unread"),
                Ok(usb) if shares(&usb) => {
                    log::warn!("internet: every program: {serial} is still in airplane mode from an earlier run of the app, and the USB port still shares ('{usb}'): airplane mode left on");
                    return Err("usb");
                }
                Ok(_) => {}
            }
            if let Err(e) = gear.set_airplane(serial, false) {
                log::warn!("internet: every program: {serial}'s airplane mode, left on by an earlier run of the app, did not turn off ({e})");
                return Err("refused");
            }
            log::info!("internet: every program: {serial}'s airplane mode, left on by an earlier run of the app ({}), turned off: the USB port shares no more", note.by);
        }
    }
    if gear.clear_airplane_note(serial, line) {
        Ok(())
    } else {
        Err("unread")
    }
}

/// The phone's tap's note that it turned the phone's Wi-Fi off ([`WIFI_NOTE`]),
/// left by a tap that ended with it (on a phone whose adb service restarts
/// with the port, the tap's own set back ends the tap). As with airplane mode:
/// Wi-Fi on again only after a fresh read of the USB port says the port
/// shares no more, with no change of the port between ([`one_port_change`]);
/// the note gone only once Wi-Fi reads back as on, and only the note read.
/// Where the note, the port or Wi-Fi cannot be read, or the note is not shown
/// to be this phone's, Wi-Fi is left alone. In the caller's turn.
fn recover_wifi_note(gear: &dyn Gear, serial: &str) -> Result<(), &'static str> {
    let text = match gear.wifi_note(serial) {
        Err(e) if e == NOTE_NOT_READ_OUT => return Err("note"),
        Err(_) => return Err("unread"),
        Ok(None) => return Ok(()),
        Ok(Some(text)) => text,
    };
    let Some(line) = line_of(&text, WIFI_HEAD) else { return Err("owner") };
    let Some(note) = note_of(line, WIFI_HEAD) else { return Err("owner") };
    if !note_is_this_phones(gear, serial, &note) {
        log::warn!("internet: every program: {serial} has a note on Wi-Fi for {}, not shown to be this phone's: Wi-Fi left alone", note.serial);
        return Err("owner");
    }
    let _one = one_port_change().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match gear.wifi(serial) {
        None => return Err("unread"),
        Some(true) => log::info!("internet: every program: {serial}'s Wi-Fi, turned off by the phone's tap, is on already"),
        Some(false) => {
            match gear.usb_state(serial) {
                Err(_) => return Err("unread"),
                Ok(usb) if shares(&usb) => {
                    log::warn!("internet: every program: {serial}'s Wi-Fi is still off from the phone's tap, and the USB port still shares ('{usb}'): Wi-Fi left off");
                    return Err("usb");
                }
                Ok(_) => {}
            }
            if let Err(e) = gear.set_wifi(serial, true) {
                log::warn!("internet: every program: {serial}'s Wi-Fi, turned off by the phone's tap, did not turn on ({e})");
                return Err("refused");
            }
            log::info!("internet: every program: {serial}'s Wi-Fi, turned off by the phone's tap, turned on: the USB port shares no more");
        }
    }
    if gear.clear_wifi_note(serial, line) {
        Ok(())
    } else {
        Err("unread")
    }
}

/// The note names this phone: as adb names the phone, or by the phone's own serial number.
fn note_is_this_phones(gear: &dyn Gear, serial: &str, note: &Note) -> bool {
    note.serial == serial || gear.serial_number(serial).is_some_and(|own| own == note.serial)
}

/// The phone's note on airplane mode removed by its line, airplane mode
/// having read back as off: the app's airplane mode is over, and the note
/// must not outlive it (a person turning airplane mode on later would
/// otherwise find it turned off by the app's next run). Asked again by the
/// look where the phone does not do it now ([`State::note_left`]).
fn clear_note(gear: &dyn Gear, serial: &str, line: &str) {
    if gear.clear_airplane_note(serial, line) {
        let mut s = state();
        if s.note_left.as_ref().is_some_and(|(p, l, _)| p == serial && l == line) {
            s.note_left = None;
        }
    } else {
        log::warn!("internet: every program: the note on airplane mode stays on {serial} for now; asked again in a moment");
        state().note_left = Some((serial.to_string(), line.to_string(), Instant::now() + TRY_AGAIN));
    }
}

/// Whether a start with the phone `serial` turns the phone's networks off for
/// a moment ([`start_for`]).
pub fn blips_for(serial: &str) -> bool {
    start_for(serial).blip.is_some()
}

/// True for a USB port set to sharing: "rndis,adb", "ncm,adb", and the
/// names some phones give the same ("gsi.rndis"), as adapters.rs reads them.
fn shares(usb: &str) -> bool {
    usb.split(',').any(|f| f.contains("rndis") || f.contains("ncm"))
}

/// The functions Android's `svc usb setFunctions` takes by name. A phone may
/// name others in its port's state (Samsung's "sec_charging"), which the call
/// refuses, so a set back to them could never be done.
const SETTABLE: [&str; 8] = ["mtp", "ptp", "rndis", "midi", "accessory", "audio_source", "ncm", "uvc"];

/// What to set the port back to: what it had, as `svc usb setFunctions` takes
/// it. adb is left out (adb comes and goes with its own switch), and so is a
/// name the call does not take: a port that had only such names is set back
/// to none, which is what those phones call charging only.
fn settable(usb: &str) -> String {
    usb.split(',').map(str::trim).filter(|f| SETTABLE.contains(f)).collect::<Vec<_>>().join(",")
}

/// The port reads as set back to `before`: no longer sharing, with the
/// functions it had. A port that had none may read with a name of the
/// phone's own for that ("sec_charging,adb"), or still with the last one
/// ("mtp,adb" on the Galaxy A13 after a set to none): sharing no more is
/// what counts there.
fn is_back(usb: &str, before: &str) -> bool {
    !shares(usb) && (before.is_empty() || settable(usb) == before)
}

/// Reads the phone's USB port until `so` holds of what it reads, or `limit`
/// passes: the phone's own word on a change is not taken (an answer is lost
/// when the change takes the adb link with it, and a phone may answer before
/// the change shows), so what the port reads once the phone answers again is
/// what counts. The last reading, if any.
fn port_becomes(gear: &dyn Gear, serial: &str, limit: Duration, so: impl Fn(&str) -> bool) -> (bool, Option<String>) {
    let mut last = None;
    let held = wait_for(limit, || match gear.usb_state(serial) {
        Ok(usb) => {
            let held = so(&usb);
            last = Some(usb);
            held
        }
        Err(_) => false,
    });
    (held, last)
}

/// Airplane mode turned off where a called-off start left it on
/// ([`State::airplane_left`]), once the port reads as set back: tried again a
/// little later by the look ([`reconcile`]) where the phone does not do it
/// now, or where the phones' turn is somebody's ([`phones_turn`]: a new
/// start, which may take the airplane mode over). Only tried for the turn
/// here: this is called with the port's own lock held. In the turn,
/// looked at afresh: the airplane mode still left (not taken over by a start
/// since the caller looked), the port not on record as switched again, and a
/// fresh read of the port sharing no more. Otherwise the radios stay as they are.
fn airplane_back(gear: &dyn Gear, serial: &str) {
    let later = || {
        let mut s = state();
        if let Some((_, at, _)) = s.airplane_left.as_mut().filter(|(p, _, _)| p == serial) {
            *at = Some(Instant::now() + TRY_AGAIN);
        }
    };
    let Some(_turn) = try_phones_turn() else {
        log::info!("internet: every program: airplane mode on {serial} left for a moment: the phones' turn is a start's or a recovery's");
        later();
        return;
    };
    let line = {
        let s = state();
        let switched = s.switched.as_ref().is_some_and(|sw| sw.serial == serial);
        match s.airplane_left.as_ref().filter(|(p, _, _)| p == serial) {
            Some((_, _, line)) if !switched => line.clone(),
            // Taken over by a start since, or the port switched again: not this one's to turn off.
            _ => return,
        }
    };
    match gear.usb_state(serial) {
        Ok(usb) if !shares(&usb) => {}
        Ok(usb) => {
            log::warn!("internet: every program: airplane mode on {serial} stays on: the USB port reads '{usb}', sharing");
            later();
            return;
        }
        Err(e) => {
            log::warn!("internet: every program: airplane mode on {serial} stays on for now: the USB port did not say what it does ({e})");
            later();
            return;
        }
    }
    match gear.set_airplane(serial, false) {
        Ok(()) => {
            log::info!("internet: every program: airplane mode on {serial} turned off, the USB port set back");
            {
                let mut s = state();
                if s.airplane_left.as_ref().is_some_and(|(p, _, _)| p == serial) {
                    s.airplane_left = None;
                }
            }
            // Airplane mode reads back as off (`set_airplane`): the start's note goes.
            clear_note(gear, serial, &line);
        }
        Err(e) => {
            log::warn!("internet: every program: airplane mode on {serial} not turned off yet ({e}); tried again in a moment");
            later();
        }
    }
}

/// The app's switch of `serial`'s port is still on record: not read as set back.
fn port_still_switched(serial: &str) -> bool {
    state().switched.as_ref().is_some_and(|sw| sw.serial == serial)
}

/// The phone's sharing is on the tap's network, with the tap running: the
/// phone's own networks can come back with the port sharing, since Android
/// keeps the tap's network, preferred while the network is up.
fn on_a_live_tap(gear: &dyn Gear, serial: &str) -> bool {
    gear.tap_alive(serial) && gear.upstreams(serial).is_some_and(|u| !u.current.is_empty() && u.current.iter().all(|i| the_taps(i)))
}

/// While the session `session`'s start goes on with the phone's tap up and
/// no link to it yet (the relay starting, the session's own first connection
/// through the phone tried again for up to 20 s, Windows bringing the adapter
/// up, the session coming back after the switch), the tap is asked something
/// every few seconds: with no word for 20 s the tap takes itself for left
/// behind and sets the port back in the middle of the start. Ends once the
/// session's link is made, its Every program has failed, the session has
/// ended, the tap no longer answers, or after [`KEEP_TAP_FOR`].
fn keep_tap(mine: Arc<dyn Gear>, session: u64, serial: String) {
    let spawned = thread::Builder::new().name("net-every-keep".into()).spawn(move || {
        let from = Instant::now();
        loop {
            thread::sleep(KEEP_TAP);
            let starting = {
                let s = state();
                session > s.rested
                    && !matches!(&s.run, Run::Up(up) if up.session == session)
                    && !matches!(&s.run, Run::Failed { session: of, .. } if *of == session)
                    && !s.refused.as_ref().is_some_and(|(of, _)| *of == session)
            };
            // Another gear in place (a test's next one): this one's start is over.
            let same = gear().is_some_and(|g| Arc::ptr_eq(&g, &mine));
            if !starting || !same || from.elapsed() >= KEEP_TAP_FOR {
                return;
            }
            if !mine.tap_touch(&serial) {
                log::info!("internet: every program: the phone's tap no longer answers while the session starts");
                return;
            }
        }
    });
    if let Err(e) = spawned {
        log::warn!("internet: every program: no thread to keep the phone's tap while the session starts ({e})");
    }
}

/// A phone adb reaches over Wi-Fi: no cable for the phone to share over.
fn wireless(serial: &str) -> bool {
    serial.contains(':') || serial.contains("._adb-tls-") || serial.starts_with("adb-")
}

fn wait_for(limit: Duration, mut so: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        if so() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(POLL);
    }
}

/// Sets the port to sharing where it is not, the tap brought up first: a
/// phone whose adb service lives through the port's change then takes the
/// tap's network from the start of the sharing. True when the port was
/// switched by this. In the phones' turn (`_turn`, the caller's, taken
/// before its look at the phone's VPN): no recovery of an earlier run's
/// airplane mode reads the port as not sharing in the middle.
fn switch_on(gear: &dyn Gear, serial: &str, _turn: &Turn) -> Result<bool, String> {
    let usb = gear.usb_state(serial).map_err(|e| format!("The phone did not say what the USB port is set to ({e})"))?;
    if shares(&usb) {
        return Ok(false);
    }
    let before = settable(&usb);
    tap_first(gear, serial, &before);
    switch_port(gear, serial, before)?;
    Ok(true)
}

/// The tap started before the switch: a tap that lives through the switch
/// has its network up when the sharing starts, and knows what to set the
/// port back to, should the app go away.
fn tap_first(gear: &dyn Gear, serial: &str, before: &str) {
    if gear.tap_start(serial).is_ok() {
        // A tap that cannot bring its network up says so when the link is made.
        let _ = gear.tap_net(serial);
        gear.tap_keep(serial, Some(before));
    }
}

/// The phone's USB port switched to sharing, and read as sharing: one change
/// of the port at a time ([`one_port_change`]). The record of what to set
/// the port back to is made inside the change, before the switch: an answer
/// lost in the port's change can hide a switch that took, and whatever is
/// undone later goes by this record (a set back that finds the port as it was
/// sets nothing). And a session's end that comes while the switch is on its
/// way waits for it, then finds the port sharing and sets it back.
fn switch_port(gear: &dyn Gear, serial: &str, before: String) -> Result<(), String> {
    let _one = one_port_change().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    state().switched = Some(Switched { serial: serial.to_string(), before, next_try: None });
    let said = gear.set_usb(serial, "rndis");
    let (switched, reads) = port_becomes(gear, serial, PHONE_BACK, shares);
    if switched {
        if let Err(e) = said {
            log::info!("internet: every program: the switch of {serial}'s USB port to sharing gave no answer ({e}), and the port reads '{}'", reads.unwrap_or_default());
        }
        return Ok(());
    }
    let why = match said {
        Err(e) => e,
        Ok(()) => format!("the phone said done, and the port reads '{}'", reads.unwrap_or_else(|| "nothing".into())),
    };
    Err(format!("The phone did not switch the USB port to sharing ({why})"))
}

/// One change of the phone's USB port at a time, the switch to sharing and
/// the set back alike. Two set backs at once sent the phone two commands in
/// the same moment (seen on the Redmi 9A on 2026-11-27, 0.2 s apart: the
/// session's end and the look each making one); and a session's end in the
/// middle of the switch read the port before the switch landed, found nothing
/// to set back, and left the port sharing after. Taken before the state's own
/// lock, never while it is held (the look only tries it).
fn one_port_change() -> &'static Mutex<()> {
    static ONE: Mutex<()> = Mutex::new(());
    &ONE
}

/// The port set back, where the app had switched it. True once the port
/// READS as set back, or there was nothing of the app's to set back. False
/// otherwise: the phone not there, or the port still sharing (or not read)
/// after the try, whatever the phone answered. The record is kept then, for
/// a later try, and the phone's tap, left in place, sets the port back by
/// itself once the app has gone quiet ([`take_down`]).
fn port_back(gear: &dyn Gear, serial: &str) -> bool {
    // A session's end and the look a few times a second can both find the
    // port to set back; the second waits, and finds the record gone.
    let _one = one_port_change().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let before = {
        let s = state();
        match &s.switched {
            Some(sw) if sw.serial == serial => sw.before.clone(),
            _ => return true,
        }
    };
    let done = |how: &str| {
        log::info!("internet: every program: the USB port of {serial} reads as set back to '{before}' ({how})");
        let left = {
            let mut s = state();
            if s.switched.as_ref().is_some_and(|sw| sw.serial == serial) {
                s.switched = None;
            }
            s.airplane_left.as_ref().is_some_and(|(p, _, _)| p == serial)
        };
        // Airplane mode a called-off start left on for the port: nothing shares now.
        if left {
            airplane_back(gear, serial);
        }
        true
    };
    let not_yet = |why: String| {
        log::warn!("internet: every program: the USB port of {serial} is not set back yet ({why}); tried again in a moment, and the phone's tap is left to set the port back by itself");
        let mut s = state();
        if let Some(sw) = s.switched.as_mut().filter(|sw| sw.serial == serial) {
            sw.next_try = Some(Instant::now() + TRY_AGAIN);
        }
        false
    };
    match gear.usb_state(serial) {
        // A switch that never took, a set back that took unseen, or the person
        // set the port to something else meanwhile: nothing shares, nothing is set.
        Ok(usb) if !shares(&usb) => return done(&format!("found '{usb}'")),
        Ok(_) => {}
        Err(e) if !gear.phone_there(serial) => return not_yet(format!("the phone is not there: {e}")),
        Err(_) => {}
    }
    log::info!("internet: every program: setting the USB port of {serial} back to '{before}'");
    let said = gear.set_usb(serial, &before);
    let no_answer = said.as_ref().err().map(|e| format!(", the set back gave no answer: {e}")).unwrap_or_default();
    // The phone's answer is not taken: the port is read once the phone answers
    // again, until it reads as it was. A reading on the way (a port between
    // two settings) does not count, so the whole wait is given to that.
    match port_becomes(gear, serial, PHONE_BACK, |usb| is_back(usb, &before)) {
        (true, Some(usb)) => done(&format!("reads '{usb}'{no_answer}")),
        // A phone that lands on other functions than it had shares no more, and
        // the app has nothing more to set: taken as set back, and said.
        (_, Some(usb)) if !shares(&usb) => {
            log::warn!("internet: every program: the USB port of {serial} reads '{usb}', not '{before}' as before, and shares no more");
            done(&format!("reads '{usb}'{no_answer}"))
        }
        (_, last) => not_yet(format!(
            "the phone {}, and the port reads {}",
            said.err().map_or_else(|| "said done".to_string(), |e| format!("gave no answer ({e})")),
            last.map_or_else(|| "nothing".to_string(), |usb| format!("'{usb}'"))
        )),
    }
}

/// Everything "Every program" set up for `serial`, taken down. The port is set
/// back first, and the tap is stopped only once the port reads as set back:
/// while the port shares with no tap over it, Android shares the plain way,
/// around the phone's VPN. A port not set back keeps its tap, whose own timer
/// sets the port back once the app's link to it has ended.
fn take_down(gear: &dyn Gear, up: Option<Up>, serial: &str) {
    if let Some(mut up) = up {
        up.carry.stop();
    }
    if port_back(gear, serial) {
        log::info!("internet: every program: the tap of {serial} told to stop");
        gear.tap_stop(serial);
    }
    gear.forget_names();
}

/// How a session's start brings the phone over, chosen from the phone's own
/// word on its VPN, asked right before the switch.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Start {
    /// The phone's VPN is off: the port is switched with the phone's networks
    /// on, and the tap takes the sharing over after (on a phone whose adb
    /// service restarts at the switch, the sharing goes the plain way for a
    /// few seconds first: with no VPN, the plain way is the way the relay goes too).
    Quiet,
    /// The phone's VPN is on: [`protected_start`], with the phone's networks
    /// as they were before it, for the start to wait for them again after.
    Protected(Nets),
}

fn start_kind(gear: &dyn Gear, serial: &str) -> Result<Start, String> {
    match gear.networks(serial) {
        Some(nets) if nets.vpn => Ok(Start::Protected(nets)),
        Some(_) => Ok(Start::Quiet),
        None => Err(NO_VPN_WORD.into()),
    }
}

/// Why the start is called off when the phone's networks did not come back
/// as before (`now`: the last look at them).
fn not_back(now: Option<&Nets>, was: &Nets) -> String {
    match now {
        Some(n) if n.vpn => {
            let named = if was.ready.is_empty() { &was.plain } else { &was.ready };
            let words = if named.is_empty() { "Wi-Fi and mobile data".to_string() } else { network_words(named) };
            format!("After airplane mode, {words} on the phone did not get back on the internet")
        }
        _ => VPN_NOT_BACK.into(),
    }
}

/// "Wi-Fi", "mobile data": the phone's networks as the page names them.
fn network_words(plain: &[String]) -> String {
    let named: Vec<&str> = plain
        .iter()
        .map(|p| match p.as_str() {
            "wifi" => "Wi-Fi",
            "cellular" => "mobile data",
            "ethernet" => "Ethernet",
            "bluetooth" => "Bluetooth",
            _ => "a network",
        })
        .collect();
    if named.is_empty() {
        "a network".into()
    } else {
        named.join(" and ")
    }
}

/// The phone's own record from `since` on: the sharing went by the tap's
/// network or by none, and never by another. Err names the other.
fn never_plain(gear: &dyn Gear, serial: &str, since: &str) -> Result<Upstreams, String> {
    let record = gear.upstreams(serial).ok_or(NO_RECORD)?;
    let plain = record
        .found_since(since)
        .flat_map(|(_, up)| up.iter())
        .chain(record.current.iter())
        .find(|i| !the_taps(i))
        .cloned();
    match plain {
        Some(other) => Err(format!("The phone's sharing went out by {other} for a moment, around the phone's VPN")),
        None => Ok(record),
    }
}

/// The start with the phone's VPN on. From before the USB port shares until
/// the sharing is on the tap's network, the phone has no network to share by
/// the plain way (around its VPN): airplane mode is on, and the start goes on
/// only once the phone says Wi-Fi and mobile data are gone. The port is
/// switched, the tap brings its network up (a network that comes while the
/// sharing has none is the one Android takes), airplane mode goes off, and
/// the start waits for the VPN to be back with the phone's networks under it
/// as they were before (`was`, [`back_as_before`]): the session's next step is
/// a connection through the phone. The phone's own record of the
/// sharing's upstream is read throughout: one entry that is not the tap's
/// network, and the start is called off.
///
/// Called off for any reason, everything is undone in the order that never
/// shares the plain way: the port set back first (with the networks still
/// off), the tap stopped, airplane mode off. The tap is told while airplane
/// mode is the start's, and turns it off itself if the app goes away.
///
/// `still` is the session still wanting the start; `say` the step for the
/// page. In the phones' turn for the whole start (`_turn`, the caller's,
/// taken before its look at the phone's VPN that chose this start): no
/// recovery of an earlier run's airplane mode, and no other switch or blink,
/// comes in between.
fn protected_start(gear: &dyn Gear, serial: &str, _turn: &Turn, was: &Nets, still: &dyn Fn() -> bool, say: &dyn Fn(&str)) -> Result<(), String> {
    let usb = gear.usb_state(serial).map_err(|e| format!("The phone did not say what the USB port is set to ({e})"))?;
    if shares(&usb) {
        // Sharing before this start (the person's own USB tethering, or a port
        // of the app's not set back yet): the sharing has gone by whatever
        // Android picked meanwhile, and nothing here can show the VPN kept.
        // Nothing is changed: a port the person set is the person's.
        return Err(SHARING_BEFORE.into());
    }
    let since = gear.phone_time(serial).ok_or(NO_RECORD)?;
    // A phone in airplane mode already is left so at the end, unless the
    // airplane mode is one an earlier start of the app's left on.
    let left_by_us = {
        let mut s = state();
        let ours = s.airplane_left.as_ref().is_some_and(|(p, _, _)| p == serial);
        if ours {
            // This start takes the airplane mode over: turned off at its end, or by its own undoing.
            s.airplane_left = None;
        }
        ours
    };
    // Or one an earlier run of the app left on, by the phone's own note on
    // it. A note there and not read out leaves the airplane mode on now of
    // nobody known: the start then leaves airplane mode alone.
    let note = gear.airplane_note(serial);
    let airplane_now = gear.airplane(serial);
    if note.is_err() && airplane_now != Some(false) && !left_by_us {
        return Err(NOTE_UNREAD.into());
    }
    let noted = note.ok().flatten().and_then(|t| note_in(&t)).is_some_and(|n| note_is_this_phones(gear, serial, &n));
    // Airplane mode not saying whether it is on, and no note of the app's
    // (or its tap's) naming it: an airplane mode on now would be the person's,
    // taken over by this start's note and turned off at its end. Left alone.
    if airplane_now.is_none() && !left_by_us && !noted {
        return Err(AIRPLANE_UNREAD.into());
    }
    let ours = left_by_us || noted || airplane_now == Some(false);
    // This start's own note, one of a kind: removed only as itself.
    let mine = own_note_line(serial);
    let before = settable(&usb);
    let made = (|| -> Result<(), String> {
        tap_first(gear, serial, &before);
        if ours {
            say("Turning off Wi-Fi and mobile data on the phone for a few seconds, so nothing goes around the phone's VPN");
            // The phone's note first, before airplane mode goes on and before
            // the switch can end the tap: should this run end in the middle,
            // the next run of the app turns airplane mode off by the note
            // (`recover_airplane`), and nothing turns airplane mode on without it.
            gear.note_airplane(serial, &mine).map_err(|e| format!("{NOTE_NOT_KEPT} ({e})"))?;
            gear.set_airplane(serial, true).map_err(|e| format!("The phone did not turn airplane mode on ({e})"))?;
            gear.tap_airplane(serial, Some(&mine));
        }
        let mut left = Vec::new();
        let gone = wait_for(NETWORKS_OFF, || match gear.networks(serial) {
            Some(nets) => {
                left = nets.plain;
                left.is_empty()
            }
            None => false,
        });
        if !gone {
            return Err(format!(
                "With airplane mode on, the phone kept {} on, so the sharing could have gone around the phone's VPN at the start",
                network_words(&left)
            ));
        }
        if !still() {
            return Err(CANCELLED.into());
        }
        say("Switching the phone's USB port to sharing");
        switch_port(gear, serial, before.clone())?;
        if !wait_for(PHONE_BACK, || gear.phone_there(serial)) {
            return Err(PHONE_SILENT.into());
        }
        if !still() {
            return Err(CANCELLED.into());
        }
        // The tap again where the switch took it, its network the one the sharing can pick.
        if !gear.tap_alive(serial) {
            gear.tap_start(serial).map_err(|e| format!("The phone's part did not start ({e})"))?;
            gear.tap_net(serial).map_err(|e| format!("The phone's part did not bring the app's network up ({e})"))?;
            gear.tap_keep(serial, Some(&before));
        }
        if ours {
            gear.tap_airplane(serial, Some(&mine));
        }
        let mut seen = Err(NOT_ON_THE_TAP.to_string());
        wait_for(PICKED, || {
            seen = never_plain(gear, serial, &since).and_then(|record| {
                if !record.current.is_empty() {
                    Ok(())
                } else {
                    Err(NOT_ON_THE_TAP.to_string())
                }
            });
            // Done once on the tap's network; called off at once on a plain one.
            seen.is_ok() || seen.as_ref().is_err_and(|why| why != NOT_ON_THE_TAP && why != NO_RECORD)
        });
        seen?;
        if !still() {
            return Err(CANCELLED.into());
        }
        if ours {
            say("Turning Wi-Fi and mobile data on the phone back on");
            gear.set_airplane(serial, false).map_err(|e| format!("The phone did not turn airplane mode off ({e})"))?;
            gear.tap_airplane(serial, None);
            // Airplane mode reads back as off (`set_airplane`): this start's note goes.
            clear_note(gear, serial, &mine);
        }
        // The VPN covers the relay's connections again, with the phone's own
        // network back under it, and working: a network Android only has
        // listed may have no route yet (the Redmi 9A, 2026-11-27: the
        // session's first connection 2 s after Wi-Fi was listed again found
        // none, and the session failed). Whether Android has checked the VPN's
        // network is not asked: covered, the relay's connections go into the
        // VPN even while its tunnel connects again, and not around it.
        let mut now = None;
        let back = wait_for(VPN_BACK, || {
            now = gear.networks(serial);
            now.as_ref().is_some_and(|n| back_as_before(n, was))
        });
        if !back {
            return Err(not_back(now.as_ref(), was));
        }
        // Once more, with the phone's networks back: still the tap's network, never another.
        never_plain(gear, serial, &since).map(|_| ())
    })();
    if let Err(why) = &made {
        log::warn!("internet: every program: the start with the phone's networks off was called off: {why}");
        // The port back first, while the phone's networks are still off: nothing to share the plain way by.
        take_down(gear, None, serial);
        if ours {
            match gear.airplane(serial) {
                // Airplane mode reads back as off: a refused airplane-on, or off
                // already. The app's airplane mode is over, and so is the
                // note's job: a note left now would have the app's next run
                // turn off an airplane mode the person turns on later.
                Some(false) => clear_note(gear, serial, &mine),
                _ if port_still_switched(serial) && !on_a_live_tap(gear, serial) => {
                    // The port still shares (its set back did not take yet), and
                    // nothing shows the sharing held on the tap's network: with the
                    // phone's networks back, Android would share by them, around
                    // the VPN. Airplane mode stays on until the port reads as set
                    // back (`port_back`), and the tap, where one runs, is told not
                    // to turn it off by itself before then.
                    log::warn!("internet: every program: airplane mode on {serial} stays on until the USB port reads as set back");
                    gear.tap_airplane(serial, None);
                    state().airplane_left = Some((serial.to_string(), None, mine.clone()));
                }
                _ => match gear.set_airplane(serial, false) {
                    Ok(()) => clear_note(gear, serial, &mine),
                    Err(e) => {
                        // Tried again by the look as a left-on airplane mode is
                        // (`airplane_back`), and, with the port still on record, once
                        // the port reads as set back: never left on for good, and
                        // never turned off later with the port still sharing.
                        log::warn!("internet: every program: airplane mode on {serial} was not turned off ({e}); tried again in a moment");
                        state().airplane_left = Some((serial.to_string(), Some(Instant::now() + TRY_AGAIN), mine.clone()));
                    }
                },
            }
        }
    }
    made
}

/// What the page is told before a start: whether the start turns the
/// phone's networks off for a moment, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EveryStart {
    /// "vpn": the phone's VPN is on, and the networks are off from before the
    /// sharing starts until it is on the tap; "android16": the one way there
    /// on Android 16 and later. None: a quiet start.
    pub blip: Option<&'static str>,
    /// The phone's VPN as the phone says it: on, off, or not said (then the
    /// start leaves every program out).
    pub vpn: Option<bool>,
}

/// [`EveryStart`] for the phone `serial`, kept a few seconds per phone.
pub fn start_for(serial: &str) -> EveryStart {
    static KEPT: Mutex<Vec<(String, Instant, EveryStart)>> = Mutex::new(Vec::new());
    {
        let kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, _, start)) = kept.iter().find(|(s, at, _)| s == serial && at.elapsed() < START_KEPT) {
            return start.clone();
        }
    }
    let Some(gear) = gear() else { return EveryStart { blip: None, vpn: None } };
    let vpn = gear.networks(serial).map(|n| n.vpn);
    let android16 = gear.android_sdk(serial).is_some_and(|sdk| sdk >= FIRST_NO_QUIET_RESTART);
    let blip = match vpn {
        Some(true) => Some("vpn"),
        Some(false) if android16 => Some("android16"),
        _ => None,
    };
    let start = EveryStart { blip, vpn };
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.retain(|(s, at, _)| s != serial && at.elapsed() < START_KEPT);
    kept.push((serial.to_string(), Instant::now(), start.clone()));
    start
}

/// Before a session's relay starts on `serial`: the phone's USB port is
/// switched to sharing here, so a phone that restarts its adb service at the
/// switch does so before the session has anything running there. The switch
/// is marked the session's own ([`State::pending`]) so the look does not set
/// the port back before the relay is up and the session calls for the tap.
///
/// The phone is asked first whether its VPN is on. On: the start with the
/// phone's networks off ([`protected_start`]). Off: the quiet start. Not said,
/// or the protected start called off: nothing is left switched, and Every
/// program stays off for the session, with the reason on the page
/// ([`State::refused`]). `say` puts a step on the page's start line, in
/// words with `name` for the phone.
///
/// True where the start turned the phone's networks off for a moment (or
/// set out to): the session's own first connection through the phone may
/// then need a few seconds more.
pub fn before_start(enabled: bool, session: u64, serial: &str, name: &str, say: &dyn Fn(&str)) -> bool {
    if !enabled || wireless(serial) {
        return false;
    }
    let Some(gear) = gear() else { return false };
    {
        let mut s = state();
        if session <= s.rested {
            // Ended already: a Stop came before this start took the port.
            return false;
        }
        s.pending = Some(session);
        s.refused = None;
        s.protected = None;
    }
    let still = || state().pending == Some(session);
    let named = |text: &str| say(&text.replace("the phone", name));
    // The phones' turn from the look at the VPN to the switch: the choice of
    // start is made on the phone as it is, with no recovery of an earlier
    // run's airplane mode bringing the phone's networks back in between.
    let turn = phones_turn();
    let kind = start_kind(&*gear, serial);
    let blinked = matches!(kind, Ok(Start::Protected(_)));
    let outcome = match kind {
        Err(why) => {
            drop(turn);
            Err(why)
        }
        Ok(Start::Quiet) => {
            let switched = switch_on(&*gear, serial, &turn);
            drop(turn);
            match switched {
                Ok(true) => {
                    if !wait_for(PHONE_BACK, || gear.phone_there(serial)) {
                        log::warn!("internet: every program: {PHONE_SILENT}");
                    }
                    Ok(())
                }
                Ok(false) => Ok(()),
                // The session goes on; the switch is tried again when the session calls for the tap.
                Err(e) => {
                    log::warn!("internet: every program: {e}");
                    Ok(())
                }
            }
        }
        Ok(Start::Protected(was)) => {
            state().blips = true;
            let made = protected_start(&*gear, serial, &turn, &was, &still, &named);
            drop(turn);
            made.map(|()| {
                state().protected = Some(session);
            })
        }
    };
    match outcome {
        // The relay's start and the session's own first connection come before
        // the session's link to the tap: the tap is kept meanwhile.
        Ok(()) if still() => keep_tap(gear.clone(), session, serial.to_string()),
        Ok(()) => {}
        Err(why) if why == CANCELLED => {}
        Err(why) => {
            log::warn!("internet: every program: left out of this session: {why}");
            let mut s = state();
            if s.pending == Some(session) {
                s.refused = Some((session, why));
            }
        }
    }
    // A session that ended while its port was being switched leaves nothing switched.
    if !still() {
        take_down(&*gear, None, serial);
    }
    blinked
}

/// A session ends: what was set up for the session is taken down before the
/// session's relay closes, and the phone's USB port is set back.
pub fn rest(session: u64) {
    let Some(gear) = gear() else { return };
    let (up, serial) = {
        let mut s = state();
        s.rested = s.rested.max(session);
        if s.pending == Some(session) {
            s.pending = None;
        }
        if s.refused.as_ref().is_some_and(|(of, _)| *of == session) {
            s.refused = None;
        }
        if s.protected == Some(session) {
            s.protected = None;
        }
        let serial = s.want.as_ref().filter(|w| w.session == session).map(|w| w.serial.clone());
        match std::mem::replace(&mut s.run, Run::Off) {
            Run::Up(up) if up.session == session => {
                let serial = up.serial.clone();
                (Some(up), Some(serial))
            }
            Run::Starting { session: of, .. } if of == session => {
                // The start on its way finds another number, and undoes what it did.
                s.number += 1;
                (None, serial)
            }
            Run::Failed { session: of, .. } if of == session => (None, serial),
            other => {
                s.run = other;
                (None, serial)
            }
        }
    };
    // A port switched for this session before the session went on (`before_start`) goes back too.
    let serial = serial.or_else(|| state().switched.as_ref().map(|sw| sw.serial.clone()));
    if let Some(serial) = serial {
        take_down(&*gear, up, &serial);
        tell_changed();
    }
}

/// The app is closing: everything is taken down, whatever session it was for.
pub fn off() {
    let session = {
        let mut s = state();
        s.enabled = false;
        match &s.run {
            Run::Up(up) => Some(up.session),
            Run::Starting { session, .. } | Run::Failed { session, .. } => Some(*session),
            Run::Off => s.want.as_ref().map(|w| w.session).or(s.pending),
        }
    };
    if let Some(session) = session {
        rest(session);
    } else if let (Some(gear), Some(serial)) = (gear(), state().switched.as_ref().map(|sw| sw.serial.clone())) {
        port_back(&*gear, &serial);
    }
    // Airplane mode a called-off start left on, its port back by now: not left on past the app.
    let left = {
        let s = state();
        s.airplane_left.as_ref().filter(|(p, _, _)| !s.switched.as_ref().is_some_and(|sw| &sw.serial == p)).map(|(p, _, _)| p.clone())
    };
    if let (Some(gear), Some(serial)) = (gear(), left) {
        airplane_back(&*gear, &serial);
    }
}

/// The person asks for another try after a failure: a start that was left
/// out for the phone's VPN is tried again too, deciding afresh.
pub fn again() {
    let mut s = state();
    if matches!(s.run, Run::Failed { .. }) {
        s.run = Run::Off;
    }
    s.ended = (0, 0);
    s.refused = None;
}

/// Makes what the session calls for so. Called a few times a second.
pub fn reconcile(enabled: bool, want: Option<Want>) {
    let Some(gear) = gear() else { return };
    let mut down: Option<(Option<Up>, String)> = None;
    let mut start: Option<(u64, Want)> = None;
    let mut look: Option<Shared> = None;
    let mut airplane: Option<String> = None;
    let mut told = false;
    {
        let mut s = state();
        s.enabled = enabled;
        s.want = want.clone();
        // The relay of the session whose port was switched early is up now: the
        // session calls for the tap through the ordinary path from here, so the
        // port is no longer a starting session's to hold.
        if want.as_ref().is_some_and(|w| Some(w.session) == s.pending) {
            s.pending = None;
        }
        let wanted = want.as_ref().filter(|_| enabled);
        match std::mem::replace(&mut s.run, Run::Off) {
            Run::Up(up) => {
                let keep = wanted.is_some_and(|w| w.session == up.session && w.carry);
                if !keep {
                    log::info!("internet: every program: the session no longer calls for the phone's tap");
                    let serial = up.serial.clone();
                    down = Some((Some(up), serial));
                    told = true;
                } else if up.carry.ended() {
                    let times = if s.ended.0 == up.session { s.ended.1 + 1 } else { 1 };
                    s.ended = (up.session, times);
                    log::warn!("internet: every program: the link to the phone's tap ended ({times} of {TRIES})");
                    if times >= TRIES {
                        s.run = Run::Failed { session: up.session, why: LINK_ENDED.into() };
                    }
                    let serial = up.serial.clone();
                    down = Some((Some(up), serial));
                    told = true;
                } else {
                    if up.looked.elapsed() >= LOOK_AGAIN {
                        look = Some(up.adapter.clone());
                    }
                    s.run = Run::Up(up);
                }
            }
            Run::Starting { number, session, step } => {
                if wanted.is_some_and(|w| w.session == session) {
                    s.run = Run::Starting { number, session, step };
                } else {
                    // Called off: the start finds another number and undoes what it did.
                    s.number += 1;
                    told = true;
                }
            }
            Run::Failed { session, why } => {
                if wanted.is_some_and(|w| w.session == session) {
                    s.run = Run::Failed { session, why };
                } else {
                    told = true;
                }
            }
            Run::Off => {}
        }
        if matches!(s.run, Run::Off) && down.is_none() {
            if let Some(w) = wanted.filter(|w| w.carry) {
                if let Some(why) = s.refused.as_ref().filter(|(of, _)| *of == w.session).map(|(_, why)| why.clone()) {
                    // The start could not be shown safe for the phone's VPN: nothing was left switched, and nothing starts.
                    s.run = Run::Failed { session: w.session, why };
                } else {
                    s.number += 1;
                    s.run = Run::Starting { number: s.number, session: w.session, step: "Getting ready".into() };
                    start = Some((s.number, w.clone()));
                }
                told = true;
            }
        }
        // No session through the app, or the switch off, or the session's
        // Every program failed (nothing carried through the port then), and
        // none starting: a port still switched goes back. A port a starting
        // session holds (switched before its relay is up) is left as it is,
        // and one whose set back did not take is tried again a little later,
        // not at every look. A set back already on its way (a session's end) is
        // left to finish. And airplane mode a called-off start left on for the
        // port goes off once the port is back, tried again where the phone did
        // not do it at the time.
        let at_rest = (matches!(s.run, Run::Off) && wanted.is_none()) || matches!(s.run, Run::Failed { .. });
        if at_rest && down.is_none() && start.is_none() && s.pending.is_none() {
            let none_on_its_way = !matches!(one_port_change().try_lock(), Err(std::sync::TryLockError::WouldBlock));
            if let Some(sw) = s.switched.as_ref().filter(|sw| none_on_its_way && sw.next_try.is_none_or(|at| Instant::now() >= at)) {
                down = Some((None, sw.serial.clone()));
            } else if s.switched.is_none() {
                airplane = s.airplane_left.as_ref().filter(|(_, at, _)| at.is_none_or(|at| Instant::now() >= at)).map(|(p, _, _)| p.clone());
            }
        }
    }
    if let Some((up, serial)) = down {
        take_down(&*gear, up, &serial);
    }
    if let Some(serial) = airplane {
        airplane_back(&*gear, &serial);
    }
    // A note of this run's that the phone did not remove when asked, its
    // airplane mode off since: asked again, by its line, in the phones' turn
    // as every other change of the note: a start's own note, written and
    // read back in the turn, is never removed by this ask between its read of
    // the note and its removal. With the turn somebody's now, asked again a
    // little later.
    let note_due = {
        let s = state();
        s.note_left.as_ref().filter(|(_, _, at)| Instant::now() >= *at).map(|(p, l, _)| (p.clone(), l.clone()))
    };
    if let Some((serial, line)) = note_due {
        if let Some(_turn) = try_phones_turn() {
            clear_note(&*gear, &serial, &line);
        } else {
            let mut s = state();
            if let Some((_, _, at)) = s.note_left.as_mut().filter(|(p, l, _)| *p == serial && *l == line) {
                *at = Instant::now() + TRY_AGAIN;
            }
        }
    }
    if let Some(adapter) = look {
        let (first, other) = first_and_other(&*gear, &adapter);
        let mut s = state();
        if let Run::Up(up) = &mut s.run {
            if up.adapter == adapter {
                told |= up.first != first || up.other != other;
                up.first = first;
                up.other = other;
                up.looked = Instant::now();
            }
        }
    }
    if let Some((number, want)) = start {
        let gear = gear.clone();
        let spawned = thread::Builder::new().name("net-every-up".into()).spawn(move || bring_up(number, want, gear));
        if let Err(e) = spawned {
            fail(number, format!("The app could not start a thread for the phone's link ({e})"));
        }
    }
    if told {
        tell_changed();
    }
}

/// Whether Windows sends new connections out by the phone's adapter first, and by which one if not.
fn first_and_other(gear: &dyn Gear, adapter: &Shared) -> (bool, Option<String>) {
    match gear.first_choice() {
        Some((index, _)) if index == adapter.index => (true, None),
        Some((_, name)) => (false, Some(name)),
        // Windows did not say: nothing is claimed either way but the plain case.
        None => (true, None),
    }
}

fn still(number: u64) -> bool {
    let s = state();
    s.number == number && matches!(&s.run, Run::Starting { number: n, .. } if *n == number)
}

fn step(number: u64, text: &str) -> Result<(), String> {
    {
        let mut s = state();
        let current = s.number;
        match &mut s.run {
            Run::Starting { number: n, step, .. } if *n == number && current == number => *step = text.to_string(),
            _ => return Err(CANCELLED.into()),
        }
    }
    log::info!("internet: every program: {text}");
    tell_changed();
    Ok(())
}

fn fail(number: u64, why: String) {
    {
        let mut s = state();
        match &s.run {
            Run::Starting { number: n, session, .. } if *n == number => {
                let session = *session;
                s.run = Run::Failed { session, why: why.clone() };
            }
            _ => return,
        }
    }
    log::warn!("internet: every program: {why}");
    tell_changed();
}

/// The session calls for carrying right now.
fn session_carries(session: u64) -> bool {
    state().want.as_ref().is_some_and(|w| w.session == session && w.carry)
}

/// The link to the tap with the engine on it. The tap brings its test network
/// up and, with `restart`, asks for the quiet restart of the sharing (which
/// moves the upstream on Android 15 and earlier). Whether the upstream has
/// moved is the caller's to check ([`Gear::carried_through`]).
fn link_up(gear: &dyn Gear, want: &Want, restart: bool) -> Result<Box<dyn Carry>, String> {
    let back = state().switched.as_ref().filter(|sw| sw.serial == want.serial).map(|sw| sw.before.clone());
    gear.tap_keep(&want.serial, back.as_deref());
    gear.tap_link(&want.serial, restart, want.relay_port).map_err(|e| format!("The phone's part did not start ({e})"))
}

/// This computer's adapter of the phone's own USB tethering, waited for while
/// Windows brings it up. Only an adapter shown to be this phone's will do
/// ([`adapters::own_usb_tether`]): every program's traffic goes where the
/// adapter leads, so another phone's network at the very same addresses is
/// never taken, and neither is a lone adapter that nothing shows to be the phone's.
fn own_adapter(gear: &dyn Gear, serial: &str) -> Result<Shared, String> {
    let mut last = (Own::NoneUp, Vec::new(), None);
    wait_for(ADAPTER_UP, || {
        let all = gear.adapters();
        let said = gear.phone_says(serial, &all);
        let own = adapters::own_usb_tether(&all, said.as_ref(), serial);
        let found = matches!(own, Own::Found(..));
        last = (own, all, said);
        found
    });
    let (own, all, said) = last;
    match own {
        Own::Found(a, how) => {
            let (Some(ipv4), Some(gateway)) = (a.ipv4, a.gateway) else { return Err(NO_ADAPTER.into()) };
            let shown = match how {
                adapters::How::Neighbour => format!("and has this computer ({ipv4}) next to it there"),
                adapters::How::Device => format!("and Windows has the adapter's device as part of {serial}"),
            };
            log::info!("internet: every program: {} is {serial}'s own network: the phone holds its way out {gateway} {shown}", a.name);
            Ok(Shared { index: a.index, name: a.name, ipv4, gateway })
        }
        Own::NoneUp => Err(NO_ADAPTER.into()),
        Own::NotShown => {
            let up: Vec<String> = all
                .iter()
                .filter(|a| a.kind == adapters::Kind::UsbTether && a.up)
                .map(|a| format!("{} ({:?}, way out {:?}, device of {})", a.name, a.ipv4, a.gateway, a.device_serial.as_deref().unwrap_or("nobody named")))
                .collect();
            let holds = said.as_ref().map_or_else(|| "nothing (no answer)".to_string(), |p| format!("{:?}, neighbours known: {}", p.holds, p.neighbours.is_some()));
            log::warn!("internet: every program: no network here is shown to be {serial}'s: up here {}; the phone holds {holds}", up.join(", "));
            Err(NOT_OWN.into())
        }
    }
}

fn bring_up(number: u64, want: Want, gear: Arc<dyn Gear>) {
    let serial = want.serial.clone();
    let made = (|| -> Result<(Box<dyn Carry>, Shared), String> {
        if wireless(&serial) {
            return Err(NOT_CABLE.into());
        }
        // Android 16 and later need the phone's networks off and on to move the
        // sharing over (the quiet way is gone): worked out now, for the page.
        let blips = gear.android_sdk(&serial).is_some_and(|sdk| sdk >= FIRST_NO_QUIET_RESTART);
        // A start with the phone's networks off before this (`before_start`):
        // the sharing is on the tap's network already, nothing more is to blink.
        let mut protected = state().protected == Some(want.session);
        let sharing = gear.usb_state(&serial).is_ok_and(|usb| shares(&usb));
        if sharing {
            if !protected {
                // A port sharing with no start of the networks off before it
                // (switched for the session with the VPN off, the person's own,
                // or the app's not set back yet): with the phone's VPN on now,
                // the sharing may have gone around the VPN already, and nothing
                // here shows otherwise.
                match gear.networks(&serial) {
                    Some(nets) if nets.vpn => return Err(SHARING_BEFORE.into()),
                    Some(_) => {}
                    None => return Err(NO_VPN_WORD.into()),
                }
                state().blips = blips;
            }
        } else {
            // Every program turned on while the session is on, or a try after a
            // failure: the same choice as at the session's start, in the
            // phones' turn from the look at the VPN on (`before_start`).
            let turn = phones_turn();
            match start_kind(&*gear, &serial)? {
                Start::Quiet => {
                    state().blips = blips;
                    step(number, "Switching the phone's USB port to sharing")?;
                    switch_on(&*gear, &serial, &turn)?;
                }
                Start::Protected(was) => {
                    state().blips = true;
                    protected_start(&*gear, &serial, &turn, &was, &|| still(number), &|text| {
                        let _ = step(number, text);
                    })?;
                    state().protected = Some(want.session);
                    protected = true;
                    // The session's return after the switch and Windows' adapter come before the link.
                    keep_tap(gear.clone(), want.session, serial.clone());
                }
            }
        }
        if !wait_for(PHONE_BACK, || gear.phone_there(&serial)) {
            return Err(PHONE_SILENT.into());
        }
        // On a phone that restarts its adb service at the switch, the session's own link went too: the session comes back by itself.
        if !wait_for(SESSION_BACK, || session_carries(want.session) || !still(number)) {
            return Err(CANCELLED.into());
        }
        step(number, "Waiting for the network of the phone's USB cable")?;
        let adapter = own_adapter(&*gear, &serial)?;
        step(number, "Starting the phone's part")?;
        // A tap that lived through the port's change has the phone's sharing already. One started now asks for the quiet restart.
        let alive = gear.tap_alive(&serial);
        if !alive && protected {
            // The tap of the start with the networks off is gone, and the sharing
            // with it may have gone the plain way: not made up for with a new tap.
            return Err("The phone's part stopped after the start, so the sharing could have gone around the phone's VPN".into());
        }
        if !alive {
            gear.tap_start(&serial).map_err(|e| format!("The phone's part did not start ({e})"))?;
        }
        let carry = link_up(&*gear, &want, !alive)?;
        if wait_for(PASSED, || gear.carried_through(&adapter)) {
            return Ok((carry, adapter));
        }
        // The quiet restart did not move the sharing. On Android 15 and earlier
        // that is a real failure (the restart is the way there); only Android 16
        // and later need the phone's networks off and on, which the page warns
        // about before the start (`blips`). So the blink is not sprung on a phone
        // that was not warned, nor when the wrong phone's adapter was picked, nor
        // a second time after a start that had the networks off already.
        if !blips || protected {
            drop(carry);
            return Err(NOT_PASSED.into());
        }
        step(number, "Switching the phone over to the app, its network blinks")?;
        {
            // The phones' turn for the blink's airplane mode, its note and all.
            let _turn = phones_turn();
            // Never over an airplane mode on already: the blink ends with
            // airplane mode off, and an airplane mode the phone had before is
            // the person's (or nobody's the app can tell). Nor where airplane
            // mode does not say whether it is on.
            match gear.airplane(&serial) {
                Some(false) => {}
                Some(true) => return Err(BLINK_OVER_AIRPLANE.into()),
                None => return Err(AIRPLANE_UNREAD.into()),
            }
            gear.airplane_blip(&serial)?;
        }
        if wait_for(PASSED, || gear.carried_through(&adapter)) {
            return Ok((carry, adapter));
        }
        drop(carry);
        Err(NOT_PASSED.into())
    })();

    match made {
        Ok((mut carry, adapter)) => {
            let (first, other) = first_and_other(&*gear, &adapter);
            let placed = {
                let mut s = state();
                if s.number == number && matches!(&s.run, Run::Starting { number: n, .. } if *n == number) {
                    log::info!(
                        "internet: every program: the phone hands this computer's traffic to the app, over {} ({})",
                        adapter.name,
                        if first { "Windows' first choice".to_string() } else { format!("Windows prefers {}", other.clone().unwrap_or_default()) }
                    );
                    s.run = Run::Up(Up { session: want.session, serial: serial.clone(), carry, adapter, first, other, looked: Instant::now() });
                    true
                } else {
                    carry.stop();
                    false
                }
            };
            if !placed {
                take_down(&*gear, None, &serial);
            }
            tell_changed();
        }
        Err(why) => {
            // Nothing half set up is left: no tap, and the port not left sharing the plain way.
            take_down(&*gear, None, &serial);
            if why != CANCELLED {
                fail(number, why);
            }
            tell_changed();
        }
    }
}

#[cfg(windows)]
pub use real::init;

/// Elsewhere there is no gear yet: the switch is not offered.
#[cfg(not(windows))]
pub fn init(_app: &tauri::AppHandle) {}

#[cfg(windows)]
mod real {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use openandroiddex_tun::dns::{self, Names};
    use openandroiddex_tun::engine::{Carrying, Counts, Settings};
    use openandroiddex_tun::{adapter, owner};

    use super::{Adapter, Carry, Gear, Nets, PhoneSays, Shared, Upstreams};
    use crate::adb;
    use crate::apps::adbsock;
    use crate::tether::adapters::{self, Kind};
    use crate::tether::phone;

    /// The abstract socket the phone's tap listens on.
    const TAP_SOCKET: &str = "openandroiddex-tap";
    const TAP_CLASS: &str = "com.ccrstech.openandroiddex.wmd.NetTap";
    const TAP_LOG: &str = "/data/local/tmp/oadx-tap.log";

    pub fn init(app: &tauri::AppHandle) {
        super::set_gear(Some(Arc::new(Real { app: app.clone() })));
    }

    struct Real {
        app: tauri::AppHandle,
    }

    impl Real {
        /// A note of the phone's (`note`, the airplane note or the Wi-Fi note),
        /// read with a word of the shell's own after it: no note, a note not
        /// read out, the note read (`note_answer_in`). A note there and not
        /// read is never taken for no note.
        fn note_read(&self, serial: &str, note: &str) -> Result<Option<String>, String> {
            let script = format!("if [ -e {note} ]; then if cat {note}; then echo; echo oadx-note-read; else echo oadx-note-unreadable; fi; else echo oadx-note-absent; fi");
            let out = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(5))?;
            super::note_answer_in(&out)
        }

        /// The note removed by its line only, another one in its place left,
        /// with the notes' lock held (up to 5 s for the lock).
        fn note_clear(&self, serial: &str, note: &str, line: &str) -> bool {
            let Some(script) = super::clear_note_script(note, line) else { return false };
            adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(9)).is_ok_and(|out| super::note_cleared_in(&out))
        }
    }

    impl Carry for Carrying {
        fn ended(&self) -> bool {
            Carrying::ended(self)
        }
        fn counts(&self) -> (u64, u64) {
            Carrying::counts(self)
        }
        fn stop(&mut self) {
            Carrying::stop(self)
        }
    }

    /// `svc`'s words for a call it did not carry out: a function it does not
    /// know ("Invalid usb function"), an exception, an error.
    fn refused(text: &str) -> bool {
        let t = text.to_ascii_lowercase();
        ["error", "exception", "invalid", "unknown"].iter().any(|w| t.contains(w))
    }

    /// One line to the tap and its answer. The connection is handed back: after `T` it carries the packets.
    fn ask(serial: &str, line: &str, wait: Duration) -> Result<(TcpStream, String), String> {
        let mut s = adbsock::connect(serial, TAP_SOCKET)?;
        let _ = s.set_read_timeout(Some(wait));
        s.write_all(format!("{line}\n").as_bytes()).map_err(|e| format!("the phone's tap: {e}"))?;
        let mut answer = Vec::with_capacity(64);
        let mut b = [0u8; 1];
        loop {
            match s.read(&mut b) {
                Ok(0) => return Err("the phone's tap closed the connection".into()),
                Ok(_) if b[0] == b'\n' => break,
                Ok(_) => {
                    if b[0] != b'\r' {
                        answer.push(b[0]);
                    }
                    if answer.len() > 1024 {
                        return Err("the phone's tap sent a line too long".into());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Err("the phone's tap took too long to answer".into())
                }
                Err(e) => return Err(format!("the phone's tap: {e}")),
            }
        }
        let _ = s.set_read_timeout(None);
        let answer = String::from_utf8_lossy(&answer).into_owned();
        match answer.strip_prefix("ER ") {
            Some(why) => Err(why.to_string()),
            None => Ok((s, answer)),
        }
    }

    impl Gear for Real {
        fn usb_state(&self, serial: &str) -> Result<String, String> {
            adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "getprop sys.usb.state"], Duration::from_secs(6))
                .map(|out| out.trim().to_string())
                .and_then(|out| if out.is_empty() { Err("no answer".into()) } else { Ok(out) })
        }

        fn set_usb(&self, serial: &str, functions: &str) -> Result<(), String> {
            let script = format!("svc usb setFunctions {functions} 2>&1");
            // The phone's answer only, Ok where the call ran and named no fault.
            // The port changing takes the adb link with it, often before an
            // answer comes; adb's "no answer" is an Err like any other, and was
            // taken for "done" until 2026-11-27. What the port is set to is
            // read afterwards, whatever this says (`port_becomes`).
            match adb::run_adb_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(8)) {
                Ok(text) if refused(&text) => Err(text.trim().to_string()),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            }
        }

        fn phone_there(&self, serial: &str) -> bool {
            adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "get-state"], Duration::from_secs(3)).is_ok_and(|out| out.trim() == "device")
        }

        fn adapters(&self) -> Vec<Adapter> {
            adapters::list()
        }

        fn phone_says(&self, serial: &str, all: &[Adapter]) -> Option<PhoneSays> {
            // The tab's own question: the addresses the phone holds, and the
            // computers next to it, after a try at this computer's addresses
            // on the USB tethering networks up here.
            crate::tether::ask_phone(&self.app, Some(serial), None, true, all, Kind::UsbTether)
        }

        fn tap_alive(&self, serial: &str) -> bool {
            // "OK <tun|-> <from programs> <to programs>": alive with its network up.
            ask(serial, "P", Duration::from_secs(3)).is_ok_and(|(_, answer)| answer.split(' ').nth(1).is_some_and(|tun| tun != "-"))
        }

        fn tap_touch(&self, serial: &str) -> bool {
            // Any line to the tap while it has no link starts its wait again (NetTap's `serve`).
            ask(serial, "P", Duration::from_secs(3)).is_ok()
        }

        fn tap_start(&self, serial: &str) -> Result<(), String> {
            phone::push_dex(&self.app, serial)?;
            // On its own, not tied to this adb shell: the tap must live through the port's change where the phone lets it.
            let script = format!(
                "CLASSPATH={} nohup app_process / {TAP_CLASS} {TAP_SOCKET} >{TAP_LOG} 2>&1 &",
                phone::PHONE_DEX
            );
            adb::run_adb_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(8))?;
            let until = Instant::now() + Duration::from_secs(12);
            loop {
                if ask(serial, "P", Duration::from_secs(2)).is_ok() {
                    return Ok(());
                }
                if Instant::now() >= until {
                    let said = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", &format!("tail -n 3 {TAP_LOG}")], Duration::from_secs(4))
                        .unwrap_or_default();
                    log::warn!("internet: every program: the phone's tap did not start: {}", said.trim());
                    return Err("the phone's tap did not start".into());
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }

        fn tap_net(&self, serial: &str) -> Result<(), String> {
            ask(serial, "N", Duration::from_secs(12)).map(|_| ())
        }

        fn tap_keep(&self, serial: &str, back: Option<&str>) {
            let back = match back {
                Some("") | None => "-",
                Some(b) => b,
            };
            let _ = ask(serial, &format!("B {back}"), Duration::from_secs(3));
        }

        fn tap_link(&self, serial: &str, restart: bool, relay_port: u16) -> Result<Box<dyn Carry>, String> {
            let (link, answer) = ask(serial, &format!("T {}", u8::from(restart)), Duration::from_secs(20))?;
            log::info!("internet: every program: the phone's tap answered '{answer}'");
            let settings = Settings {
                relay: SocketAddr::from((Ipv4Addr::LOCALHOST, relay_port)),
                mtu: adapter::MTU,
                names: Arc::new(Names::new()),
                // The phone gives a program's packets an address of its own; the port and the far end are the program's.
                owner: Box::new(|from, to| owner::pid_by_port_to(from.port(), to)),
                counts: Counts::default(),
            };
            Carrying::start(link, settings).map(|c| Box::new(c) as Box<dyn Carry>).map_err(|e| format!("the engine did not start: {e}"))
        }

        fn tap_stop(&self, serial: &str) {
            let _ = ask(serial, "Q", Duration::from_secs(2));
        }

        fn carried_through(&self, adapter: &Shared) -> bool {
            // A name nobody has, asked at the phone from the adapter's own address: an
            // answer out of the engine's range can only be the engine's.
            let Ok(socket) = UdpSocket::bind((adapter.ipv4, 0)) else { return false };
            let _ = socket.set_read_timeout(Some(Duration::from_millis(900)));
            let mut id = [0u8; 6];
            crate::wireless::fill_random(&mut id);
            let name = format!("check-{}.openandroiddex.example", id.iter().map(|b| format!("{b:02x}")).collect::<String>());
            let mut question = vec![id[0], id[1], 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
            for label in name.split('.') {
                question.push(label.len() as u8);
                question.extend_from_slice(label.as_bytes());
            }
            question.extend_from_slice(&[0, 0, 1, 0, 1]);
            if socket.send_to(&question, (adapter.gateway, 53)).is_err() {
                return false;
            }
            let mut answer = [0u8; 512];
            let Ok((n, _)) = socket.recv_from(&mut answer) else { return false };
            if n < question.len() + 16 || answer[..2] != question[..2] || answer[3] & 0x0f != 0 {
                return false;
            }
            dns::in_range(Ipv4Addr::new(answer[n - 4], answer[n - 3], answer[n - 2], answer[n - 1]))
        }

        fn airplane_blip(&self, serial: &str) -> Result<(), String> {
            // Off, a moment with the phone's own networks gone, then on. The sharing
            // moves to the app's test network while the phone's networks are off, and
            // the phone keeps it as its own return. The phone's note first, as for
            // every airplane mode of the app's (`AIRPLANE_NOTE`), and gone once
            // airplane mode reads back as off.
            let line = super::own_note_line(serial);
            self.note_airplane(serial, &line).map_err(|e| format!("the phone did not keep the app's note on airplane mode ({e})"))?;
            let on = self.set_airplane(serial, true);
            if on.is_ok() {
                std::thread::sleep(Duration::from_secs(3));
            }
            // Off again whatever the ask for airplane mode did: the blink is
            // the quiet start's (the phone's VPN off, `bring_up`), never one to
            // keep the networks off for. Read back as off, the note goes: an
            // airplane mode that never came leaves no note behind either.
            if let Err(e) = self.set_airplane(serial, false) {
                // Tried again by the look once the port is set back, the note with it (`airplane_back`).
                log::warn!("internet: every program: airplane mode on {serial} did not turn off after the blink ({e}); tried again in a moment");
                super::state().airplane_left = Some((serial.to_string(), Some(Instant::now() + super::TRY_AGAIN), line));
                return Err(format!("the phone's networks would not turn back on ({e})"));
            }
            super::clear_note(self, serial, &line);
            on.map_err(|e| format!("the phone's networks would not turn off ({e})"))
        }

        fn android_sdk(&self, serial: &str) -> Option<u32> {
            adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "getprop ro.build.version.sdk"], Duration::from_secs(4))
                .ok()
                .and_then(|out| out.trim().parse().ok())
        }

        fn networks(&self, serial: &str) -> Option<Nets> {
            // The tap, where one runs: no new process on the phone.
            if let Ok((_, answer)) = ask(serial, "V", Duration::from_secs(3)) {
                if let Some(nets) = super::nets_in(&answer) {
                    return Some(nets);
                }
            }
            phone::push_dex(&self.app, serial).ok()?;
            let script = format!("CLASSPATH={} app_process / {TAP_CLASS} --networks 2>/dev/null", phone::PHONE_DEX);
            let out = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(8)).ok()?;
            super::nets_in(&out)
        }

        fn set_airplane(&self, serial: &str, on: bool) -> Result<(), String> {
            let word = if on { "enable" } else { "disable" };
            let said = adb::run_adb_timeout(&self.app, &["-s", serial, "shell", &format!("cmd connectivity airplane-mode {word}")], Duration::from_secs(8));
            // The phone's word on it after, not the answer to the call.
            let until = Instant::now() + Duration::from_secs(6);
            loop {
                if self.airplane(serial) == Some(on) {
                    return Ok(());
                }
                if Instant::now() >= until {
                    return Err(format!("airplane mode still {} after the phone was asked ({})", if on { "off" } else { "on" }, said.err().unwrap_or_default()));
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }

        fn airplane(&self, serial: &str) -> Option<bool> {
            let out = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "cmd connectivity airplane-mode"], Duration::from_secs(4)).ok()?;
            match out.trim() {
                "enabled" => Some(true),
                "disabled" => Some(false),
                _ => None,
            }
        }

        fn upstreams(&self, serial: &str) -> Option<Upstreams> {
            let out = adb::run_adb_quiet_timeout(
                &self.app,
                &["-s", serial, "shell", "dumpsys tethering | grep -E 'Current upstream interface|Found upstream interface'"],
                Duration::from_secs(6),
            )
            .ok()?;
            super::upstreams_in(&out)
        }

        fn phone_time(&self, serial: &str) -> Option<String> {
            let out = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "date +%Y-%m-%dT%H:%M:%S.%3N"], Duration::from_secs(4)).ok()?;
            let t = out.trim().to_string();
            (t.len() == 23 && t.as_bytes()[10] == b'T').then_some(t)
        }

        fn tap_airplane(&self, serial: &str, note: Option<&str>) {
            // For the tap's own end only (NetTap's `release`): it lets go of the
            // sharing by fresh reads of the port and the phone's networks, never
            // by this word, so a word lost changes nothing there. "A 1 <the
            // start's note line>": the airplane mode it may turn off once the
            // port shares no more, while the note is still that line.
            let word = note.map_or_else(|| "A 0".to_string(), |line| format!("A 1 {line}"));
            if let Err(e) = ask(serial, &word, Duration::from_secs(3)) {
                log::warn!("internet: every program: the phone's tap was not told airplane mode is {} ({e})", if note.is_some() { "the start's" } else { "the app's" });
            }
        }

        fn note_airplane(&self, serial: &str, line: &str) -> Result<(), String> {
            // The note's words are the app's own (serials and a hex run name): no quote in them.
            // Written whole, with the notes' lock held (`write_note_script`): up to 5 s for the lock.
            let Some(script) = super::write_note_script(super::AIRPLANE_NOTE, line) else {
                return Err("a note the shell cannot take".into());
            };
            let out = adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", &script], Duration::from_secs(9))?;
            if out.lines().any(|l| l.trim() == line) {
                Ok(())
            } else {
                Err(format!("the phone read the note back as '{}'", out.trim()))
            }
        }

        fn airplane_note(&self, serial: &str) -> Result<Option<String>, String> {
            self.note_read(serial, super::AIRPLANE_NOTE)
        }

        fn clear_airplane_note(&self, serial: &str, line: &str) -> bool {
            self.note_clear(serial, super::AIRPLANE_NOTE, line)
        }

        fn wifi_note(&self, serial: &str) -> Result<Option<String>, String> {
            self.note_read(serial, super::WIFI_NOTE)
        }

        fn clear_wifi_note(&self, serial: &str, line: &str) -> bool {
            self.note_clear(serial, super::WIFI_NOTE, line)
        }

        fn set_wifi(&self, serial: &str, on: bool) -> Result<(), String> {
            let word = if on { "enabled" } else { "disabled" };
            let svc = if on { "enable" } else { "disable" };
            let said = adb::run_adb_timeout(
                &self.app,
                &["-s", serial, "shell", &format!("cmd wifi set-wifi-enabled {word} 2>&1 || svc wifi {svc} 2>&1")],
                Duration::from_secs(8),
            );
            // The phone's word on it after, not the answer to the call.
            let until = Instant::now() + Duration::from_secs(6);
            loop {
                if self.wifi(serial) == Some(on) {
                    return Ok(());
                }
                if Instant::now() >= until {
                    return Err(format!("Wi-Fi still {} after the phone was asked ({})", if on { "off" } else { "on" }, said.err().unwrap_or_default()));
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        }

        fn wifi(&self, serial: &str) -> Option<bool> {
            let out = adb::run_adb_quiet_timeout(
                &self.app,
                &["-s", serial, "shell", "cmd wifi status 2>/dev/null | head -n 3; dumpsys wifi 2>/dev/null | grep -m1 -iE 'wi-?fi is (enabled|disabled)'"],
                Duration::from_secs(6),
            )
            .ok()?;
            super::wifi_word(&out)
        }

        fn serial_number(&self, serial: &str) -> Option<String> {
            adb::run_adb_quiet_timeout(&self.app, &["-s", serial, "shell", "getprop ro.serialno"], Duration::from_secs(4))
                .ok()
                .map(|out| out.trim().to_string())
                .filter(|s| !s.is_empty())
        }

        fn first_choice(&self) -> Option<(u32, String)> {
            use windows_sys::Win32::NetworkManagement::IpHelper::GetBestInterfaceEx;
            use windows_sys::Win32::Networking::WinSock::{AF_INET, IN_ADDR, IN_ADDR_0, SOCKADDR, SOCKADDR_IN};
            // Any address of the internet: which network Windows would send a new connection out by.
            let to = SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: 0,
                sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes([1, 1, 1, 1]) } },
                sin_zero: [0; 8],
            };
            let mut index = 0u32;
            let rc = unsafe { GetBestInterfaceEx((&to as *const SOCKADDR_IN).cast::<SOCKADDR>(), &mut index) };
            if rc != 0 {
                return None;
            }
            let name = adapters::list().into_iter().find(|a| a.index == index).map(|a| a.name).unwrap_or_else(|| format!("network {index}"));
            Some((index, name))
        }

        fn forget_names(&self) {
            adapter::forget_names();
        }
    }
}

#[cfg(test)]
pub mod testing {
    //! A phone and a computer for the tests: what the real ones do, as far as
    //! "Every program" can tell, with switches for how a phone behaves.

    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub struct Fake {
        /// The phone restarts its adb service when its USB port changes, and the tap goes with the service.
        pub restarts_adb: bool,
        /// The phone's Android starts the sharing again when the tap asks (Android 11 to 15).
        pub takes_restart: bool,
        pub inner: Mutex<Inner>,
    }

    #[derive(Default)]
    pub struct Inner {
        pub usb: String,
        pub tap: bool,
        pub net: bool,
        /// Android's tethering has the tap's network as its upstream.
        pub ours: bool,
        pub keep: Option<String>,
        pub first: Option<(u32, String)>,
        pub calls: Vec<String>,
        pub links: Vec<Arc<AtomicBool>>,
        pub forgot: u32,
        pub sdk: u32,
        pub blipped: u32,
        /// The blip fails to move the sharing (for the failure-path test). Default: it moves it.
        pub blip_fails: bool,
        /// How the phone takes a change of its USB port.
        pub takes: Takes,
        /// A change of the port on its way ([`Takes::Late`]): what the port
        /// becomes, after this many more reads of the port.
        pub coming: Option<(String, u32)>,
        /// The phone is off adb: it answers nothing.
        pub away: bool,
        /// Other adapters this computer has up, listed before the phone's own
        /// (Windows' order says nothing of whose an adapter is).
        pub others: Vec<Adapter>,
        /// Windows does not bring the phone's own adapter up.
        pub no_adapter: bool,
        /// The phone does not say who is next to it (a phone whose Android
        /// refuses the shell its list of neighbours).
        pub hides_neighbours: bool,
        /// Windows' ID of the phone's adapter has no serial number in it.
        pub nameless_device: bool,
        /// A change of the port takes this long to be answered (the fake's own lock not held meanwhile).
        pub slow_set: Duration,
        /// What the phone answers about its VPN: on, off, or no answer at all.
        pub vpn: Option<bool>,
        /// The VPN went with the phone's networks and does not come back.
        pub vpn_gone: bool,
        /// The VPN does not come back after airplane mode is off.
        pub vpn_stays_away: bool,
        pub airplane: bool,
        /// Airplane mode does not turn on when asked.
        pub airplane_stuck: bool,
        /// The phone keeps Wi-Fi on with airplane mode on (Android remembers a
        /// Wi-Fi turned on in airplane mode before).
        pub keeps_wifi: bool,
        /// Android's tethering shares by what it has now, and the record of each
        /// upstream it found, with the fake's own clock.
        pub upstream: Vec<String>,
        pub found: Vec<(String, Vec<String>)>,
        pub clock: u64,
        /// The tap was told airplane mode is on for the start, with the start's note line.
        pub tap_airplane: Option<String>,
        /// The tap's end holds the sharing (NetTap's `release`): the port
        /// still shares.
        pub tap_holding: bool,
        /// A plain network turns up the moment the sharing starts, airplane mode
        /// or not (stands for whatever a phone's Android may still share by).
        pub plain_at_start: bool,
        /// Once airplane mode is off, the phone's Wi-Fi is back for this many
        /// looks at the phone's networks before Android has checked it for the
        /// internet (the Redmi 9A, 2026-11-27: listed 2 s before a connection
        /// had a route). `u32::MAX`: never checked again.
        pub unchecked_looks: u32,
        /// The looks left before the Wi-Fi back is checked.
        pub unchecked_left: u32,
        /// Android never checks the phone's Wi-Fi for the internet, before the
        /// start too (a network whose check is blocked, still working).
        pub never_checked: bool,
        /// The tap waits this long with no word from this computer while no
        /// link is made, then ends by itself as NetTap does (`ALONE_MS`):
        /// airplane mode off first where the start had the tap guard it, then
        /// the port set back as told. None: the fake's tap never ends so.
        pub tap_alone: Option<Duration>,
        /// When the tap last heard from this computer.
        pub tap_heard: Option<Instant>,
        /// The tap has this computer's link.
        pub tap_linked: bool,
        /// Times the tap ended by itself, left alone.
        pub tap_ended_alone: u32,
        /// Words to the tap that were only to keep the tap ([`Gear::tap_touch`]).
        pub tap_touches: u32,
        /// Tap starts that still work; None for every one (a phone part that
        /// does not start again after the switch, for the failure paths).
        pub tap_starts_left: Option<u32>,
        /// A set back of the port (anything but the switch to sharing) is held
        /// up on the phone: sent, never answered, the port unchanged.
        pub holds_set_back: bool,
        /// Called once, at the next look at the phone's record of the sharing
        /// (a test's own moment in the middle of a start).
        pub at_record: Option<Box<dyn FnOnce() + Send>>,
        /// The phone refuses this many asks to turn airplane mode off.
        pub airplane_off_refused: u32,
        /// The phone's note on airplane mode ([`AIRPLANE_NOTE`]).
        pub note: Option<String>,
        /// The phone does not keep a note written.
        pub note_refused: bool,
        /// The phone does not say what its note is.
        pub note_unread: bool,
        /// The phone does not say what its USB port is set to.
        pub usb_unread: bool,
        /// The phone's own serial number (`ro.serialno`).
        pub serialno: Option<String>,
        /// The next read of the USB port says so on the first channel and
        /// waits on the second before it answers what it read (a test's
        /// moment in a recovery: the port read, airplane mode not off yet).
        pub usb_read_hold: Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>,
        /// Called once, at the next switch of the port to sharing, before the
        /// switch (a test's moment in a start: the networks seen off).
        pub at_switch_moment: Option<Box<dyn FnOnce() + Send>>,
        /// At the next airplane-off, another note takes the note's place.
        pub replace_note_at_airplane_off: Option<String>,
        /// The phone refuses this many asks to remove the note.
        pub clear_refused: u32,
        /// At each switch of the port to sharing: airplane mode on, and a note there.
        pub at_switch: Vec<(bool, bool)>,
        /// The phone does not say whether airplane mode is on.
        pub airplane_unread: bool,
        /// The VPN reads as off while airplane mode is on (a VPN app that
        /// lets its tunnel go with the phone's networks).
        pub vpn_off_in_airplane: bool,
        /// Printed before the note when the note is read (a warning of the
        /// phone's own in the answer, not in the note).
        pub note_read_noise: Option<String>,
        /// The phone has a note it does not read out (a file there, not readable).
        pub note_locked: bool,
        /// Called once, in the next removal of the note, between the phone's
        /// read of the note as the line asked for and the removal, which takes
        /// whatever note is there by then (the shell's `rm -f`): a test's own
        /// moment, outside the fake's lock.
        pub at_clear_moment: Option<Box<dyn FnOnce() + Send>>,
        /// The tap's note that it turned Wi-Fi off ([`WIFI_NOTE`]).
        pub wifi_note: Option<String>,
        /// The phone's Wi-Fi is off.
        pub wifi_off: bool,
        /// The phone does not say whether Wi-Fi is on.
        pub wifi_unread: bool,
        /// The phone refuses this many asks to turn Wi-Fi on.
        pub wifi_on_refused: u32,
    }

    /// The tap hears from this computer.
    fn heard(i: &mut Inner) {
        i.tap_heard = Some(Instant::now());
    }

    /// The tap's own wait ([`Inner::tap_alone`]): left alone too long with no
    /// link, the tap ends the way NetTap ends (`release`): the port set back
    /// first where told (on a phone whose adb service restarts with the port,
    /// the tap goes right there, the radios as they are); then, the port
    /// sharing no more, airplane mode off only while the note is still the
    /// start's line the tap was told, and the tap gone; the port still
    /// sharing, the tap holds, the sharing on it, whatever the phone's own
    /// networks read (only the port sharing no more lets the tap go).
    fn alone_check(i: &mut Inner, restarts_adb: bool) {
        let Some(limit) = i.tap_alone else { return };
        if !i.tap || i.tap_linked || i.tap_holding || i.tap_heard.is_none_or(|at| at.elapsed() < limit) {
            return;
        }
        i.calls.push("tap ended alone".into());
        i.tap_ended_alone += 1;
        if let Some(back) = i.keep.clone().filter(|b| !b.is_empty()) {
            change(i, format!("{back},adb"), restarts_adb);
            if restarts_adb {
                i.ours = false;
                return;
            }
        }
        if shares(&i.usb) {
            i.tap_holding = true;
            return;
        }
        if !shares(&i.usb) {
            if let Some(line) = i.tap_airplane.take() {
                if i.note.as_deref() == Some(line.as_str()) {
                    i.airplane = false;
                    i.unchecked_left = i.unchecked_looks;
                    i.note = None;
                }
            }
        }
        i.tap = false;
        i.net = false;
        if on_the_tap(i) {
            choose(i);
        }
        i.ours = false;
    }

    /// The fake phone's clock as its upstream record writes it.
    fn stamp(ms: u64) -> String {
        format!("2026-11-27T10:{:02}:{:02}.{:03}", ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    }

    /// The networks tethering could share by, the plain way.
    fn plain_of(i: &Inner) -> Vec<String> {
        if i.wifi_off || (i.airplane && !i.keeps_wifi) {
            Vec::new()
        } else {
            vec!["wifi".into()]
        }
    }

    /// Android's tethering takes `to` as its upstream: written in its record
    /// when it is a new one, as `dumpsys tethering` writes it.
    fn found(i: &mut Inner, to: Vec<String>) {
        if i.upstream != to {
            if !to.is_empty() {
                i.clock += 13;
                let at = stamp(i.clock);
                i.found.push((at, to.clone()));
            }
            i.upstream = to;
        }
        i.ours = shares(&i.usb) && i.upstream.iter().any(|f| the_taps(f));
    }

    /// Android's tethering picks an upstream, at one of the moments it does
    /// (the sharing starting, the quiet restart, the upstream lost, a network
    /// coming while it has none): the tap's test network where there is one
    /// (it is preferred), else the phone's own Wi-Fi, the plain way.
    fn choose(i: &mut Inner) {
        let to = if !shares(&i.usb) {
            Vec::new()
        } else if i.tap && i.net {
            vec!["testtun9".to_string()]
        } else if i.plain_at_start || !plain_of(i).is_empty() {
            vec!["wlan0".to_string()]
        } else {
            Vec::new()
        };
        found(i, to);
    }

    fn on_the_tap(i: &Inner) -> bool {
        i.upstream.iter().any(|f| the_taps(f))
    }

    /// How a phone takes a change of its USB port (`svc usb setFunctions`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum Takes {
        /// The port changes, and the phone says it is done.
        #[default]
        AtOnce,
        /// The port changes, and no answer comes: the change takes the adb
        /// link with it before the phone answers, and adb gives up.
        AnswerLost,
        /// The phone says it is done, and the port changes a moment later:
        /// the first reads still show the port as it was.
        Late,
        /// No answer, and the port stays as it was: the command was held up on
        /// the phone and never ran (made real on the Redmi 9A by stopping it).
        Stuck,
        /// The phone says it is done, and the port stays as it was. What the
        /// real gear made of a held-up command until 2026-11-27: adb's
        /// "no answer" was taken for "done".
        SaysDone,
        /// The phone says it is done, and the port lands on other functions
        /// than asked (a phone that maps one setting to another).
        Lands(&'static str),
        /// The phone says it is done, and the port reads with no functions
        /// for a moment ("adb") on its way to the ones asked.
        Passing,
    }

    pub const ADAPTER: u32 = 31;
    /// The phone of the tests, as adb and Windows' tree of devices name it.
    pub const PHONE: &str = "YPKRA6VS754L6XTO";
    /// The phone's USB tethering as this computer has it: the way out (the
    /// phone), and this computer's address and hardware address there (made up).
    pub const GATEWAY: Ipv4Addr = Ipv4Addr::new(192, 168, 152, 121);
    pub const PC_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 152, 47);
    pub const PC_MAC: adapters::Mac = [0x02, 0x00, 0x5e, 0x10, 0x01, 0x2f];

    /// This computer's adapter of the phone's tethering, with Windows' word on whose its device is.
    pub fn own_adapter_of(device: Option<&str>) -> Adapter {
        Adapter {
            index: ADAPTER,
            name: "Ethernet 10".into(),
            description: "Remote NDIS based Internet Sharing Device".into(),
            kind: adapters::Kind::UsbTether,
            up: true,
            ipv4: Some(PC_IP),
            gateway: Some(GATEWAY),
            mac: Some(PC_MAC),
            gateway_mac: None,
            device_serial: device.map(str::to_string),
        }
    }

    /// Another phone's USB tethering on this computer at the very same
    /// addresses (private addresses repeat): its device is that phone's.
    pub fn another_phones() -> Adapter {
        Adapter {
            index: 44,
            name: "Ethernet 9".into(),
            ipv4: Some(Ipv4Addr::new(192, 168, 152, 48)),
            mac: Some([0x02, 0x00, 0x5e, 0x10, 0x01, 0x30]),
            device_serial: Some("N550000000000000001".into()),
            ..own_adapter_of(None)
        }
    }

    /// A change of the port that shows: the tap goes with the adb service on
    /// a phone that restarts the service, and Android picks its upstream when
    /// the sharing starts (the tap's network, where there is one), or when the
    /// tap's network it shared by has gone.
    fn change(i: &mut Inner, to: String, restarts_adb: bool) {
        let was = shares(&i.usb);
        if restarts_adb {
            i.tap = false;
            i.net = false;
        }
        i.usb = to;
        if !shares(&i.usb) {
            found(i, Vec::new());
        } else if !was || (on_the_tap(i) && !(i.tap && i.net)) {
            choose(i);
        } else {
            let now = i.upstream.clone();
            found(i, now);
        }
    }

    impl Fake {
        /// `takes_restart` true stands for Android 11 to 15 (the quiet restart
        /// moves the upstream; sdk 30). False stands for Android 16 and later
        /// (sdk 36), where only the airplane blip moves it.
        pub fn new(usb: &str, restarts_adb: bool, takes_restart: bool) -> Arc<Fake> {
            let sdk = if takes_restart { 30 } else { 36 };
            let mut inner = Inner { usb: usb.into(), sdk, vpn: Some(false), serialno: Some(PHONE.into()), ..Inner::default() };
            // A port the person set to sharing shares the plain way already.
            if shares(usb) {
                choose(&mut inner);
            }
            Arc::new(Fake { restarts_adb, takes_restart, inner: Mutex::new(inner) })
        }
        /// The upstreams Android's tethering found, in order.
        pub fn found(&self) -> Vec<Vec<String>> {
            self.inner.lock().unwrap().found.iter().map(|(_, up)| up.clone()).collect()
        }
        /// Whether the sharing ever went the plain way, by the phone's own record.
        pub fn shared_plain(&self) -> bool {
            self.found().iter().any(|up| up.iter().any(|f| !the_taps(f)))
        }
        pub fn blipped(&self) -> u32 {
            self.inner.lock().unwrap().blipped
        }
        pub fn calls(&self) -> Vec<String> {
            self.inner.lock().unwrap().calls.clone()
        }
        pub fn usb(&self) -> String {
            self.inner.lock().unwrap().usb.clone()
        }
        /// The newest link ends by itself, as when the cable is pulled.
        pub fn end_link(&self) {
            let mut i = self.inner.lock().unwrap();
            if let Some(l) = i.links.last() {
                l.store(true, Ordering::SeqCst);
            }
            // The tap's own wait starts again, as NetTap's does when its link ends.
            i.tap_linked = false;
            heard(&mut i);
        }
        pub fn prefer(&self, other: Option<(u32, &str)>) {
            self.inner.lock().unwrap().first = other.map(|(i, n)| (i, n.to_string()));
        }
    }

    struct Link {
        ended: Arc<AtomicBool>,
        stopped: bool,
    }

    impl Carry for Link {
        fn ended(&self) -> bool {
            self.ended.load(Ordering::SeqCst)
        }
        fn counts(&self) -> (u64, u64) {
            (7, 1)
        }
        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    impl Gear for Fake {
        fn usb_state(&self, _serial: &str) -> Result<String, String> {
            let (answer, hold) = {
                let mut i = self.inner.lock().unwrap();
                alone_check(&mut i, self.restarts_adb);
                let answer = if i.away || i.usb_unread {
                    Err(format!("error: device '{PHONE}' not found"))
                } else {
                    if let Some((to, left)) = i.coming.take() {
                        if left == 0 {
                            change(&mut i, to, self.restarts_adb);
                        } else {
                            i.coming = Some((to, left - 1));
                        }
                    }
                    Ok(i.usb.clone())
                };
                (answer, i.usb_read_hold.take())
            };
            // A test's moment: the port read, the answer not given yet.
            if let Some((reached, go)) = hold {
                let _ = reached.send(());
                let _ = go.recv();
            }
            answer
        }
        fn set_usb(&self, _serial: &str, functions: &str) -> Result<(), String> {
            const NO_ANSWER: &str = "adb stopped responding after 8s";
            if functions == "rndis" {
                // A test's own moment, outside the fake's lock: the code it runs asks the fake again.
                let moment = self.inner.lock().unwrap().at_switch_moment.take();
                if let Some(moment) = moment {
                    moment();
                }
            }
            let slow = {
                let mut i = self.inner.lock().unwrap();
                alone_check(&mut i, self.restarts_adb);
                i.calls.push(format!("usb {functions}"));
                if functions == "rndis" {
                    let now = (i.airplane, i.note.is_some());
                    i.at_switch.push(now);
                }
                if i.away {
                    return Err(format!("error: device '{PHONE}' not found"));
                }
                if i.holds_set_back && functions != "rndis" {
                    return Err(NO_ANSWER.into());
                }
                i.slow_set
            };
            if !slow.is_zero() {
                thread::sleep(slow);
            }
            let mut i = self.inner.lock().unwrap();
            let to = if functions.is_empty() { "adb".to_string() } else { format!("{functions},adb") };
            match i.takes {
                Takes::AtOnce => {
                    change(&mut i, to, self.restarts_adb);
                    Ok(())
                }
                Takes::AnswerLost => {
                    change(&mut i, to, self.restarts_adb);
                    Err(NO_ANSWER.into())
                }
                Takes::Late => {
                    i.coming = Some((to, 3));
                    Ok(())
                }
                Takes::Stuck => Err(NO_ANSWER.into()),
                Takes::SaysDone => Ok(()),
                Takes::Lands(other) => {
                    change(&mut i, other.to_string(), self.restarts_adb);
                    Ok(())
                }
                Takes::Passing => {
                    change(&mut i, "adb".into(), self.restarts_adb);
                    i.coming = Some((to, 2));
                    Ok(())
                }
            }
        }
        fn phone_there(&self, _serial: &str) -> bool {
            !self.inner.lock().unwrap().away
        }
        fn adapters(&self) -> Vec<Adapter> {
            let i = self.inner.lock().unwrap();
            let mut all = i.others.clone();
            if shares(&i.usb) && !i.no_adapter {
                all.push(own_adapter_of((!i.nameless_device).then_some(PHONE)));
            }
            all
        }
        fn phone_says(&self, _serial: &str, _all: &[Adapter]) -> Option<PhoneSays> {
            let i = self.inner.lock().unwrap();
            if i.away {
                return None;
            }
            let sharing = shares(&i.usb);
            let mut holds = vec![("wlan0".to_string(), Ipv4Addr::new(192, 168, 2, 44))];
            if sharing {
                holds.push(("rndis0".to_string(), GATEWAY));
            }
            // This computer is next to the phone on the phone's tethering once Windows has the adapter up.
            let neighbours = (!i.hides_neighbours).then(|| {
                if sharing && !i.no_adapter {
                    vec![adapters::Neighbour { ip: PC_IP, interface: "rndis0".into(), mac: PC_MAC }]
                } else {
                    Vec::new()
                }
            });
            Some(PhoneSays { holds, neighbours, usb_shares: Some(sharing) })
        }
        fn tap_alive(&self, _serial: &str) -> bool {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            // The real question is a word to the tap ("P").
            if i.tap {
                heard(&mut i);
            }
            i.tap && i.net
        }
        fn tap_touch(&self, _serial: &str) -> bool {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            if !i.tap {
                return false;
            }
            i.tap_touches += 1;
            heard(&mut i);
            true
        }
        fn tap_start(&self, _serial: &str) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            i.calls.push("tap start".into());
            if let Some(left) = i.tap_starts_left.as_mut() {
                if *left == 0 {
                    return Err("the phone's tap did not start".into());
                }
                *left -= 1;
            }
            i.tap = true;
            i.tap_linked = false;
            heard(&mut i);
            Ok(())
        }
        fn tap_net(&self, _serial: &str) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            i.calls.push("tap net".into());
            if !i.tap {
                return Err("no tap".into());
            }
            heard(&mut i);
            i.net = true;
            // A network that comes while the sharing has none is picked.
            if shares(&i.usb) && i.upstream.is_empty() {
                choose(&mut i);
            }
            Ok(())
        }
        fn tap_keep(&self, _serial: &str, back: Option<&str>) {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            if i.tap {
                heard(&mut i);
            }
            i.keep = back.map(str::to_string);
        }
        fn tap_link(&self, _serial: &str, restart: bool, _relay_port: u16) -> Result<Box<dyn Carry>, String> {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            i.calls.push(format!("tap link restart={restart}"));
            if !i.tap {
                return Err("no tap".into());
            }
            i.tap_linked = true;
            i.net = true;
            if shares(&i.usb) && (i.upstream.is_empty() || (restart && self.takes_restart)) {
                // A network while the sharing has none, or the quiet restart (Android 11 to 15).
                choose(&mut i);
            }
            let ended = Arc::new(AtomicBool::new(false));
            i.links.push(ended.clone());
            Ok(Box::new(Link { ended, stopped: false }))
        }
        fn tap_stop(&self, _serial: &str) {
            let mut i = self.inner.lock().unwrap();
            // What the port is at that moment, for the order of the two.
            let call = format!("tap stop (usb {})", i.usb);
            i.calls.push(call);
            i.tap = false;
            i.net = false;
            i.tap_linked = false;
            i.tap_airplane = None;
            i.tap_holding = false;
            // The sharing loses the tap's network: Android picks again.
            if on_the_tap(&i) {
                choose(&mut i);
            }
            i.ours = false;
        }
        fn carried_through(&self, adapter: &Shared) -> bool {
            let i = self.inner.lock().unwrap();
            // Only the phone's own adapter leads to the phone's tap.
            i.ours && shares(&i.usb) && adapter.index == ADAPTER
        }
        fn airplane_blip(&self, _serial: &str) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            i.calls.push("airplane blip".into());
            i.blipped += 1;
            // With the phone's own networks off, the tap's test network is the only
            // one left for the sharing to pick, and the phone keeps it on their return.
            if !i.blip_fails {
                i.airplane = true;
                if !on_the_tap(&i) {
                    choose(&mut i);
                }
                i.airplane = false;
                if i.upstream.is_empty() {
                    choose(&mut i);
                }
            }
            Ok(())
        }
        fn android_sdk(&self, _serial: &str) -> Option<u32> {
            Some(self.inner.lock().unwrap().sdk)
        }
        fn networks(&self, _serial: &str) -> Option<Nets> {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            if i.away {
                return None;
            }
            // Asked of the tap where one runs ("V").
            if i.tap {
                heard(&mut i);
            }
            let vpn = i.vpn?;
            let plain = plain_of(&i);
            let checked = !i.never_checked && !plain.is_empty() && i.unchecked_left == 0;
            if !plain.is_empty() && i.unchecked_left > 0 && i.unchecked_left != u32::MAX {
                i.unchecked_left -= 1;
            }
            let ready = if checked { plain.clone() } else { Vec::new() };
            let vpn = vpn && !i.vpn_gone && !(i.vpn_off_in_airplane && i.airplane);
            Some(Nets { vpn, validated: !plain.is_empty(), plain, ready })
        }
        fn set_airplane(&self, _serial: &str, on: bool) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            i.calls.push(format!("airplane {}", if on { "on" } else { "off" }));
            if on && i.airplane_stuck {
                return Err("airplane mode still off after the phone was asked".into());
            }
            if !on && i.airplane_off_refused > 0 {
                i.airplane_off_refused -= 1;
                return Err("airplane mode still on after the phone was asked".into());
            }
            if !on {
                if let Some(other) = i.replace_note_at_airplane_off.take() {
                    i.note = Some(other);
                }
            }
            i.airplane = on;
            if on {
                if i.vpn_stays_away {
                    i.vpn_gone = true;
                }
                // The plain network the sharing went by has gone with the phone's networks.
                if !i.upstream.is_empty() && !on_the_tap(&i) {
                    choose(&mut i);
                }
            } else {
                // The phone's own networks are back, Wi-Fi not checked yet for a few looks.
                i.unchecked_left = i.unchecked_looks;
                if i.upstream.is_empty() {
                    // With the tap's preferred, nothing changes.
                    choose(&mut i);
                }
            }
            Ok(())
        }
        fn airplane(&self, _serial: &str) -> Option<bool> {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            (!i.away && !i.airplane_unread).then_some(i.airplane)
        }
        fn upstreams(&self, _serial: &str) -> Option<Upstreams> {
            // A test's own moment, outside the fake's lock: the code it calls asks the fake again.
            let moment = self.inner.lock().unwrap().at_record.take();
            if let Some(moment) = moment {
                moment();
            }
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            (!i.away).then(|| Upstreams { current: i.upstream.clone(), found: i.found.clone() })
        }
        fn phone_time(&self, _serial: &str) -> Option<String> {
            let mut i = self.inner.lock().unwrap();
            i.clock += 1;
            Some(stamp(i.clock))
        }
        fn tap_airplane(&self, _serial: &str, note: Option<&str>) {
            let mut i = self.inner.lock().unwrap();
            alone_check(&mut i, self.restarts_adb);
            if i.tap {
                heard(&mut i);
                i.tap_airplane = note.map(str::to_string);
            }
        }
        fn note_airplane(&self, _serial: &str, line: &str) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            i.calls.push("note airplane".into());
            if i.away || i.note_refused {
                return Err("the phone read the note back as ''".into());
            }
            i.note = Some(line.to_string());
            Ok(())
        }
        fn airplane_note(&self, _serial: &str) -> Result<Option<String>, String> {
            let i = self.inner.lock().unwrap();
            if i.note_locked && !i.away {
                Err(NOTE_NOT_READ_OUT.to_string())
            } else if i.away || i.note_unread {
                Err("no answer".to_string())
            } else {
                Ok(i.note.clone().map(|note| match &i.note_read_noise {
                    Some(noise) => format!("{noise}\n{note}"),
                    None => note,
                }))
            }
        }
        fn clear_airplane_note(&self, _serial: &str, line: &str) -> bool {
            let moment = {
                let mut i = self.inner.lock().unwrap();
                i.calls.push("clear note".into());
                if i.away || i.note_unread || i.note_locked {
                    return false;
                }
                if i.clear_refused > 0 {
                    i.clear_refused -= 1;
                    return false;
                }
                // Only the note asked for, as itself: another note, or none, is left.
                if i.note.as_deref() != Some(line) {
                    return true;
                }
                i.at_clear_moment.take()
            };
            if let Some(moment) = moment {
                moment();
            }
            // Read as the line asked for: the shell's `rm -f` takes whatever is there now.
            self.inner.lock().unwrap().note = None;
            true
        }
        fn wifi_note(&self, _serial: &str) -> Result<Option<String>, String> {
            let i = self.inner.lock().unwrap();
            if i.away || i.note_unread {
                Err("no answer".to_string())
            } else {
                Ok(i.wifi_note.clone())
            }
        }
        fn clear_wifi_note(&self, _serial: &str, line: &str) -> bool {
            let mut i = self.inner.lock().unwrap();
            i.calls.push("clear wifi note".into());
            if i.away || i.note_unread {
                return false;
            }
            if i.wifi_note.as_deref() == Some(line) {
                i.wifi_note = None;
            }
            true
        }
        fn set_wifi(&self, _serial: &str, on: bool) -> Result<(), String> {
            let mut i = self.inner.lock().unwrap();
            i.calls.push(format!("wifi {}", if on { "on" } else { "off" }));
            if on && i.wifi_on_refused > 0 {
                i.wifi_on_refused -= 1;
                return Err("Wi-Fi still off after the phone was asked".into());
            }
            i.wifi_off = !on;
            Ok(())
        }
        fn wifi(&self, _serial: &str) -> Option<bool> {
            let i = self.inner.lock().unwrap();
            (!i.away && !i.wifi_unread).then_some(!i.wifi_off)
        }
        fn serial_number(&self, _serial: &str) -> Option<String> {
            self.inner.lock().unwrap().serialno.clone()
        }
        fn first_choice(&self) -> Option<(u32, String)> {
            let i = self.inner.lock().unwrap();
            Some(i.first.clone().unwrap_or((ADAPTER, "Ethernet 10".into())))
        }
        fn forget_names(&self) {
            self.inner.lock().unwrap().forgot += 1;
        }
    }

    /// The tests of this file and the tab's own share the one state: one at a time.
    pub fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Everything back to nothing, with `gear` (or none) to work with.
    pub fn fresh(gear: Option<Arc<Fake>>) {
        set_gear(None);
        {
            let mut s = state();
            s.number += 1;
            s.run = Run::Off;
            s.enabled = false;
            s.want = None;
            s.switched = None;
            s.ended = (0, 0);
            s.pending = None;
            s.blips = false;
            s.refused = None;
            s.protected = None;
            s.rested = 0;
            s.airplane_left = None;
            s.note_left = None;
        }
        recoveries().clear();
        set_gear(gear.map(|g| g as Arc<dyn Gear>));
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{alone, another_phones, fresh, Fake, Takes, ADAPTER, PHONE};
    use super::*;

    const FIRST: u64 = 9_000_001;
    const NEXT: u64 = 9_000_002;

    fn want(session: u64, carry: bool) -> Option<Want> {
        Some(Want { session, relay_port: 47610, carry, serial: PHONE.into() })
    }

    fn until(what: &str, mut so: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !so() {
            assert!(Instant::now() < end, "never: {what} (state {})", status().state);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Looks as the tab's own thread does, until `so`.
    fn looking(enabled: bool, w: Option<Want>, what: &str, mut so: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            reconcile(enabled, w.clone());
            if so() {
                return;
            }
            assert!(Instant::now() < end, "never: {what} (state {}, why {:?})", status().state, status().why);
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn on() -> bool {
        status().state == "on"
    }

    #[test]
    fn a_phone_that_restarts_adb_gets_its_port_switched_then_the_tap_and_the_sharing_started_again() {
        let _alone = alone();
        // A Redmi 9A, as seen for real: the tap started before the switch goes with the phone's adb service.
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(phone.calls(), ["tap start", "tap net", "usb rndis", "tap start", "tap link restart=true"]);
        let s = status();
        assert_eq!((s.first, s.other, s.carried, s.refused), (true, None, 7, 1));
        assert!(!s.blips, "Android 11 to 15 move the sharing quietly, with no network blink");
        assert!(!phone.calls().contains(&"airplane blip".to_string()));
        assert!(carrying());
        // What the tap sets the port back to, should the app go away without a word.
        assert_eq!(phone.inner.lock().unwrap().keep.as_deref(), Some("mtp"));

        // The session ends: the engine stops, the port goes back FIRST (so the
        // port never shares with no tap over it), then the tap is told to stop.
        rest(FIRST);
        assert_eq!(status().state, "off");
        assert_eq!(phone.usb(), "mtp,adb");
        assert_eq!(&phone.calls()[5..], ["usb mtp", "tap stop (usb mtp,adb)"]);
        assert_eq!(phone.inner.lock().unwrap().forgot, 1);
        assert!(!carrying());
    }

    #[test]
    fn a_phone_whose_adb_lives_through_the_switch_keeps_the_tap_and_is_asked_for_no_restart() {
        let _alone = alone();
        // The tap is there before the sharing starts, so Android takes the tap's network at once: any Android.
        let phone = Fake::new("adb", false, false);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(phone.calls(), ["tap start", "tap net", "usb rndis", "tap link restart=false"]);
        rest(FIRST);
        assert_eq!(phone.usb(), "adb");
    }

    #[test]
    fn an_android_16_phone_is_brought_on_with_the_airplane_blip() {
        let _alone = alone();
        // Restarts adb at the switch (the tap dies), and the quiet restart is a
        // no-op (Android 16): the phone's networks off and on move the sharing over.
        let phone = Fake::new("mtp,adb", true, false);
        fresh(Some(phone.clone()));
        assert!(blips_for(PHONE), "the page is warned this phone's network will blink");
        looking(true, want(FIRST, true), "on", on);
        assert!(phone.calls().contains(&"airplane blip".to_string()), "{:?}", phone.calls());
        assert_eq!(phone.blipped(), 1);
        assert!(status().blips);
        assert!(carrying());
        rest(FIRST);
        assert_eq!(status().state, "off");
        assert_eq!(phone.usb(), "mtp,adb");
        assert!(!carrying());
    }

    #[test]
    fn on_android_15_and_earlier_a_failure_to_move_the_sharing_is_not_sprung_with_an_airplane_blip() {
        let _alone = alone();
        // Android 15 (sdk 35): the quiet restart is the way there, and here it does
        // not move the sharing (stands for the wrong phone's adapter, say). The
        // airplane blink, which the page would not have warned about on this
        // version, is not done; it is a plain failure.
        let phone = Fake::new("mtp,adb", true, false);
        phone.inner.lock().unwrap().sdk = 35;
        fresh(Some(phone.clone()));
        assert!(!blips_for(PHONE), "no blink warning on Android 15");
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_PASSED));
        assert_eq!(phone.blipped(), 0, "no airplane blink on Android 15");
        assert!(!status().blips);
        assert_eq!(phone.usb(), "mtp,adb", "the port is not left sharing");
        rest(FIRST);
    }

    #[test]
    fn a_blip_that_does_not_move_the_sharing_is_a_failure_that_leaves_nothing_sharing() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, false);
        phone.inner.lock().unwrap().blip_fails = true;
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_PASSED));
        assert_eq!(phone.blipped(), 1, "the blip was tried once");
        assert_eq!(phone.usb(), "mtp,adb", "the port is not left sharing the plain way");
        assert!(!phone.inner.lock().unwrap().tap, "the tap is taken down");
        assert!(!carrying());
        // Not tried again for the same session by itself.
        let calls = phone.calls().len();
        for _ in 0..20 {
            reconcile(true, want(FIRST, true));
        }
        assert_eq!(phone.calls().len(), calls);
        // The person asks again: tried again.
        again();
        looking(true, want(FIRST, true), "failed again", || status().state == "failed" && phone.calls().len() > calls);
        rest(FIRST);
    }

    #[test]
    fn a_port_the_person_set_to_sharing_is_used_and_left_sharing() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(phone.calls(), ["tap start", "tap link restart=true"]);
        assert_eq!(phone.inner.lock().unwrap().keep, None, "the tap sets back nothing the app did not switch");
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb");
        // The person's own sharing goes on as the person set it, the plain way.
        assert_eq!(&phone.calls()[2..], ["tap stop (usb rndis,adb)"]);
    }

    #[test]
    fn a_port_already_sharing_on_android_16_is_used_and_moved_over_with_the_blip() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", false, false);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(phone.calls(), ["tap start", "tap link restart=true", "airplane blip"]);
        assert_eq!(phone.inner.lock().unwrap().keep, None, "nothing the app switched to set back");
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb", "the port the person had sharing is sharing again");
    }

    #[test]
    fn a_phone_over_wifi_is_said_to_need_the_cable_and_nothing_is_touched() {
        let _alone = alone();
        let phone = Fake::new("adb", false, true);
        fresh(Some(phone.clone()));
        let w = Some(Want { session: FIRST, relay_port: 47610, carry: true, serial: "adb-RFCY10FRKBK-ZPmlIl._adb-tls-connect._tcp".into() });
        looking(true, w, "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_CABLE));
        assert_eq!(phone.calls(), ["tap stop (usb adb)"], "only the taking down, which finds nothing");
        rest(FIRST);
    }

    #[test]
    fn the_switch_turned_off_and_a_session_that_waits_take_the_tap_down_and_set_the_port_back() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        // The session waits for the phone: nothing is left sharing the plain way.
        reconcile(true, want(FIRST, false));
        assert_eq!(status().state, "off");
        assert_eq!(phone.usb(), "mtp,adb");
        // The phone is back: up again.
        looking(true, want(FIRST, true), "on again", on);
        assert_eq!(phone.usb(), "rndis,adb");
        // The switch turned off in Settings.
        reconcile(false, want(FIRST, true));
        assert_eq!(status().state, "off");
        assert_eq!(phone.usb(), "mtp,adb");
        for _ in 0..10 {
            reconcile(false, want(FIRST, true));
        }
        assert_eq!(status().state, "off");
        rest(FIRST);
    }

    #[test]
    fn a_link_that_ends_by_itself_is_made_again_and_given_up_after_three_times() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        for time in 1..=TRIES {
            looking(true, want(FIRST, true), "on", on);
            phone.end_link();
            reconcile(true, want(FIRST, true));
            if time < TRIES {
                assert_ne!(status().state, "failed", "after {time}");
            }
        }
        assert_eq!(status().state, "failed");
        assert_eq!(status().why.as_deref(), Some(LINK_ENDED));
        assert_eq!(phone.usb(), "mtp,adb");
        rest(FIRST);
    }

    #[test]
    fn another_network_windows_prefers_is_named_and_nothing_is_called_carried() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        phone.prefer(Some((7, "Ethernet 2")));
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        let s = status();
        assert_eq!((s.first, s.other.as_deref()), (false, Some("Ethernet 2")));
        assert!(!carrying(), "programs that ignore the proxy setting leave by the other network");
        // The other network goes away (its cable pulled): seen at the next look.
        phone.prefer(None);
        looking(true, want(FIRST, true), "first", || status().first);
        assert!(carrying());
        assert_eq!(ADAPTER, 31);
        rest(FIRST);
    }

    #[test]
    fn the_port_switched_before_the_session_starts_is_held_for_the_session_then_goes_back_at_the_end() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        begin(FIRST);
        assert_eq!(phone.usb(), "rndis,adb");
        assert_eq!(phone.calls(), ["tap start", "tap net", "usb rndis"]);
        // The relay is not up yet, so the session calls for nothing. The look
        // must NOT set the port back: it is the starting session's.
        for _ in 0..10 {
            reconcile(true, None);
        }
        assert_eq!(phone.usb(), "rndis,adb", "the port is held for the starting session, not set back");
        // The session's relay is up and it goes on: the port is used, not switched again.
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(&phone.calls()[3..], ["tap start", "tap link restart=true"]);
        rest(FIRST);
        assert_eq!(phone.usb(), "mtp,adb");

        // A start that fails before the session is on: the port goes back all the same.
        begin(NEXT);
        assert_eq!(phone.usb(), "rndis,adb");
        rest(NEXT);
        assert_eq!(phone.usb(), "mtp,adb");

        // With the switch off, or over Wi-Fi, nothing is switched.
        let calls = phone.calls().len();
        before_start(false, FIRST, PHONE, "the phone", &|_| {});
        before_start(true, FIRST, "192.168.2.40:5555", "the phone", &|_| {});
        assert_eq!(phone.calls().len(), calls);
    }

    #[test]
    fn a_session_that_ends_while_the_tap_is_on_its_way_leaves_nothing_set_up() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        reconcile(true, want(FIRST, true));
        rest(FIRST);
        // Whatever the start had done by then is undone by the start itself or by the end.
        until("nothing left", || phone.usb() == "mtp,adb" && !phone.inner.lock().unwrap().tap && status().state == "off");
        thread::sleep(Duration::from_millis(60));
        assert_eq!(phone.usb(), "mtp,adb");
        assert_eq!(status().state, "off");
    }

    #[test]
    fn with_nothing_to_work_with_the_switch_is_not_offered() {
        let _alone = alone();
        fresh(None);
        assert!(!status().supported);
        reconcile(true, want(FIRST, true));
        assert_eq!(status().state, "off");
    }

    /// The adapter the session carries every program over, while on.
    fn carried_over() -> Option<u32> {
        match &state().run {
            Run::Up(up) => Some(up.adapter.index),
            _ => None,
        }
    }

    fn stops(phone: &Fake) -> Vec<String> {
        phone.calls().into_iter().filter(|c| c.starts_with("tap stop")).collect()
    }

    fn sets_back(phone: &Fake) -> usize {
        phone.calls().iter().filter(|c| c.as_str() == "usb mtp").count()
    }

    // The audit of 2026-11-27 (15:11), first finding: an adb "no answer" was
    // taken for the USB port set back.

    /// The record of what to set the port back to went, and the tap was
    /// stopped, while the phone still shared. Here the phone calls the set back
    /// done (what the real gear made of a held-up command until then) and the
    /// port still shares: the port is read back first, so the record and the
    /// tap stay. Once the phone takes the change, the next looks set the port
    /// back, and only then is the tap stopped.
    #[test]
    fn a_set_back_called_done_while_the_port_still_shares_keeps_the_record_and_the_tap() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::SaysDone;
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb", "the port still shares");
        assert_eq!(stops(&phone), Vec::<String>::new(), "no tap stopped while the port shares: {:?}", phone.calls());
        assert!(state().switched.is_some(), "what to set the port back to is kept");
        phone.inner.lock().unwrap().takes = Takes::AtOnce;
        looking(true, None, "the port set back", || phone.usb() == "mtp,adb" && state().switched.is_none());
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"]);
    }

    /// The other way round, as a phone that restarts its adb service at the
    /// change does: the set back takes, and its answer is lost with the adb
    /// link. What the port reads counts: the record goes, the port was set
    /// back once, and the tap is stopped with the port reading as before.
    #[test]
    fn a_set_back_whose_answer_is_lost_counts_by_what_the_port_reads() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::AnswerLost;
        rest(FIRST);
        assert_eq!(phone.usb(), "mtp,adb");
        assert!(state().switched.is_none(), "the port reads as it was: nothing is left to set back");
        assert_eq!(sets_back(&phone), 1, "{:?}", phone.calls());
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"]);
    }

    /// A change that shows a moment after the phone answered: the port is read
    /// again until it does, and the tap is stopped only after.
    #[test]
    fn a_set_back_that_shows_late_is_waited_for_before_the_tap_is_stopped() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", false, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::Late;
        rest(FIRST);
        // The order first: the tap was stopped with the port reading as before, not while it still shared.
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"], "{:?}", phone.calls());
        assert_eq!(phone.usb(), "mtp,adb");
        assert!(state().switched.is_none());
    }

    /// A command held up on the phone: no answer, and the port still shares.
    /// The record and the tap stay, the looks after try again a little later
    /// rather than at every look, and the port is set back once the phone takes it.
    #[test]
    fn a_set_back_with_no_answer_that_did_not_take_is_tried_again_a_little_later() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::Stuck;
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb");
        assert!(state().switched.is_some());
        assert_eq!(stops(&phone), Vec::<String>::new(), "{:?}", phone.calls());
        let tried = sets_back(&phone);
        for _ in 0..5 {
            reconcile(true, None);
        }
        assert_eq!(sets_back(&phone), tried, "not tried again at every look: {:?}", phone.calls());
        phone.inner.lock().unwrap().takes = Takes::AtOnce;
        looking(true, None, "the port set back", || phone.usb() == "mtp,adb" && state().switched.is_none());
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"]);
    }

    // The user's request of 2026-11-27 evening: with the phone's VPN on, the
    // start turns the phone's networks off, so the sharing never goes the
    // plain way (around the VPN) from the moment it comes up; with the VPN
    // off, the start stays quiet; and a start that cannot be shown protected
    // leaves Every program off for the session, saying why.

    /// The session's start, as the tab makes it: the port switched before the relay starts.
    fn begin(session: u64) {
        before_start(true, session, PHONE, "the phone", &|_| {});
    }

    fn a_phone_with_its_vpn(on: Option<bool>, restarts_adb: bool, android_15_or_older: bool) -> Arc<Fake> {
        let phone = Fake::new("mtp,adb", restarts_adb, android_15_or_older);
        phone.inner.lock().unwrap().vpn = on;
        phone
    }

    fn at(calls: &[String], call: &str) -> usize {
        calls.iter().position(|c| c == call).unwrap_or_else(|| panic!("no {call:?} in {calls:?}"))
    }

    /// The Redmi 9A's kind of phone (Android 11, adb restarts at the switch,
    /// so a tap started before the switch dies with it), its VPN on.
    #[test]
    fn a_vpn_sessions_start_never_shares_the_plain_way() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.shared_plain(), "the phone's own record of the sharing: {:?}", phone.found());
        let calls = phone.calls();
        assert!(at(&calls, "airplane on") < at(&calls, "usb rndis"), "the networks off before the port shares: {calls:?}");
        assert!(at(&calls, "usb rndis") < at(&calls, "airplane off"), "{calls:?}");
        assert!(!phone.inner.lock().unwrap().airplane, "airplane mode is off again");
        assert!(phone.inner.lock().unwrap().tap_airplane.is_none(), "the tap was told airplane mode is off again");
        assert!(status().blips, "the page was told the start interrupts the phone's networks");
        rest(FIRST);
        assert_eq!(phone.usb(), "mtp,adb");
    }

    /// The same with "Every program" turned on while the session is on: the
    /// start of the sharing is the same moment, and as protected.
    #[test]
    fn a_vpn_session_switched_on_midway_never_shares_the_plain_way() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        assert!(!phone.inner.lock().unwrap().airplane);
        rest(FIRST);
    }

    /// Android 16: the quiet restart is gone, and the start with the networks
    /// off moves the sharing over by itself: one interruption, not two.
    #[test]
    fn a_vpn_session_on_android_16_has_one_interruption_and_never_shares_the_plain_way() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, false);
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        let calls = phone.calls();
        assert_eq!(calls.iter().filter(|c| c.as_str() == "airplane on").count(), 1, "{calls:?}");
        assert_eq!(phone.blipped(), 0, "no second interruption after the start: {calls:?}");
        rest(FIRST);
    }

    /// The VPN off: the quiet start, as before (no network blink on Android 11 to 15).
    #[test]
    fn a_phone_with_its_vpn_off_starts_quietly() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(false), true, true);
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.calls().iter().any(|c| c.starts_with("airplane")), "{:?}", phone.calls());
        assert!(!status().blips);
        rest(FIRST);
    }

    /// The phones' own answers, as the two test phones gave them on
    /// 2026-11-27: the Redmi 9A (Android 11; MIUI prints a warning of its own
    /// first) and the DOOGEE N55 (Android 16).
    #[test]
    fn the_phones_answers_about_its_networks_and_its_sharing_are_read() {
        let miui = "java.io.FileNotFoundException: /data/system/theme_config/theme_compatibility.xml: open failed: ENOENT (No such file or directory)\n\tat libcore.io.IoBridge.open(IoBridge.java:492)\nOK vpn=0 validated=1 plain=wifi\n";
        assert_eq!(nets_in(miui), Some(Nets { vpn: false, validated: true, plain: vec!["wifi".into()], ready: vec![] }));
        assert_eq!(
            nets_in("OK vpn=0 validated=1 plain=cellular,wifi"),
            Some(Nets { vpn: false, validated: true, plain: vec!["cellular".into(), "wifi".into()], ready: vec![] })
        );
        assert_eq!(nets_in("OK vpn=1 validated=0 plain=-"), Some(Nets { vpn: true, validated: false, plain: vec![], ready: vec![] }));
        // The phone's part of 2026-11-27 night on: which of them Android has checked for the internet.
        assert_eq!(
            nets_in("OK vpn=1 validated=1 plain=wifi ready=-"),
            Some(Nets { vpn: true, validated: true, plain: vec!["wifi".into()], ready: vec![] })
        );
        assert_eq!(
            nets_in("OK vpn=1 validated=1 plain=wifi,cellular ready=cellular"),
            Some(Nets { vpn: true, validated: true, plain: vec!["wifi".into(), "cellular".into()], ready: vec!["cellular".into()] })
        );
        assert_eq!(nets_in("ER the phone gave the tap no Context"), None);
        assert_eq!(nets_in(""), None);
        let a11 = "    Current upstream interface(s): [testtun13]\n    2026-11-27T16:29:39.740 - Found upstream interface(s): [wlan0]\n    2026-11-27T16:29:43.874 - Found upstream interface(s): [testtun13]\n";
        let up = upstreams_in(a11).unwrap();
        assert_eq!(up.current, ["testtun13"]);
        assert_eq!(up.found.len(), 2);
        let after: Vec<Vec<String>> = up.found_since("2026-11-27T16:29:40.000").map(|(_, i)| i.clone()).collect();
        assert_eq!(after, [vec!["testtun13".to_string()]]);
        let a16 = "    Current upstream interface(s): null\n    2026-11-27T00:16:20.518379 - Found upstream interface(s): [seth_lte0,v4-seth_lte0]\n";
        let up = upstreams_in(a16).unwrap();
        assert!(up.current.is_empty());
        assert_eq!(up.found, [("2026-11-27T00:16:20.518".to_string(), vec!["seth_lte0".to_string(), "v4-seth_lte0".to_string()])]);
        assert_eq!(upstreams_in("no such thing"), None);
        assert!(the_taps("testtun13") && !the_taps("wlan0") && !the_taps("seth_lte0") && !the_taps("v4-testtun"));
    }

    /// What the page is told before a start: with the VPN on the phone's
    /// networks go off for a moment, on Android 16 too, and a phone that does
    /// not say about its VPN is said not to.
    #[test]
    fn the_page_is_told_before_the_start_whether_the_phones_networks_go_off() {
        let _alone = alone();
        for (vpn, android_15_or_older, blip) in [
            (Some(true), true, Some("vpn")),
            (Some(true), false, Some("vpn")),
            (Some(false), true, None),
            (Some(false), false, Some("android16")),
            (None, true, None),
            (None, false, None),
        ] {
            let phone = a_phone_with_its_vpn(vpn, true, android_15_or_older);
            fresh(Some(phone.clone()));
            assert_eq!(start_for(PHONE), EveryStart { blip, vpn }, "vpn {vpn:?}, Android 15 or older: {android_15_or_older}");
            assert!(phone.calls().is_empty(), "asking changes nothing: {:?}", phone.calls());
        }
    }

    /// The phone keeps Wi-Fi on with airplane mode on: the sharing could go
    /// around the VPN at the start, so the port is not switched at all.
    #[test]
    fn a_phone_that_keeps_wifi_on_in_airplane_mode_is_not_brought_over() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().keeps_wifi = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let why = status().why.unwrap_or_default();
        assert!(why.contains("Wi-Fi"), "{why}");
        assert!(!phone.calls().iter().any(|c| c == "usb rndis"), "the port never switched: {:?}", phone.calls());
        assert!(!phone.inner.lock().unwrap().airplane, "airplane mode off again");
        assert!(!phone.inner.lock().unwrap().tap);
        assert!(!phone.shared_plain());
        rest(FIRST);
    }

    /// Android shares by a plain network all the same: seen in its own
    /// record, the port goes back at once, and every program stays off.
    #[test]
    fn a_sharing_that_goes_the_plain_way_all_the_same_is_taken_down() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().plain_at_start = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("wlan0"), "{:?}", status().why);
        assert_eq!(phone.usb(), "mtp,adb", "the port went back");
        assert!(!phone.inner.lock().unwrap().airplane);
        rest(FIRST);
    }

    /// The phone does not say whether its VPN is on: nothing is switched, no
    /// network blinks, and every program stays off for the session.
    #[test]
    fn a_phone_that_does_not_say_whether_its_vpn_is_on_is_not_brought_over() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(None, true, true);
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("VPN"), "{:?}", status().why);
        assert!(!phone.calls().iter().any(|c| c == "usb rndis" || c.starts_with("airplane")), "{:?}", phone.calls());
        rest(FIRST);
    }

    /// Airplane mode does not turn on: nothing is switched.
    #[test]
    fn airplane_mode_that_does_not_turn_on_leaves_every_program_off() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().airplane_stuck = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("airplane"), "{:?}", status().why);
        assert!(!phone.calls().iter().any(|c| c == "usb rndis"), "{:?}", phone.calls());
        rest(FIRST);
    }

    /// The VPN does not come back once the phone's networks are on again:
    /// every program would go around it, so it is not brought over.
    #[test]
    fn a_vpn_that_does_not_come_back_leaves_every_program_off() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().vpn_stays_away = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("VPN"), "{:?}", status().why);
        assert_eq!(phone.usb(), "mtp,adb", "the port went back");
        assert!(!phone.inner.lock().unwrap().airplane, "airplane mode off again");
        assert!(!phone.inner.lock().unwrap().tap);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        rest(FIRST);
    }

    /// The Redmi 9A on 2026-11-27 at 22:03: once airplane mode was off, the
    /// phone listed its Wi-Fi again 2 s before the Wi-Fi had a route, the
    /// start went on, and the session's first connection through the phone
    /// failed ("no route to the address"). The start waits until Android has
    /// checked the phone's Wi-Fi for the internet again, as before the start.
    #[test]
    fn a_vpn_sessions_start_waits_until_the_phones_wifi_works_again() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().unchecked_looks = 3;
        fresh(Some(phone.clone()));
        begin(FIRST);
        let left = phone.inner.lock().unwrap().unchecked_left;
        assert_eq!(left, 0, "the start went on with the phone's Wi-Fi listed and not yet working");
        let protected = state().protected;
        assert_eq!(protected, Some(FIRST), "the start was finished");
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        assert!(!phone.inner.lock().unwrap().airplane);
        rest(FIRST);
    }

    /// A phone whose Wi-Fi Android never checks for the internet (a network
    /// where the check is blocked, the internet working all the same): the
    /// start does not wait for a check that never comes.
    #[test]
    fn a_phone_whose_wifi_android_never_checks_still_gets_the_protected_start() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().never_checked = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        let protected = state().protected;
        assert_eq!(protected, Some(FIRST), "the start was finished: {:?}", status().why);
        looking(true, want(FIRST, true), "on", on);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        assert!(!phone.inner.lock().unwrap().airplane);
        rest(FIRST);
    }

    /// Android does not check the phone's Wi-Fi again after airplane mode (a
    /// Wi-Fi back and not working): every program stays off for the session,
    /// saying so, and nothing is left sharing.
    #[test]
    fn a_phones_wifi_that_does_not_work_again_after_airplane_mode_leaves_every_program_off() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().unchecked_looks = u32::MAX;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let why = status().why.unwrap_or_default();
        assert!(why.contains("Wi-Fi on the phone did not get back on the internet"), "{why}");
        assert_eq!(phone.usb(), "mtp,adb", "the port went back");
        assert!(!phone.inner.lock().unwrap().airplane, "airplane mode off again");
        assert!(!phone.inner.lock().unwrap().tap);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        rest(FIRST);
    }

    // The audit of 2026-11-28 09:51: the tap's own 20 s wait during a slow
    // start, a port sharing before the start, and airplane mode turned off by a
    // called-off start while the port still shared.

    /// The fake's tap waits this long alone, as NetTap waits 20 s: 25 of the
    /// keeper's words in that time. 150 ms was too few under the whole set's
    /// load (2026-11-28: 5 of 30 runs had the keeper's thread late by more
    /// than 150 ms, none of 40 runs of the test alone).
    const TAP_ALONE: Duration = Duration::from_millis(500);

    /// After the start with the networks off, the session's relay starts and
    /// its first connection through the phone is tried again for up to 20 s
    /// before the session's link to the tap is made: longer than the tap
    /// waits with no word from this computer (NetTap's `ALONE_MS`, 20 s), and
    /// a tap that ends then sets the port back in the middle of the start. The
    /// tap is kept with a word every few seconds until the link is made, and
    /// no longer.
    #[test]
    fn a_slow_start_keeps_the_phones_tap_until_the_link_is_made() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().tap_alone = Some(TAP_ALONE);
        fresh(Some(phone.clone()));
        begin(FIRST);
        // The relay's start and the session's first connection, slow: four times the tap's wait.
        thread::sleep(TAP_ALONE * 4);
        looking(true, want(FIRST, true), "on", on);
        let calls = phone.calls();
        assert_eq!(phone.inner.lock().unwrap().tap_ended_alone, 0, "the tap ended in the middle of the start: {calls:?}");
        assert_eq!(calls.iter().filter(|c| c.as_str() == "airplane on").count(), 1, "one interruption: {calls:?}");
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        // The link made: the tap is not kept any more by the start.
        let touched = phone.inner.lock().unwrap().tap_touches;
        assert!(touched > 0, "the tap was kept with a word");
        thread::sleep(KEEP_TAP * 8);
        assert_eq!(phone.inner.lock().unwrap().tap_touches, touched, "kept after the link was made");
        rest(FIRST);
    }

    /// The person's own USB tethering on before the session, the phone's VPN
    /// on: the sharing went by Wi-Fi meanwhile, around the VPN, and nothing
    /// the start does can undo that. Every program stays off for the session,
    /// saying so, and nothing on the phone is changed.
    #[test]
    fn a_vpn_session_on_a_port_sharing_before_the_start_leaves_every_program_off() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        phone.inner.lock().unwrap().vpn = Some(true);
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let why = status().why.unwrap_or_default();
        assert!(why.contains("sharing before the start"), "{why}");
        let calls = phone.calls();
        assert!(!calls.iter().any(|c| c.starts_with("airplane") || c.starts_with("usb ") || c.starts_with("tap")), "nothing changed on the phone: {calls:?}");
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb", "the person's own sharing is left as the person set it");
    }

    /// The same port with "Every program" turned on while the session is on:
    /// not taken over either.
    #[test]
    fn a_port_sharing_before_with_the_vpn_on_is_not_taken_midway() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        phone.inner.lock().unwrap().vpn = Some(true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("sharing before the start"), "{:?}", status().why);
        let calls = phone.calls();
        assert!(!calls.iter().any(|c| c.starts_with("tap start") || c.starts_with("tap link") || c.starts_with("usb ") || c.starts_with("airplane")), "{calls:?}");
        rest(FIRST);
        assert_eq!(phone.usb(), "rndis,adb");
    }

    /// The start is called off after the port shares (the phone's part does
    /// not start again after the switch), and the port's set back is held up:
    /// airplane mode stays on until the port reads as set back, so the
    /// phone's networks never come back under a sharing with nothing of the
    /// app's on it. The look tries the set back again while Every program is
    /// off for the session, and airplane mode goes off after, tried again
    /// where the phone refuses the first time.
    #[test]
    fn a_start_called_off_with_the_port_still_sharing_keeps_airplane_mode_on_until_the_port_is_back() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.tap_starts_left = Some(1);
            i.holds_set_back = true;
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        {
            let i = phone.inner.lock().unwrap();
            assert!(shares(&i.usb), "the set back is held up");
            assert!(i.airplane, "airplane mode on while the port still shares: {:?}", i.calls);
        }
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().contains("did not start"), "{:?}", status().why);
        {
            let mut i = phone.inner.lock().unwrap();
            i.holds_set_back = false;
            i.airplane_off_refused = 1;
        }
        looking(true, want(FIRST, true), "the port back, airplane mode off after", || {
            let i = phone.inner.lock().unwrap();
            !shares(&i.usb) && !i.airplane
        });
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        let calls = phone.calls();
        let last_set_back = calls.iter().rposition(|c| c == "usb mtp").unwrap();
        let first_off = at(&calls, "airplane off");
        assert!(last_set_back < first_off, "the port back before airplane mode off: {calls:?}");
        assert!(state().airplane_left.is_none());
        rest(FIRST);
    }

    /// The session ends with the sharing on the tap's network and airplane
    /// mode still on, and the port's set back is held up: airplane mode goes
    /// off at once all the same, since the tap's network holds the sharing
    /// while the tap runs; the port goes back once the set back takes.
    #[test]
    fn a_start_called_off_with_the_sharing_on_the_tap_turns_airplane_mode_off_at_once() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        let held = phone.clone();
        // The moment: the start reads the phone's record, the sharing on the tap's network.
        phone.inner.lock().unwrap().at_record = Some(Box::new(move || {
            held.inner.lock().unwrap().holds_set_back = true;
            rest(FIRST);
        }));
        fresh(Some(phone.clone()));
        begin(FIRST);
        {
            let i = phone.inner.lock().unwrap();
            assert!(shares(&i.usb), "the set back is held up");
            assert!(!i.airplane, "airplane mode off at once: {:?}", i.calls);
            assert!(i.tap, "the tap kept while the port shares");
        }
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        assert!(state().airplane_left.is_none());
        phone.inner.lock().unwrap().holds_set_back = false;
        looking(true, None, "the port back", || !shares(&phone.usb()));
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        assert!(!phone.inner.lock().unwrap().tap, "the tap stopped once the port is back");
    }

    /// The start is called off before the port was switched (Wi-Fi kept on in
    /// airplane mode), and the phone refuses the first ask to turn airplane
    /// mode off again: the look asks again a little later, so the phone is
    /// not left in airplane mode.
    #[test]
    fn a_refused_airplane_off_after_a_called_off_start_is_tried_again() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.keeps_wifi = true;
            i.airplane_off_refused = 1;
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        assert!(phone.inner.lock().unwrap().airplane, "the phone refused the first ask");
        looking(true, want(FIRST, true), "airplane mode off", || !phone.inner.lock().unwrap().airplane);
        assert_eq!(status().state, "failed", "Every program off for the session, with the reason");
        assert!(!phone.calls().iter().any(|c| c == "usb rndis"), "{:?}", phone.calls());
        assert!(state().airplane_left.is_none());
        rest(FIRST);
    }

    /// The same refusal with the sharing on the tap's network and the port's
    /// set back held up: airplane mode is asked again only once the port reads
    /// as set back, never while the port still shares.
    #[test]
    fn a_refused_airplane_off_with_the_port_still_sharing_waits_for_the_port() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        let held = phone.clone();
        phone.inner.lock().unwrap().at_record = Some(Box::new(move || {
            {
                let mut i = held.inner.lock().unwrap();
                i.holds_set_back = true;
                i.airplane_off_refused = 1;
            }
            rest(FIRST);
        }));
        fresh(Some(phone.clone()));
        begin(FIRST);
        {
            let i = phone.inner.lock().unwrap();
            assert!(i.airplane && shares(&i.usb), "refused, and the port still shares: {:?}", i.calls);
        }
        // The look a few times with the set back still held: airplane mode stays on.
        for _ in 0..50 {
            reconcile(true, None);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(phone.inner.lock().unwrap().airplane, "not turned off with the port still sharing");
        phone.inner.lock().unwrap().holds_set_back = false;
        looking(true, None, "the port back, airplane mode off after", || {
            let i = phone.inner.lock().unwrap();
            !shares(&i.usb) && !i.airplane
        });
        let calls = phone.calls();
        let last_set_back = calls.iter().rposition(|c| c == "usb mtp").unwrap();
        let last_off = calls.iter().rposition(|c| c == "airplane off").unwrap();
        assert!(last_set_back < last_off, "{calls:?}");
        assert!(!phone.shared_plain(), "{:?}", phone.found());
    }

    // The recovery of 2026-11-28 15:30: the phone's note on airplane mode,
    // kept from before airplane mode goes on until airplane mode reads back
    // as off, and a later run of the app turning airplane mode off by it.

    const EARLIER: &str = "a1b2c3d4e5f60718";

    fn the_phone() -> Vec<(String, String)> {
        vec![(PHONE.to_string(), "Redmi 9A".to_string())]
    }

    fn pending_why() -> Option<&'static str> {
        status().recovery.map(|r| r.why)
    }

    /// The start writes the phone's note (this run's, by the app) before
    /// airplane mode goes on and before the switch, and removes the note only
    /// once airplane mode reads back as off.
    #[test]
    fn a_vpn_start_keeps_a_note_on_the_phone_while_airplane_mode_is_the_apps() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        let seen = Arc::new(Mutex::new(None));
        {
            let (held, seen) = (phone.clone(), seen.clone());
            phone.inner.lock().unwrap().at_record = Some(Box::new(move || {
                let i = held.inner.lock().unwrap();
                *seen.lock().unwrap() = Some((i.airplane, i.note.clone(), i.tap_airplane.clone()));
            }));
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        let calls = phone.calls();
        assert!(at(&calls, "note airplane") < at(&calls, "airplane on"), "{calls:?}");
        assert!(at(&calls, "airplane on") < at(&calls, "usb rndis"), "{calls:?}");
        // No removal of the note before airplane mode reads off: the first one comes after.
        assert!(at(&calls, "airplane off") < at(&calls, "clear note"), "{calls:?}");
        let during = seen.lock().unwrap().clone();
        let (airplane_then, note_then, tap_told) = during.expect("the record was read with airplane mode on");
        assert!(airplane_then, "airplane mode on at the phone's record");
        let note_then = note_then.expect("a note while airplane mode was on");
        assert_eq!(note_in(&note_then), Some(Note { serial: PHONE.into(), by: "app".into(), run: this_run().into() }), "{note_then}");
        assert!(note_then.contains(" start="), "one of a kind: {note_then}");
        // The tap knows the start's airplane mode by the note's own line ("A 1 <line>").
        assert_eq!(tap_told.as_deref(), Some(note_then.as_str()));
        assert_eq!(phone.inner.lock().unwrap().note, None, "the note gone with airplane mode off");
        rest(FIRST);
    }

    /// The phone does not keep the note: airplane mode does not go on, and
    /// nothing is switched.
    #[test]
    fn a_phone_that_does_not_keep_the_note_is_not_put_in_airplane_mode() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().note_refused = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert!(status().why.unwrap_or_default().starts_with(NOTE_NOT_KEPT), "{:?}", status().why);
        let calls = phone.calls();
        assert!(!calls.iter().any(|c| c == "airplane on" || c == "usb rndis"), "{calls:?}");
        assert!(!phone.inner.lock().unwrap().airplane);
        rest(FIRST);
    }

    /// A start called off with the port still sharing: the note stays as long
    /// as airplane mode does, and goes once airplane mode reads back as off.
    #[test]
    fn a_called_off_start_keeps_the_note_until_airplane_mode_reads_off() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.tap_starts_left = Some(1);
            i.holds_set_back = true;
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        {
            let i = phone.inner.lock().unwrap();
            assert!(i.airplane && i.note.is_some(), "airplane mode on, the note kept: {:?}", i.calls);
        }
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        phone.inner.lock().unwrap().holds_set_back = false;
        looking(true, want(FIRST, true), "airplane mode off, the note gone", || {
            let i = phone.inner.lock().unwrap();
            !i.airplane && i.note.is_none()
        });
        let calls = phone.calls();
        assert!(calls.iter().rposition(|c| c == "airplane off").unwrap() < calls.iter().rposition(|c| c == "clear note").unwrap(), "{calls:?}");
        rest(FIRST);
    }

    /// A phone an earlier run of the app left in airplane mode, its USB port
    /// sharing no more: airplane mode off, then the note gone.
    #[test]
    fn an_earlier_runs_airplane_mode_is_turned_off_once_the_usb_port_shares_no_more() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("airplane mode off and the note gone", || {
            let i = phone.inner.lock().unwrap();
            !i.airplane && i.note.is_none()
        });
        let calls = phone.calls();
        assert!(at(&calls, "airplane off") < at(&calls, "clear note"), "{calls:?}");
        assert_eq!(pending_why(), None);
        // Once per plug-in: the next looks at the device list ask the phone nothing.
        let asked = phone.calls().len();
        for _ in 0..5 {
            recover_airplane(&the_phone());
            thread::sleep(RECOVERY_AGAIN);
        }
        assert_eq!(phone.calls().len(), asked);
    }

    /// The USB port still shares: airplane mode stays on, the page is told,
    /// and once the port is read as sharing no more airplane mode goes off.
    #[test]
    fn a_phone_still_sharing_over_usb_keeps_airplane_mode_until_the_port_is_off() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("the recovery pending", || pending_why() == Some("usb"));
        assert_eq!(status().recovery.unwrap().name, "Redmi 9A");
        {
            let i = phone.inner.lock().unwrap();
            assert!(i.airplane && i.note.is_some(), "airplane mode and the note left alone");
            assert!(!i.calls.iter().any(|c| c.starts_with("airplane")), "{:?}", i.calls);
        }
        // USB tethering turned off on the phone.
        phone.inner.lock().unwrap().usb = "mtp,adb".into();
        until("airplane mode off and the note gone", || {
            recover_airplane(&the_phone());
            let i = phone.inner.lock().unwrap();
            !i.airplane && i.note.is_none()
        });
        until("nothing pending", || pending_why().is_none());
    }

    /// The note, the USB port or airplane mode cannot be read, the note is
    /// not shown to be this phone's, or the phone refuses: airplane mode is
    /// left on, and the page is told why.
    #[test]
    fn a_recovery_that_cannot_be_shown_safe_leaves_airplane_mode_alone() {
        let _alone = alone();
        let cases: [(&str, &str, fn(&mut testing::Inner)); 7] = [
            ("the note unread", "unread", |i| i.note_unread = true),
            ("a note there and not read out", "note", |i| i.note_locked = true),
            ("the USB port unread", "unread", |i| i.usb_unread = true),
            ("another phone's note", "owner", |i| {
                i.note = Some(note_line("SOMEONE-ELSE", "app", EARLIER));
                i.serialno = Some("ANOTHER".into());
            }),
            ("a note in pieces", "owner", |i| i.note = Some("oadx-airplane serial= by=app".into())),
            ("airplane mode unread", "unread", |i| i.away = true),
            ("the phone refuses", "refused", |i| i.airplane_off_refused = 1_000),
        ];
        for (what, why, set) in cases {
            let phone = Fake::new("mtp,adb", true, true);
            {
                let mut i = phone.inner.lock().unwrap();
                i.airplane = true;
                i.note = Some(note_line(PHONE, "app", EARLIER));
                set(&mut i);
            }
            fresh(Some(phone.clone()));
            recover_airplane(&the_phone());
            until(what, || pending_why() == Some(why));
            let i = phone.inner.lock().unwrap();
            assert!(i.airplane, "{what}: airplane mode left on");
            if why != "refused" {
                assert!(!i.calls.iter().any(|c| c.starts_with("airplane")), "{what}: {:?}", i.calls);
            }
            assert!(!i.calls.iter().any(|c| c == "clear note"), "{what}: the note kept: {:?}", i.calls);
        }
    }

    /// This run's own note is this run's start's to see to: the recovery
    /// leaves the note and airplane mode alone.
    #[test]
    fn this_runs_own_note_is_left_to_this_run() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", this_run()));
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("the look done", || recoveries().iter().any(|(_, r)| matches!(r, Recovery::Done)));
        let i = phone.inner.lock().unwrap();
        assert!(i.airplane && i.note.is_some());
        assert!(!i.calls.iter().any(|c| c.starts_with("airplane") || c == "clear note"), "{:?}", i.calls);
        assert_eq!(pending_why(), None);
    }

    /// The note of an earlier run with airplane mode off already (the person
    /// turned airplane mode off): the note goes, nothing else is done; and a
    /// note naming the phone by the phone's own serial number is the phone's.
    #[test]
    fn an_earlier_runs_note_with_airplane_mode_off_already_is_removed() {
        let _alone = alone();
        for (airplane, named) in [(false, PHONE), (true, "HW-OWN-SERIAL")] {
            let phone = Fake::new("mtp,adb", true, true);
            {
                let mut i = phone.inner.lock().unwrap();
                i.airplane = airplane;
                i.note = Some(note_line(named, "tap", "tap"));
                i.serialno = Some("HW-OWN-SERIAL".into());
            }
            fresh(Some(phone.clone()));
            recover_airplane(&the_phone());
            until("the note gone", || phone.inner.lock().unwrap().note.is_none());
            let i = phone.inner.lock().unwrap();
            assert!(!i.airplane);
            assert_eq!(i.calls.iter().any(|c| c == "airplane off"), airplane, "{:?}", i.calls);
        }
    }

    /// A start with the phone's VPN on, on a phone an earlier run left in
    /// airplane mode: the start takes the airplane mode over as the app's
    /// own, and turns airplane mode off at its end, the note with it.
    #[test]
    fn a_start_takes_over_an_earlier_runs_airplane_mode() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        // The state's lock let go before the message's own look at the state.
        let protected = state().protected;
        assert_eq!(protected, Some(FIRST), "{:?}", status().why);
        let i = phone.inner.lock().unwrap();
        assert!(!i.airplane && i.note.is_none(), "{:?}", i.calls);
        drop(i);
        rest(FIRST);
    }

    /// The note's words, as written and as read.
    #[test]
    fn the_phones_note_on_airplane_mode_is_read() {
        let line = note_line("YPKRA6VS754L6XTO", "app", "0123abcd");
        assert_eq!(line, "oadx-airplane serial=YPKRA6VS754L6XTO by=app run=0123abcd");
        assert_eq!(note_in(&line), Some(Note { serial: "YPKRA6VS754L6XTO".into(), by: "app".into(), run: "0123abcd".into() }));
        // MIUI prints a warning of its own first; the tap's note names no run of the app's.
        assert_eq!(note_in("java.io.FileNotFoundException: ...\noadx-airplane serial=X by=tap run=tap\n").map(|n| n.by), Some("tap".into()));
        assert_eq!(note_in("oadx-airplane serial=X by=app"), None);
        assert_eq!(note_in(""), None);
        assert_eq!(this_run().len(), 16);
        assert_eq!(this_run(), this_run());
    }

    // The audit of 2026-11-28 18:27: the recovery against a new start, the
    // note outliving the app's airplane mode, a note not read taken for none.

    /// An earlier run's airplane mode under recovery: the recovery has read
    /// the port as sharing no more, airplane mode not off yet, when a new
    /// start comes on the same phone. The recovery's whole look and the
    /// start from its look at the VPN on are each the phone's turn: the start
    /// waits, the recovery turns airplane mode off and removes the note it
    /// read, and the start then turns airplane mode on and switches the port
    /// with the phone's networks off and its own note in place. Never the
    /// audit's order: the start sees the networks off, the recovery turns
    /// airplane mode off, and the port is switched as the radios come back.
    #[test]
    fn a_recovery_and_a_new_start_on_the_same_phone_come_one_after_the_other() {
        let _alone = alone();
        a_recovery_by_and_a_start_together(&the_phone());
    }

    /// The same phone by two names in adb: the recovery by its Wi-Fi
    /// debugging name, the start by its cable. The phones' turn is one for
    /// every name, so the start waits for the recovery as with one name. A
    /// turn per name let the start switch the port while the recovery turned
    /// airplane mode off (the audit of 2026-11-29).
    #[test]
    fn a_phone_reached_by_cable_and_by_wi_fi_has_one_turn() {
        let _alone = alone();
        let by_wifi = format!("adb-{PHONE}-Zp1l2I._adb-tls-connect._tcp");
        a_recovery_by_and_a_start_together(&[(by_wifi, "Redmi 9A".to_string())]);
    }

    /// The recovery of an earlier run's airplane mode by the name in
    /// `recovering`, held at its read of the port, and a new start by the
    /// cable: see the two tests above.
    fn a_recovery_by_and_a_start_together(recovering: &[(String, String)]) {
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (go, go_rx) = std::sync::mpsc::channel::<()>();
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
            i.usb_read_hold = Some((reached_tx, go_rx));
        }
        fresh(Some(phone.clone()));
        recover_airplane(recovering);
        reached.recv_timeout(Duration::from_secs(5)).expect("the recovery read the port");
        // Whoever comes first lets the recovery go on: a start that got as far
        // as its switch meanwhile (giving the recovery's airplane-off its
        // moment before the switch, the race of the audit), or this test a
        // while after the start began.
        let go = Arc::new(Mutex::new(Some(go)));
        {
            let (go, held) = (go.clone(), phone.clone());
            phone.inner.lock().unwrap().at_switch_moment = Some(Box::new(move || {
                if let Some(go) = go.lock().unwrap().take() {
                    let _ = go.send(());
                    let end = Instant::now() + Duration::from_millis(500);
                    while held.inner.lock().unwrap().airplane && Instant::now() < end {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }));
        }
        let starting = thread::spawn(|| begin(FIRST));
        thread::sleep(Duration::from_millis(300));
        if let Some(go) = go.lock().unwrap().take() {
            let _ = go.send(());
        }
        starting.join().unwrap();
        until("the recovery over", || recoveries().iter().all(|(_, r)| !matches!(r, Recovery::Looking)));
        let i = phone.inner.lock().unwrap();
        assert!(!i.at_switch.is_empty(), "the port was switched: {:?}", i.calls);
        assert!(i.at_switch.iter().all(|&(airplane, note)| airplane && note), "at the switch, airplane mode on with the start's note: {:?} {:?}", i.at_switch, i.calls);
        drop(i);
        assert!(!phone.shared_plain(), "{:?}", phone.found());
        let protected = state().protected;
        assert_eq!(protected, Some(FIRST), "the start went on after the recovery: {:?}", status().why);
        rest(FIRST);
    }

    /// The same moment on a phone whose VPN reads as off while airplane mode
    /// is on, and as on once the recovery has turned airplane mode off: the
    /// start's look at the VPN is in its turn, after the recovery, so the
    /// start is the protected one. Looked at before, the start would be the
    /// quiet one, its switch coming as the radios come back.
    #[test]
    fn a_start_during_a_recovery_chooses_by_the_phone_after_it() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (go, go_rx) = std::sync::mpsc::channel::<()>();
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.vpn_off_in_airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
            i.usb_read_hold = Some((reached_tx, go_rx));
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        reached.recv_timeout(Duration::from_secs(5)).expect("the recovery read the port");
        let starting = thread::spawn(|| begin(FIRST));
        thread::sleep(Duration::from_millis(200));
        go.send(()).unwrap();
        starting.join().unwrap();
        let protected = state().protected;
        assert_eq!(protected, Some(FIRST), "the protected start: {:?} {:?}", status().why, phone.calls());
        let i = phone.inner.lock().unwrap();
        assert!(!i.at_switch.is_empty() && i.at_switch.iter().all(|&(airplane, _)| airplane), "{:?} {:?}", i.at_switch, i.calls);
        drop(i);
        rest(FIRST);
    }

    /// Airplane mode a called-off start left on goes off only in the phone's
    /// turn, with a fresh read of the port sharing no more: while the port
    /// reads as sharing (USB tethering turned on meanwhile, not on the app's
    /// record), airplane mode stays on and the note with it.
    #[test]
    fn airplane_mode_left_on_goes_off_only_with_the_port_read_as_sharing_no_more() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        let line = format!("{} start=99", note_line(PHONE, "app", this_run()));
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(line.clone());
        }
        fresh(Some(phone.clone()));
        state().airplane_left = Some((PHONE.to_string(), None, line.clone()));
        for _ in 0..30 {
            reconcile(false, None);
            thread::sleep(Duration::from_millis(5));
        }
        {
            let i = phone.inner.lock().unwrap();
            assert!(i.airplane && i.note.is_some(), "{:?}", i.calls);
            assert!(!i.calls.iter().any(|c| c == "airplane off"), "{:?}", i.calls);
        }
        phone.inner.lock().unwrap().usb = "mtp,adb".into();
        looking(false, None, "airplane mode off and the note gone", || {
            let i = phone.inner.lock().unwrap();
            !i.airplane && i.note.is_none()
        });
        let left = state().airplane_left.clone();
        assert!(left.is_none(), "{left:?}");
    }

    /// The phone prints a warning of its own with the note: the recovery
    /// removes the note by the note's own line, and the note goes.
    #[test]
    fn a_recovery_removes_the_note_by_its_own_line() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
            i.note_read_noise = Some("WARNING: linker: a warning of the phone's own".into());
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("the look over", || recoveries().iter().all(|(_, r)| !matches!(r, Recovery::Looking)));
        let i = phone.inner.lock().unwrap();
        assert!(!i.airplane, "{:?}", i.calls);
        assert_eq!(i.note, None, "{:?}", i.calls);
    }

    /// Another note takes the note's place while the recovery turns airplane
    /// mode off: the recovery removes only the note it read.
    #[test]
    fn a_recovery_removes_only_the_note_it_read() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        let other = note_line(PHONE, "tap", "tap");
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.note = Some(note_line(PHONE, "app", EARLIER));
            i.replace_note_at_airplane_off = Some(other.clone());
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("airplane mode off", || !phone.inner.lock().unwrap().airplane);
        until("the look over", || recoveries().iter().all(|(_, r)| !matches!(r, Recovery::Looking)));
        assert_eq!(phone.inner.lock().unwrap().note, Some(other), "the note in the read one's place is left");
    }

    /// The phone refuses to turn airplane mode on, and reads back as off: the
    /// app's airplane mode never came, so the start's note goes too. Left,
    /// the note would have the app's next run turn off an airplane mode the
    /// person turns on later.
    #[test]
    fn a_refused_airplane_on_leaves_no_note() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().airplane_stuck = true;
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let i = phone.inner.lock().unwrap();
        assert!(!i.airplane);
        assert_eq!(i.note, None, "{:?}", i.calls);
        drop(i);
        rest(FIRST);
    }

    /// A note there and not read out, airplane mode on: whose the airplane
    /// mode is cannot be told, and the start leaves the radios alone. The
    /// same with airplane mode not said.
    #[test]
    fn a_note_not_read_out_leaves_airplane_mode_alone_at_a_start() {
        let _alone = alone();
        for airplane_said in [true, false] {
            let phone = a_phone_with_its_vpn(Some(true), true, true);
            {
                let mut i = phone.inner.lock().unwrap();
                i.airplane = true;
                i.note_unread = true;
                i.airplane_unread = !airplane_said;
            }
            fresh(Some(phone.clone()));
            begin(FIRST);
            looking(true, want(FIRST, true), "failed", || status().state == "failed");
            assert_eq!(status().why.as_deref(), Some(NOTE_UNREAD));
            let calls = phone.calls();
            assert!(!calls.iter().any(|c| c.starts_with("airplane") || c == "usb rndis" || c == "note airplane"), "{calls:?}");
            assert!(phone.inner.lock().unwrap().airplane, "airplane mode left on");
            rest(FIRST);
        }
    }

    /// The phone does not remove the note when asked after airplane mode
    /// read back as off: the look asks again, by the note's line, until the
    /// note is gone.
    #[test]
    fn a_note_the_phone_did_not_remove_is_asked_again() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        phone.inner.lock().unwrap().clear_refused = 1;
        fresh(Some(phone.clone()));
        begin(FIRST);
        assert!(phone.inner.lock().unwrap().note.is_some(), "the note stays for now");
        looking(true, want(FIRST, true), "the note gone", || phone.inner.lock().unwrap().note.is_none());
        let left = state().note_left.clone();
        assert!(left.is_none(), "{left:?}");
        rest(FIRST);
    }

    /// The look asks the phone again to remove a note of this run's, and in
    /// the phone's shell, between its read of the note and its removal, a new
    /// start writes its own note and reads it back. The ask is in the phones'
    /// turn, as the start is: the start waits for the ask, and the start's
    /// note stays. Asked outside the turn, the shell's removal took the
    /// start's note, read back already (the audit of 2026-11-29).
    #[test]
    fn the_looks_second_ask_to_remove_a_note_never_takes_a_new_starts_note() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        let old = own_note_line(PHONE);
        let new = own_note_line(PHONE);
        phone.inner.lock().unwrap().note = Some(old.clone());
        fresh(Some(phone.clone()));
        state().note_left = Some((PHONE.to_string(), old, Instant::now()));
        let start: Arc<Mutex<Option<thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
        {
            let (start, held, new) = (start.clone(), phone.clone(), new.clone());
            phone.inner.lock().unwrap().at_clear_moment = Some(Box::new(move || {
                let (wrote, written) = std::sync::mpsc::channel();
                // A new start: its note written and read back in the phones' turn.
                *start.lock().unwrap() = Some(thread::spawn(move || {
                    let _turn = phones_turn();
                    held.inner.lock().unwrap().note = Some(new);
                    let _ = wrote.send(());
                }));
                // Long enough for the start to write its note, where nothing holds the start back.
                let _ = written.recv_timeout(Duration::from_millis(300));
            }));
        }
        reconcile(false, None);
        let starting = start.lock().unwrap().take();
        starting.expect("the ask came to the phone").join().unwrap();
        // Read first: the message asks the fake again, and its lock must be free then.
        let note = phone.inner.lock().unwrap().note.clone();
        assert_eq!(note, Some(new), "the new start's note stays: {:?}", phone.calls());
        let left = state().note_left.clone();
        assert!(left.is_none(), "{left:?}");
    }

    /// Android 16, the phone's VPN off, airplane mode on already with Wi-Fi
    /// kept on (the person's own): the sharing went by Wi-Fi at the switch,
    /// and the blink would end with airplane mode off. The start is called
    /// off instead: airplane mode left on, no note written, nothing left
    /// sharing. The same with airplane mode not saying whether it is on.
    #[test]
    fn the_android_16_blink_never_turns_off_airplane_mode_on_already() {
        let _alone = alone();
        for said in [true, false] {
            let phone = Fake::new("mtp,adb", true, false);
            {
                let mut i = phone.inner.lock().unwrap();
                i.airplane = true;
                i.keeps_wifi = true;
                i.airplane_unread = !said;
            }
            fresh(Some(phone.clone()));
            looking(true, want(FIRST, true), "the start over", || matches!(status().state, "failed" | "on"));
            let (state, why) = (status().state, status().why);
            assert_eq!(state, "failed", "the start refused, not on by the blink: {:?}", phone.calls());
            assert_eq!(why.as_deref(), Some(if said { BLINK_OVER_AIRPLANE } else { AIRPLANE_UNREAD }), "{:?}", phone.calls());
            let i = phone.inner.lock().unwrap();
            assert_eq!(i.blipped, 0, "{:?}", i.calls);
            assert!(i.airplane, "airplane mode left on: {:?}", i.calls);
            assert!(!i.calls.iter().any(|c| c.starts_with("airplane ") || c == "note airplane"), "{:?}", i.calls);
            assert_eq!(i.note, None);
            assert_eq!(i.usb, "mtp,adb", "nothing left sharing: {:?}", i.calls);
            drop(i);
            rest(FIRST);
        }
    }

    // The audit of 2026-11-29 21:00: a start with airplane mode not said and
    // no note, the tap's Wi-Fi given back, the notes' lock in the scripts.

    /// The VPN on, airplane mode on and not saying so, no note of the app's:
    /// the start would take the person's airplane mode over and turn it off at
    /// its end. The start leaves airplane mode alone, Every program off for the
    /// session with the reason, nothing written, nothing switched.
    #[test]
    fn a_start_with_airplane_mode_not_said_and_no_note_leaves_airplane_mode_alone() {
        let _alone = alone();
        let phone = a_phone_with_its_vpn(Some(true), true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.airplane = true;
            i.airplane_unread = true;
        }
        fresh(Some(phone.clone()));
        begin(FIRST);
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let why = status().why;
        assert_eq!(why.as_deref(), Some(AIRPLANE_UNREAD), "{:?}", phone.calls());
        let calls = phone.calls();
        assert!(!calls.iter().any(|c| c.starts_with("airplane") || c == "usb rndis" || c == "note airplane"), "{calls:?}");
        let i = phone.inner.lock().unwrap();
        assert!(i.airplane, "airplane mode left on: {:?}", i.calls);
        assert_eq!(i.note, None);
        drop(i);
        rest(FIRST);
    }

    fn a_taps_wifi_note(serial: &str) -> String {
        format!("{WIFI_HEAD} serial={serial} by=tap run=tap-0123abcd")
    }

    /// The tap of an earlier run turned Wi-Fi off and ended with it (its own
    /// set back of the port ends it on such a phone). The app's next run
    /// leaves Wi-Fi off while the USB port still shares, the page saying why,
    /// and once the port reads as sharing no more turns Wi-Fi on and removes
    /// the note by its line.
    #[test]
    fn the_taps_wifi_is_given_back_once_the_port_shares_no_more() {
        let _alone = alone();
        let phone = Fake::new("rndis,adb", true, true);
        let line = a_taps_wifi_note(PHONE);
        {
            let mut i = phone.inner.lock().unwrap();
            i.wifi_off = true;
            i.wifi_note = Some(line.clone());
        }
        fresh(Some(phone.clone()));
        recover_airplane(&the_phone());
        until("the look over", || recoveries().iter().all(|(_, r)| !matches!(r, Recovery::Looking)));
        let pending = status().recovery.map(|r| (r.why, r.radio));
        assert_eq!(pending, Some(("usb", "wifi")));
        {
            let i = phone.inner.lock().unwrap();
            assert!(i.wifi_off && i.wifi_note.is_some(), "Wi-Fi left off with the port sharing: {:?}", i.calls);
            assert!(!i.calls.iter().any(|c| c == "wifi on"), "{:?}", i.calls);
        }
        phone.inner.lock().unwrap().usb = "mtp,adb".into();
        until("Wi-Fi on and the note gone", || {
            recover_airplane(&the_phone());
            let i = phone.inner.lock().unwrap();
            !i.wifi_off && i.wifi_note.is_none()
        });
        until("nothing pending", || {
            recover_airplane(&the_phone());
            status().recovery.is_none()
        });
    }

    /// A Wi-Fi note not shown safe to act on: another phone's, Wi-Fi not
    /// saying whether it is on, or the phone refusing to turn Wi-Fi on. Wi-Fi
    /// is left as it is, the note with it, and the page says why.
    #[test]
    fn a_wifi_note_not_shown_safe_leaves_wifi_alone() {
        let _alone = alone();
        for (case, why) in [("another phone", "owner"), ("Wi-Fi not said", "unread"), ("refused", "refused")] {
            let phone = Fake::new("mtp,adb", true, true);
            {
                let mut i = phone.inner.lock().unwrap();
                i.wifi_off = true;
                i.wifi_note = Some(a_taps_wifi_note(if case == "another phone" { "SOMEONE-ELSE" } else { PHONE }));
                i.wifi_unread = case == "Wi-Fi not said";
                i.wifi_on_refused = u32::from(case == "refused");
            }
            fresh(Some(phone.clone()));
            recover_airplane(&the_phone());
            until("the look over", || recoveries().iter().all(|(_, r)| !matches!(r, Recovery::Looking)));
            let pending = status().recovery.map(|r| (r.why, r.radio));
            assert_eq!(pending, Some((why, "wifi")), "{case}");
            let i = phone.inner.lock().unwrap();
            assert!(i.wifi_off && i.wifi_note.is_some(), "{case}: Wi-Fi and its note as they were: {:?}", i.calls);
        }
    }

    /// Every write and removal of a note holds the notes' lock, the one NetTap
    /// takes: a note is written whole, and the words of the phone's Wi-Fi are read.
    #[test]
    fn the_note_scripts_hold_the_notes_lock() {
        let line = "oadx-airplane serial=X by=app run=r start=1";
        let lock = format!("9>>{NOTE_LOCK}");
        let clear = clear_note_script(AIRPLANE_NOTE, line).unwrap();
        assert!(clear.starts_with("{ timeout 5 flock -x 9 ||") && clear.ends_with(&lock), "{clear}");
        let write = write_note_script(AIRPLANE_NOTE, line).unwrap();
        assert!(write.starts_with("{ timeout 5 flock -x 9 ||") && write.contains("mv -f $n.w $n") && write.ends_with(&lock), "{write}");
        for refused in ["", "a'b", "a\nb", "a\rb"] {
            assert_eq!(write_note_script(AIRPLANE_NOTE, refused), None, "{refused:?}");
        }
        assert_eq!(wifi_word("Wifi is enabled\nWifi scanning is always available"), Some(true));
        assert_eq!(wifi_word("Wi-Fi is disabled"), Some(false));
        assert_eq!(wifi_word("WARNING: linker: a warning of the phone's own\nWifi is disabled"), Some(false));
        assert_eq!(wifi_word(""), None);
        assert_eq!(wifi_word("cmd: Can't find service: wifi"), None);
        let wifi_line = a_taps_wifi_note(PHONE);
        assert_eq!(note_of(&format!("noise\n{wifi_line}\n"), WIFI_HEAD).map(|n| n.by), Some("tap".to_string()));
        assert_eq!(note_in(&wifi_line), None, "a Wi-Fi note is no airplane note");
        assert_eq!(line_of("oadx-wifix serial=X by=tap run=r", WIFI_HEAD), None);
    }

    /// The scripts the app sends, written out for the run on a phone
    /// (`r18-lock.ps1`): the very strings, not copies. Run by hand.
    #[test]
    #[ignore]
    fn print_the_note_scripts_for_the_phone() {
        let out = std::env::var("R18_SCRIPTS_OUT").expect("R18_SCRIPTS_OUT");
        let old = "oadx-airplane serial=YPKRA6VS754L6XTO by=app run=r18test start=1";
        let new = "oadx-airplane serial=YPKRA6VS754L6XTO by=tap run=tap-r18new";
        let text = format!(
            "write\t{}\nclear\t{}\n",
            write_note_script(AIRPLANE_NOTE, new).unwrap(),
            clear_note_script(AIRPLANE_NOTE, old).unwrap()
        );
        std::fs::write(out, text).unwrap();
    }

    /// What the phone answers when asked for its note: none, the note, a note
    /// there and not read out, or no whole answer.
    #[test]
    fn the_phones_answer_about_its_note_is_read() {
        assert_eq!(note_answer_in("oadx-note-absent\n"), Ok(None));
        assert_eq!(note_answer_in("oadx-airplane serial=X by=app run=r start=2\n\noadx-note-read\n"), Ok(Some("oadx-airplane serial=X by=app run=r start=2".into())));
        assert!(note_answer_in("oadx-note-unreadable\n").is_err(), "a note there and not read out is not none");
        assert!(note_answer_in("").is_err(), "no answer is not none");
        assert!(note_answer_in("java.io.FileNotFoundException: ...\n").is_err());
        assert_eq!(note_answer_in("oadx-airplane serial=X by=app run=r\noadx-note-read"), Ok(Some("oadx-airplane serial=X by=app run=r".into())));
        // Two notes written by this run are never the same line.
        assert_ne!(own_note_line(PHONE), own_note_line(PHONE));
        // The shell's word after a removal: gone only where it says gone.
        assert!(note_cleared_in("oadx-note-gone\r\n"));
        assert!(!note_cleared_in("oadx-note-kept\n"));
        assert!(!note_cleared_in("oadx-note-unreadable\n"));
        assert!(!note_cleared_in(""));
        assert!(!note_cleared_in("/system/bin/sh: syntax error"));
        let line = "oadx-airplane serial=X by=app run=r start=1";
        assert!(clear_note_script("/data/local/tmp/oadx-airplane", line).is_some_and(|s| s.contains(&format!("'{line}'"))));
        for refused in ["", "a'b", "a\nb", "a\rb"] {
            assert_eq!(clear_note_script("/data/local/tmp/oadx-airplane", refused), None, "{refused:?}");
        }
    }

    /// The session ends in the middle of the protected start: everything is
    /// put back, airplane mode too, and nothing is left sharing.
    #[test]
    fn a_session_that_ends_during_the_protected_start_puts_everything_back() {
        let _alone = alone();
        // Two moments: with the phone's networks just off (before the switch),
        // and with the switch on its way (the port's change not landed yet).
        for moment in ["airplane on", "usb rndis"] {
            let phone = a_phone_with_its_vpn(Some(true), true, true);
            phone.inner.lock().unwrap().slow_set = Duration::from_millis(60);
            fresh(Some(phone.clone()));
            let starting = thread::spawn(|| begin(FIRST));
            until(moment, || phone.calls().iter().any(|c| c == moment));
            rest(FIRST);
            starting.join().unwrap();
            until("everything put back", || {
                let i = phone.inner.lock().unwrap();
                !i.airplane && !shares(&i.usb) && !i.tap
            });
            assert!(!phone.shared_plain(), "{moment}: {:?}", phone.found());
            assert_eq!(state().pending, None, "{moment}: nothing held for the ended session");
        }
    }

    /// A Stop that comes before the start has taken the port (the moment
    /// between the session's own check and the switch): the start that comes
    /// after switches nothing, and holds nothing for the ended session.
    #[test]
    fn a_start_that_comes_after_its_sessions_end_switches_nothing() {
        let _alone = alone();
        for vpn in [Some(true), Some(false)] {
            let phone = a_phone_with_its_vpn(vpn, true, true);
            fresh(Some(phone.clone()));
            rest(FIRST);
            begin(FIRST);
            assert_eq!(phone.calls(), Vec::<String>::new(), "VPN {vpn:?}");
            assert_eq!(state().pending, None);
            for _ in 0..5 {
                reconcile(true, None);
            }
            assert_eq!(phone.usb(), "mtp,adb");
        }
    }

    /// The session's end and the look a few times a second both find the port
    /// to set back: one set back is made between them, not two at once (the
    /// Redmi 9A was sent two, 0.2 s apart, on 2026-11-27).
    #[test]
    fn the_end_and_the_look_make_one_set_back_between_them() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().slow_set = Duration::from_millis(80);
        let looker = thread::spawn(|| {
            for _ in 0..40 {
                reconcile(true, None);
                thread::sleep(Duration::from_millis(5));
            }
        });
        thread::sleep(Duration::from_millis(15));
        rest(FIRST);
        looker.join().unwrap();
        assert_eq!(sets_back(&phone), 1, "{:?}", phone.calls());
        assert_eq!(phone.usb(), "mtp,adb");
        assert!(state().switched.is_none());
    }

    /// A reading on the way (the port with no functions for a moment) is not
    /// taken for the port set back: the tap is stopped at "mtp,adb", not at "adb".
    #[test]
    fn a_reading_on_the_way_is_not_taken_for_the_port_set_back() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", false, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::Passing;
        rest(FIRST);
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"], "{:?}", phone.calls());
        assert!(state().switched.is_none());
    }

    /// A phone that lands on other functions than it had: after the whole
    /// wait its port shares no more, which is taken as set back (and said in
    /// the log), not tried again for ever with the tap kept.
    #[test]
    fn a_set_back_that_lands_on_other_functions_is_taken_once_the_port_shares_no_more() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().takes = Takes::Lands("ptp,adb");
        rest(FIRST);
        assert_eq!(phone.usb(), "ptp,adb");
        assert!(state().switched.is_none());
        assert_eq!(stops(&phone), ["tap stop (usb ptp,adb)"]);
        assert_eq!(sets_back(&phone), 1);
    }

    /// What the port is set back to, and when it reads as set back, by what
    /// real phones named: the Redmi 9A and the Galaxy A13 "mtp,adb", the
    /// Galaxy S25 Ultra "sec_charging,adb" (a name `svc usb setFunctions`
    /// refuses: such a port is set back to none), and the A13 still "mtp,adb"
    /// after a set to none.
    #[test]
    fn the_port_is_set_back_to_what_the_phone_takes_and_read_back_by_what_it_had() {
        assert_eq!(settable("mtp,adb"), "mtp");
        assert_eq!(settable("ptp,adb"), "ptp");
        assert_eq!(settable("sec_charging,adb"), "");
        assert_eq!(settable("adb"), "");
        assert_eq!(settable("mtp,conn_gadget,adb"), "mtp");
        assert!(is_back("mtp,adb", "mtp"));
        assert!(!is_back("rndis,adb", "mtp"));
        assert!(!is_back("adb", "mtp"), "a port with no functions, on its way");
        assert!(!is_back("ptp,adb", "mtp"), "other functions than the port had");
        assert!(!is_back("gsi.rndis,adb", "mtp"), "sharing under another name");
        assert!(is_back("sec_charging,adb", ""));
        assert!(is_back("mtp,adb", ""), "the A13 after a set to none");
        assert!(is_back("adb", ""));
        assert!(!is_back("rndis,adb", ""));
        assert!(!is_back("ncm,adb", ""));
        assert!(shares("gsi.rndis,adb") && shares("rndis,adb") && shares("ncm,adb") && !shares("mtp,adb") && !shares("sec_charging,adb"));
    }

    /// The Galaxy S25 Ultra's port ("sec_charging,adb") is set back to none,
    /// the one setting the phone takes for it, and read back as set back.
    #[test]
    fn a_port_with_a_name_the_phone_does_not_take_is_set_back_to_none() {
        let _alone = alone();
        let phone = Fake::new("sec_charging,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(phone.inner.lock().unwrap().keep.as_deref(), Some(""), "the tap is told the same");
        rest(FIRST);
        assert!(phone.calls().contains(&"usb ".to_string()), "set to none: {:?}", phone.calls());
        assert!(!shares(&phone.usb()));
        assert!(state().switched.is_none());
        assert_eq!(stops(&phone).len(), 1);
    }

    /// The phone off adb at the set back (its cable out): nothing is sent, the
    /// record and the tap stay, and the port is set back once the phone is back.
    #[test]
    fn a_phone_gone_at_the_set_back_has_its_port_set_back_once_it_is_back() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        phone.inner.lock().unwrap().away = true;
        rest(FIRST);
        assert!(state().switched.is_some());
        assert_eq!(sets_back(&phone), 0, "nothing sent to a phone that is not there: {:?}", phone.calls());
        assert_eq!(stops(&phone), Vec::<String>::new());
        phone.inner.lock().unwrap().away = false;
        looking(true, None, "the port set back", || phone.usb() == "mtp,adb" && state().switched.is_none());
        assert_eq!(stops(&phone), ["tap stop (usb mtp,adb)"]);
    }

    /// The switch to sharing, its answer lost in the port's change (a phone
    /// that restarts its adb service): what the port reads counts, the session
    /// goes on, and the port is set back at the end.
    #[test]
    fn a_switch_to_sharing_whose_answer_is_lost_counts_by_what_the_port_reads() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        phone.inner.lock().unwrap().takes = Takes::AnswerLost;
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        rest(FIRST);
        assert_eq!(phone.usb(), "mtp,adb", "set back at the end");
        assert!(state().switched.is_none());
    }

    /// The switch the phone calls done while its port does not share: a
    /// failure that says so, and the port, never switched, is not set back.
    #[test]
    fn a_switch_called_done_while_the_port_does_not_share_fails_and_sets_nothing_back() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        phone.inner.lock().unwrap().takes = Takes::SaysDone;
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        let why = status().why.unwrap_or_default();
        assert!(why.starts_with("The phone did not switch the USB port to sharing"), "{why}");
        assert_eq!(phone.usb(), "mtp,adb");
        assert!(state().switched.is_none(), "nothing of the app's to set back");
        assert_eq!(sets_back(&phone), 0, "{:?}", phone.calls());
        rest(FIRST);
    }

    // The same audit's second finding: the adapter could be another phone's.

    /// Another phone's USB tethering at the very same addresses, listed first
    /// by Windows. Every program is carried over the phone's own: shown by
    /// the phone (this computer next to it there), and by Windows' tree of
    /// devices where the phone will not say who is next to it.
    #[test]
    fn another_phones_tethering_at_the_same_addresses_is_never_taken_for_the_phones_own() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        phone.inner.lock().unwrap().others = vec![another_phones()];
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "on", on);
        assert_eq!(carried_over(), Some(ADAPTER));
        rest(FIRST);
        phone.inner.lock().unwrap().hides_neighbours = true;
        looking(true, want(NEXT, true), "on by Windows' word on the device", on);
        assert_eq!(carried_over(), Some(ADAPTER));
        rest(NEXT);
        assert_eq!(phone.usb(), "mtp,adb");
    }

    /// Only another phone's tethering is up (Windows has not brought the
    /// chosen phone's up): refused as not this phone's network. No link to the
    /// tap is made, and on Android 16 the phone's networks do not blink.
    #[test]
    fn a_lone_network_that_is_another_phones_is_refused() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, false);
        {
            let mut i = phone.inner.lock().unwrap();
            i.no_adapter = true;
            i.others = vec![another_phones()];
        }
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_OWN));
        assert_eq!(phone.blipped(), 0);
        assert!(!phone.calls().iter().any(|c| c.starts_with("tap link")), "{:?}", phone.calls());
        assert_eq!(phone.usb(), "mtp,adb");
        rest(FIRST);
    }

    /// A lone network whose way out the phone does not hold (another phone's
    /// at other addresses, with no serial number in Windows' ID): not this
    /// phone's, though it is the only one up.
    #[test]
    fn a_lone_network_whose_way_out_the_phone_does_not_hold_is_refused() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.no_adapter = true;
            i.others = vec![Adapter {
                index: 45,
                name: "Ethernet 11".into(),
                ipv4: Some(Ipv4Addr::new(10, 42, 7, 20)),
                gateway: Some(Ipv4Addr::new(10, 42, 7, 1)),
                device_serial: None,
                ..another_phones()
            }];
        }
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_OWN));
        assert!(!phone.calls().iter().any(|c| c.starts_with("tap link")), "{:?}", phone.calls());
        rest(FIRST);
    }

    /// The phone holds the way out, and nothing more shows the network to be
    /// its own: the phone will not say who is next to it, and Windows names
    /// nobody for the adapter's device. An address alone is no proof.
    #[test]
    fn a_network_shown_by_its_address_alone_is_refused() {
        let _alone = alone();
        let phone = Fake::new("mtp,adb", true, true);
        {
            let mut i = phone.inner.lock().unwrap();
            i.hides_neighbours = true;
            i.nameless_device = true;
        }
        fresh(Some(phone.clone()));
        looking(true, want(FIRST, true), "failed", || status().state == "failed");
        assert_eq!(status().why.as_deref(), Some(NOT_OWN));
        assert_eq!(phone.usb(), "mtp,adb");
        rest(FIRST);
    }
}
