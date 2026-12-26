//! The Internet tab: this computer online through the phone
//! (doc/phone-internet.md).
//!
//! Three ways, one session at a time:
//!
//! - **Phone** (the default): the phone's own connection, its VPN too, over
//!   the adb link the app already has (cable or Wi-Fi). The relay on this
//!   computer (proxy.rs) hands each connection to the phone's (phone.rs),
//!   which makes it again as the phone's own traffic. Nothing to switch on in
//!   the phone, and to the carrier it is the phone's.
//! - **USB tethering**: the phone's tethering over the cable, a network adapter
//!   here (adapters.rs). Every app can use it; the ones that follow the proxy
//!   setting go out from the adapter with the phone's TTL, so they look like
//!   the phone's own traffic too.
//! - **Hotspot**: this computer on the phone's Wi-Fi hotspot, the same way.
//!
//! In every way the relay sees which app on this computer goes where
//! (watch.rs, owner.rs) and stops what the block list says to (rules.rs).
//! This computer's proxy setting points at the relay while the session is on
//! and is put back as it was after (sysproxy.rs), on Stop, on quit, and at
//! the next start after a run that could not. A proxy another program set
//! meanwhile is left as that program set it, and the page offers to put the
//! setting from before back.
//!
//! When the phone goes away the setting is put back at once, so the computer
//! is on its own internet meanwhile, and the session waits for the phone: on
//! the cable or Wi-Fi again, the relay starts again and the setting points at
//! it again, by itself.

mod adapters;
mod every;
mod owner;
mod phone;
mod proxy;
mod rules;
mod site;
mod sysproxy;
mod watch;

/// Whose the other end of a connection is: the app windows ask it about adb's (apps/adbsock.rs).
#[cfg(windows)]
pub(crate) use owner::client_pid;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::adb;
use adapters::Adapter;
use phone::{PhoneNet, Relay};
use proxy::{Proxy, Route};
use rules::{NewRule, Rule, Rules};
use watch::{AppDetail, AppRow, SiteRow, Traffic, Watch};

/// The TTL the phone's own packets leave with, less the one the phone takes off as it passes ours on.
const STEALTH_TTL: u32 = 65;
const DEFAULT_PORT: u16 = 47610;
/// How the page hears that something changed, besides asking.
const CHANGED: &str = "net:changed";
const SPEED: &str = "net:speed";
/// How long a start waits for a phone that does not answer whose network a
/// USB tethering or a Wi-Fi network is: a phone's USB link restarts as its
/// tethering comes on, and is back within a few seconds.
const ASK_PHONE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Phone,
    Usb,
    Hotspot,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Phase {
    Off,
    Starting { step: u8, steps: u8, text: String },
    On,
    /// The phone, or its network here, went away: the computer is on its own
    /// internet, and the session starts again when the phone is back.
    Waiting { why: String },
}

/// What holds a waiting session up besides the phone being away: a change of
/// this computer's proxy setting that did not go through. Windows may refuse
/// a change, and may say a change was made and make none (seen for real with
/// the user's own registry key of the setting made unwritable): sysproxy.rs
/// reads the setting back, and tells of both as a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hitch {
    None,
    /// The wait's put back has not worked: this computer's proxy setting
    /// still names the relay, and the relay has no phone behind it. Apps
    /// that follow the setting are refused by the relay until the put back
    /// works (tried again every other second) or the phone is back.
    PutBack,
    /// The wait's put back could not be made, and Windows does not say what
    /// the setting is (real Windows: the user's own registry key of the
    /// setting cannot be read, and no change is taken then either). Nothing
    /// is known of which way this computer's apps go, and the line claims
    /// nothing of that. Tried again every other second like the other.
    Unseen,
    /// The phone is back, and this computer could not be pointed at the
    /// relay: tried again every other second.
    Return,
}

/// Whose network a session goes out by, as far as the app knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Whose {
    /// The chosen phone's own: the phone's helper carries the connections, or
    /// the phone itself showed that the USB tethering or the Wi-Fi network
    /// this computer is on is the one the phone makes (adapters.rs, `pick`).
    Phone,
    /// A USB tethering or a Wi-Fi network is up, and no phone has shown the
    /// network to be its own: the phone could not be asked (no adb link to
    /// the phone), or holds the address of the way out and does not have
    /// this computer next to it there. The page does not name the phone as
    /// what this computer is online through.
    Unchecked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub port: u16,
    /// USB tethering and the hotspot: the phone's TTL on what goes through the relay.
    pub stealth: bool,
    /// Start by itself when `auto_phone` is ready.
    pub auto_start: bool,
    /// The phone to start with: its ro.serialno, the same on the cable and over Wi-Fi.
    pub auto_phone: Option<String>,
    /// A warning past this much data in one session, in megabytes. 0 is none.
    pub data_alert_mb: u64,
    pub mode: Mode,
    /// Through the app: every program on this computer goes through the
    /// phone, the ones that do not follow the proxy setting too (every.rs).
    /// Windows asks for no administrator's approval: the adapter is the phone's.
    pub every_program: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            port: DEFAULT_PORT,
            stealth: true,
            auto_start: false,
            auto_phone: None,
            data_alert_mb: 0,
            mode: Mode::Phone,
            every_program: false,
        }
    }
}

/// The counters of the phone's network adapter, for USB tethering and the hotspot.
#[derive(Default)]
struct AdapterTraffic {
    base: Option<(u64, u64)>,
    last: Option<(u64, u64, Instant)>,
    rate_up: f64,
    rate_down: f64,
    hist_up: VecDeque<f32>,
    hist_down: VecDeque<f32>,
    up: u64,
    down: u64,
    /// What the adapters before this one had moved, down and up.
    carried: (u64, u64),
}

impl AdapterTraffic {
    fn sample(&mut self, rx: u64, tx: u64) {
        let now = Instant::now();
        let base = *self.base.get_or_insert((rx, tx));
        if let Some((lrx, ltx, at)) = self.last {
            let secs = now.duration_since(at).as_secs_f64().max(0.2);
            self.rate_down = rx.saturating_sub(lrx) as f64 / secs;
            self.rate_up = tx.saturating_sub(ltx) as f64 / secs;
            for (q, v) in [(&mut self.hist_down, self.rate_down), (&mut self.hist_up, self.rate_up)] {
                q.push_back(v as f32);
                while q.len() > 60 {
                    q.pop_front();
                }
            }
        }
        self.last = Some((rx, tx, now));
        self.down = self.carried.0 + rx.saturating_sub(base.0);
        self.up = self.carried.1 + tx.saturating_sub(base.1);
    }

    /// The adapter is a new one (the phone plugged in again): its counters
    /// start over, and what the old one had moved stays in the session's count.
    fn rebase(&mut self) {
        self.carried = (self.down, self.up);
        self.base = None;
        self.last = None;
    }

    fn traffic(&self) -> Traffic {
        Traffic {
            up: self.up,
            down: self.down,
            rate_up: self.rate_up,
            rate_down: self.rate_down,
            hist_up: self.hist_up.iter().copied().collect(),
            hist_down: self.hist_down.iter().copied().collect(),
        }
    }
}

struct Session {
    id: u64,
    mode: Mode,
    serial: Option<String>,
    hardware: Option<String>,
    phone_name: String,
    phase: Phase,
    since_ms: Option<u64>,
    proxy: Option<Proxy>,
    relay: Option<Arc<Relay>>,
    /// This computer's proxy setting points at the relay now.
    proxy_set: bool,
    /// The setting cannot be switched here: the address is to be given by hand.
    manual: bool,
    /// Another program's setting is in place instead of the relay's: apps
    /// follow that setting, and the page offers "Use again". While the
    /// session waits: the phone's return will leave the setting as it is,
    /// and not point this computer at the relay by itself.
    proxy_lost: bool,
    /// What carries this computer's apps in the relay's place then, as the
    /// setting names it: another proxy's address, a setup script's address,
    /// or empty for no proxy at all.
    proxy_other: Option<String>,
    /// Counts each change of the three above, so a look at the setting that
    /// began before a change does not write over it ([`look_at_setting`]).
    setting_seq: u64,
    /// While the session waits: why the wait began, in a few words ("The
    /// connection to the phone ended"). The waiting line is made of this
    /// each time what the line says of the setting changes ([`say_waiting`]).
    wait_why: String,
    /// While the session waits: another program's setting was in place of
    /// the relay's when the wait began, as the wait's own put back found it.
    /// The waiting line says new connections "were not going through" the
    /// phone then, and "will not" for a setting changed since.
    wait_lost: bool,
    /// While the session waits: what holds the session up besides the phone
    /// being away ([`Hitch`]).
    wait_hitch: Hitch,
    adapter: Option<Adapter>,
    adapter_traffic: AdapterTraffic,
    phone_net: Option<PhoneNet>,
    ping_ms: Option<u32>,
    stealth: bool,
    stopping: Arc<AtomicBool>,
    /// The session's own lists of what went through. A relay is only ever
    /// started with the lists of the session it is for: one started by a
    /// session that has ended meanwhile closes with that session's lists,
    /// never with the next session's.
    watch: Arc<Watch>,
    whose: Whose,
}

struct Hub {
    app: Option<AppHandle>,
    session: Option<Session>,
    next_id: u64,
    /// Why the last start did not work, until the next start.
    failure: Option<String>,
    watch: Arc<Watch>,
    rules: Arc<Rules>,
    settings: Settings,
    settings_path: Option<PathBuf>,
}

fn hub() -> &'static Mutex<Hub> {
    static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
    HUB.get_or_init(|| {
        Mutex::new(Hub {
            app: None,
            session: None,
            next_id: 0,
            failure: None,
            watch: Arc::new(Watch::default()),
            rules: Arc::new(Rules::load(None)),
            settings: Settings::default(),
            settings_path: None,
        })
    })
}

/// What the session calls for of "Every program" now (every.rs): a helper for
/// the relay's port while a session through the app has a relay, carrying
/// while that session is on with the phone there to carry. The other two ways
/// are networks of the phone's own that every program is on already.
fn every_wants(hub: &Hub) -> Option<every::Want> {
    let s = hub.session.as_ref()?;
    let relay = s.proxy.as_ref()?;
    every_want(s.id, s.mode, s.serial.clone(), &s.phase, relay.port(), matches!(relay.shared.route(), Route::Phone(_)))
}

/// The same, of a session whose relay is on `relay_port`: `phone_carries` is
/// the relay having the phone to hand connections to.
fn every_want(session: u64, mode: Mode, serial: Option<String>, phase: &Phase, relay_port: u16, phone_carries: bool) -> Option<every::Want> {
    let serial = serial?;
    (mode == Mode::Phone).then_some(every::Want { session, relay_port, carry: matches!(phase, Phase::On) && phone_carries, serial })
}

/// The phones adb has ready, `(serial, name)`, from each look at the device
/// list: a phone an earlier run of the app left in airplane mode gets its
/// networks back once its USB port is read as sharing no more (every.rs,
/// `recover_airplane`).
pub fn recover_airplane(phones: &[(String, String)]) {
    every::recover_airplane(phones);
}

/// "Every program", looked at a few times a second: what the session calls
/// for is made so (every.rs, `reconcile`). The session's own code takes no
/// part: a session that begins to wait for the phone, or comes back, is seen
/// here within the look's own time.
fn watch_every() {
    loop {
        thread::sleep(Duration::from_millis(400));
        let (enabled, want) = {
            let hub = hub().lock().unwrap();
            (hub.settings.every_program, every_wants(&hub))
        };
        every::reconcile(enabled, want);
    }
}

/// This computer, as the page calls it (src/lib/host.ts, THIS_COMPUTER): the
/// steps and the waiting line show right under the page's own words.
fn this_computer() -> &'static str {
    if cfg!(target_os = "macos") {
        "this Mac"
    } else {
        "this PC"
    }
}

fn changed(app: &AppHandle) {
    let _ = app.emit(CHANGED, ());
}

/// One start or one end of a session at a time. A Stop takes the session out
/// of the hub at once and then needs a moment to end it (the relay closing,
/// the phone's helper stopping, the proxy setting put back): a Start pressed
/// in that moment waits here until the end is done, and so do Put back and the
/// quit. Held only for making a session, never for the seconds a start takes,
/// so Stop always gets in to cancel a start.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the page is told of a session is told whole. The start of a wait has
/// two halves, the session marked waiting and the put back that looks at the
/// proxy setting ([`begin_waiting`]), and nothing that answers the page (the
/// status, the close button's question) reads the session between the two:
/// each holds this for its own look at the setting and its reading, and the
/// start of a wait holds it from its first half to its last.
///
/// Always the first lock taken, never while the hub or the setting's own
/// lock is held: so nothing waits for this with a lock in hand.
fn telling() -> MutexGuard<'static, ()> {
    static TELLING: Mutex<()> = Mutex::new(());
    TELLING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// At start: the settings, the block list, and a proxy setting a previous run left behind.
pub fn init(app: &AppHandle) {
    let dir = app.path().app_config_dir().ok();
    sysproxy::init(dir.as_ref().map(|d| d.join("internet-proxy-saved.json")));
    sysproxy::repair();
    let settings_path = dir.as_ref().map(|d| d.join("internet.json"));
    let settings = settings_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Settings>(&t).ok())
        .unwrap_or_default();
    {
        let mut hub = hub().lock().unwrap();
        hub.app = Some(app.clone());
        hub.rules = Arc::new(Rules::load(dir.map(|d| d.join("internet-blocks.json"))));
        hub.settings = settings;
        hub.settings_path = settings_path;
    }
    every::init(app);
    {
        let app = app.clone();
        every::when_changed(move || changed(&app));
    }
    if let Err(e) = thread::Builder::new().name("net-every".into()).spawn(watch_every) {
        log::warn!("internet: every program: no thread to look after the adapter ({e})");
    }
}

/// At quit, and when Windows ends the session (the window library runs the same
/// exit for a shutdown or a sign-out): the sharing ends and the proxy setting
/// is put back, before the process goes.
pub fn shutdown() {
    let _turn = turn();
    let session = hub().lock().unwrap().session.take();
    if let Some(s) = session {
        log::info!("internet: the app is quitting, ending the sharing");
        let _ = teardown(s);
    }
    // The adapter's helper ends with the app: told here, and ending by itself
    // all the same when the app's line to it closes.
    every::off();
    // Nothing points from here on, whatever start is still on its way; and a
    // copy still waiting (a put back that failed earlier) gets its last try.
    if let Err(e) = sysproxy::close() {
        log::warn!("internet: could not put the proxy setting back at quit: {e}");
    }
}

/// The sharing as the close button's question needs it, while the sharing is
/// on or on its way: quitting ends it, so the close asks first (quit.rs).
///
/// The question says what closes, and so which way this computer's apps go
/// now: it is told the way of the session, whose network the session goes
/// out by (the question names no more than the page does) and what the
/// session is doing, the page's own words made of the three (`closeRow`,
/// model.ts). Before, the question had the phone's name alone and said "The
/// internet through" the phone whatever the session was doing: with another
/// program's proxy carrying the apps, while waiting for the phone, and for a
/// USB tethering or a Wi-Fi network that stays up when the app has gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sharing {
    pub mode: Mode,
    pub whose: Whose,
    pub phone_name: String,
    /// "starting", "on" (the relay carries this computer's apps), "unused"
    /// (on, and another program's proxy setting carries the apps) or
    /// "waiting" (the phone is away, and the computer on its own internet).
    pub state: &'static str,
}

impl Sharing {
    /// For the log.
    pub fn describe(&self) -> String {
        let by = match (self.mode, self.whose) {
            (Mode::Usb, Whose::Unchecked) => "over USB tethering".to_string(),
            (Mode::Hotspot, Whose::Unchecked) => "over the Wi-Fi network".to_string(),
            _ => format!("through {}", self.phone_name),
        };
        format!("the internet {by} ({})", self.state)
    }
}

pub fn sharing() -> Option<Sharing> {
    let _whole = telling();
    look_now();
    hub().lock().unwrap().session.as_ref().map(|s| Sharing {
        mode: s.mode,
        whose: s.whose,
        phone_name: s.phone_name.clone(),
        state: match &s.phase {
            Phase::Waiting { .. } => "waiting",
            // With "Every program" carrying, the programs go through the phone whatever the
            // proxy setting says: the session is in use (every.rs).
            Phase::On if s.proxy_lost && !(s.mode == Mode::Phone && every::carrying()) => "unused",
            Phase::On => "on",
            _ => "starting",
        },
    })
}

/// The session's look at the setting, made now: for an answer that says
/// which way the apps go while a session is on ([`look_at_setting`]), and
/// what the phone's return will do while one waits ([`look_while_waiting`]).
fn look_now() {
    let now = hub().lock().unwrap().session.as_ref().map(|s| (s.id, s.phase.clone()));
    match now {
        Some((id, Phase::On)) => {
            look_at_setting(id);
        }
        Some((id, Phase::Waiting { .. })) => {
            look_while_waiting(id);
        }
        _ => {}
    }
}

/// Ends a session. True when the proxy setting was put back by this; an error
/// is a setting that could not be put back, for the page to say.
fn teardown(mut s: Session) -> Result<bool, String> {
    s.stopping.store(true, Ordering::SeqCst);
    // "Every program": the adapter's routes go before the relay does, so no
    // program is sent into a relay that is closing (every.rs).
    every::rest(s.id);
    // The setting first, so every app is back on its own way at once. The copy
    // on disk says whether there is one to put back, whatever the session
    // believes: a put back that failed while waiting is tried again here.
    let first = sysproxy::put_back_for(s.id);
    if let Err(e) = &first {
        log::warn!("internet: could not put the proxy setting back: {e}");
    }
    if let Some(mut p) = s.proxy.take() {
        p.stop();
    }
    if let Some(r) = s.relay.take() {
        r.stop();
    }
    s.watch.rest();
    #[cfg(test)]
    tests::pause_point("the end of a session, before its last put back");
    // Once more, the relay gone, and the session's say over the setting ends
    // with it: a failure above gets its second try, and the relay's address in
    // place with no copy left is a leftover now.
    let second = sysproxy::end(s.id);
    match (first, second) {
        (Ok(a), Ok(b)) => Ok(a || b),
        (Err(_), Ok(b)) => Ok(b),
        (_, Err(e)) => {
            log::warn!("internet: the proxy setting is still not back: {e}");
            Err(e)
        }
    }
}

// ── the page's view ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    pub mode: Option<Mode>,
    pub serial: Option<String>,
    pub phone_name: Option<String>,
    pub since_ms: Option<u64>,
    pub port: Option<u16>,
    /// "set" (this computer points at the relay), "manual" (give the address by hand), "unseen"
    /// (the session waits, its put back could not be made, and Windows does not say what the
    /// setting is: [`Hitch::Unseen`]), or "off".
    pub proxy: &'static str,
    /// Another program's proxy setting is in place instead of the relay's:
    /// this computer's apps follow that one, not the relay. While the
    /// session waits for the phone: the phone's return will leave the
    /// setting as it is, by what Windows says the setting is at this answer
    /// (sysproxy.rs, `returns`), so the page promises no return through the
    /// phone then.
    pub proxy_lost: bool,
    /// What carries this computer's apps then, as the setting names it:
    /// another proxy's address, a setup script's address, or empty for no
    /// proxy at all. None while the relay carries the apps, while a session
    /// waits with the setting as its own wait left it, and with no session.
    pub proxy_other: Option<String>,
    /// Another program set a proxy of its own while the relay had the
    /// setting, and the session's end left that setting in place
    /// (sysproxy.rs): the proxy in use now (an address, or empty for none),
    /// while the copy of the setting from before waits for Put back. None
    /// otherwise, and while a session is there.
    pub proxy_kept: Option<String>,
    /// What the hero shows: the relay's count with the phone, the adapter's otherwise.
    pub traffic: Traffic,
    pub phone: Option<PhoneNet>,
    pub ping_ms: Option<u32>,
    pub connect_ms: Option<u32>,
    pub open: u32,
    pub apps: Vec<AppRow>,
    pub adapter: Option<Adapter>,
    pub stealth: bool,
    pub failure: Option<String>,
    pub blocks: usize,
    /// This computer's proxy setting can be switched by the app.
    pub can_set_proxy: bool,
    /// Whose network the session goes out by. None with no session.
    pub whose: Option<Whose>,
    /// "Every program": the adapter that takes the programs that do not follow the proxy setting (every.rs).
    pub every: every::Every,
}

#[tauri::command(async)]
pub fn net_status() -> Status {
    /// The session as the hub has it now.
    struct Now {
        phase: Phase,
        mode: Mode,
        serial: Option<String>,
        phone_name: String,
        since_ms: Option<u64>,
        relay: Option<Arc<proxy::Shared>>,
        proxy_set: bool,
        unseen: bool,
        manual: bool,
        proxy_lost: bool,
        proxy_other: Option<String>,
        adapter_traffic: Traffic,
        phone: Option<PhoneNet>,
        ping_ms: Option<u32>,
        adapter: Option<Adapter>,
        stealth: bool,
        whose: Whose,
    }
    // What the hub holds is copied out and the hub let go before anything
    // else is asked: the lists and the block list have locks of their own,
    // and the hub is what Stop and the close button wait for.
    let (rules, watch, stealth, failure, now) = {
        // The look and the reading are one answer: the start of a wait is not read half done (`telling`).
        let _whole = telling();
        // The page's title says which way this computer's apps go, and the
        // waiting line what the phone's return will do: both are made of this
        // answer, so the setting is looked at now, not taken from the
        // session's last look, which may be ten seconds old.
        look_now();
        let hub = hub().lock().unwrap();
        let now = hub.session.as_ref().map(|s| Now {
            phase: s.phase.clone(),
            mode: s.mode,
            serial: s.serial.clone(),
            phone_name: s.phone_name.clone(),
            since_ms: s.since_ms,
            relay: s.proxy.as_ref().map(|p| p.shared.clone()),
            proxy_set: s.proxy_set,
            unseen: s.wait_hitch == Hitch::Unseen && matches!(s.phase, Phase::Waiting { .. }),
            manual: s.manual,
            proxy_lost: s.proxy_lost,
            proxy_other: s.proxy_other.clone(),
            adapter_traffic: s.adapter_traffic.traffic(),
            phone: s.phone_net.clone(),
            ping_ms: s.ping_ms,
            adapter: s.adapter.clone(),
            stealth: s.stealth,
            whose: s.whose,
        });
        (hub.rules.clone(), hub.watch.clone(), hub.settings.stealth, hub.failure.clone(), now)
    };
    let blocks = rules.count();
    let apps = watch.apps();
    let every = every::status();
    let Some(s) = now else {
        return Status {
            phase: Phase::Off,
            mode: None,
            serial: None,
            phone_name: None,
            since_ms: None,
            port: None,
            proxy: "off",
            proxy_lost: false,
            proxy_other: None,
            proxy_kept: sysproxy::kept_beside(),
            traffic: Traffic::default(),
            phone: None,
            ping_ms: None,
            connect_ms: None,
            open: 0,
            apps,
            adapter: None,
            stealth,
            failure,
            blocks,
            can_set_proxy: sysproxy::supported(),
            whose: None,
            every,
        };
    };
    // Named only with another program's setting in place, while the session is on or waits.
    let proxy_other = if s.proxy_lost && matches!(s.phase, Phase::On | Phase::Waiting { .. }) { s.proxy_other } else { None };
    Status {
        phase: s.phase,
        mode: Some(s.mode),
        serial: s.serial,
        phone_name: Some(s.phone_name),
        since_ms: s.since_ms,
        port: s.relay.as_ref().map(|r| r.port),
        proxy: if s.unseen {
            "unseen"
        } else if s.proxy_set {
            "set"
        } else if s.manual && s.relay.is_some() {
            "manual"
        } else {
            "off"
        },
        proxy_lost: s.proxy_lost,
        proxy_other,
        proxy_kept: None,
        traffic: match s.mode {
            Mode::Phone => watch.traffic(),
            _ => s.adapter_traffic,
        },
        phone: s.phone,
        ping_ms: s.ping_ms,
        connect_ms: s.relay.as_ref().and_then(|r| r.connect_ms()),
        open: watch.open_count(),
        apps,
        adapter: s.adapter,
        stealth: s.stealth,
        failure: None,
        blocks,
        can_set_proxy: sysproxy::supported(),
        whose: Some(s.whose),
        every,
    }
}

#[tauri::command(async)]
pub fn net_app(key: String) -> Option<AppDetail> {
    let watch = hub().lock().unwrap().watch.clone();
    let mut detail = watch.detail(&key)?;
    whole_sites(&mut detail.sites);
    Some(detail)
}

/// The whole website each row's address is part of, where the system knows:
/// what a block of "every address under" a name is offered for.
fn whole_sites(rows: &mut [SiteRow]) {
    for row in rows {
        row.site = site::site_of(&row.host);
    }
}

/// An app's own icon, by its program file's path: a PNG data URL, or none.
#[tauri::command(async)]
pub fn net_icon(path: String) -> Option<String> {
    owner::icon(&path)
}

#[tauri::command(async)]
pub fn net_sites() -> Vec<SiteRow> {
    let watch = hub().lock().unwrap().watch.clone();
    let mut rows = watch.sites();
    whole_sites(&mut rows);
    rows
}

/// The apps a search finds, by their keys: by name, program file, or any website an app reached.
#[tauri::command(async)]
pub fn net_search(query: String) -> Vec<String> {
    let watch = hub().lock().unwrap().watch.clone();
    watch.search(&query)
}

#[tauri::command(async)]
pub fn net_clear() {
    let watch = hub().lock().unwrap().watch.clone();
    watch.clear();
}

// ── settings ────────────────────────────────────────────────────────────

#[tauri::command(async)]
pub fn net_settings() -> Settings {
    hub().lock().unwrap().settings.clone()
}

#[tauri::command(async)]
pub fn net_set_settings(settings: Settings) -> Settings {
    let mut hub = hub().lock().unwrap();
    let mut s = settings;
    if s.port < 1024 {
        s.port = DEFAULT_PORT;
    }
    // "Every program" turned on: a start that failed before is tried again,
    // which is what turning the switch on asks for (every.rs).
    if s.every_program && !hub.settings.every_program {
        every::again();
    }
    hub.settings = s.clone();
    if let Some(path) = &hub.settings_path {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&s) {
            let _ = std::fs::write(path, text);
        }
    }
    s
}

// ── blocks ──────────────────────────────────────────────────────────────

#[tauri::command(async)]
pub fn net_blocks() -> Vec<Rule> {
    let rules = hub().lock().unwrap().rules.clone();
    rules.list()
}

/// Blocks an app or a website, and closes what the block covers that is open now.
#[tauri::command(async)]
pub fn net_block(rule: NewRule) -> Result<(Rule, usize), String> {
    let (rules, watch) = {
        let hub = hub().lock().unwrap();
        (hub.rules.clone(), hub.watch.clone())
    };
    let rule = rules.add(rule)?;
    let why = rule.reason();
    let cut = watch.cut(|f| rule.matches(&f.app.who.exe, &f.site.host), &why);
    log::info!("internet: blocked {:?} {:?} {:?}, {cut} open connection(s) closed", rule.kind, rule.exe, rule.site);
    Ok((rule, cut))
}

#[tauri::command(async)]
pub fn net_unblock(id: u64) -> bool {
    let rules = hub().lock().unwrap().rules.clone();
    rules.remove(id)
}

// ── start and stop ──────────────────────────────────────────────────────

/// Starts sharing the phone's internet. Returns at once: the steps show on the
/// page as they go (`net_status`), and so does a failure.
#[tauri::command(async)]
pub fn net_start(
    app: AppHandle,
    mode: Mode,
    serial: Option<String>,
    hardware: Option<String>,
    name: Option<String>,
) -> Result<(), String> {
    let id = open_session(mode, serial, hardware, name)?;
    changed(&app);
    thread::Builder::new()
        .name("net-start".into())
        .spawn(move || run(app, id))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// A new session in the hub, its start still to run. Waits for the end of the
/// session before, if that end is still going on ([`turn`]).
fn open_session(mode: Mode, serial: Option<String>, hardware: Option<String>, name: Option<String>) -> Result<u64, String> {
    let _turn = turn();
    let id = {
        let mut hub = hub().lock().unwrap();
        if hub.session.is_some() {
            return Err("The sharing is already on.".into());
        }
        if mode == Mode::Phone && serial.is_none() {
            return Err("Connect your phone first.".into());
        }
        hub.next_id += 1;
        let id = hub.next_id;
        hub.failure = None;
        // The page goes on showing the last session's lists after its end, until the next session's take their place.
        let watch = Arc::new(Watch::default());
        hub.watch = watch.clone();
        let stealth = hub.settings.stealth;
        hub.settings.mode = mode;
        hub.session = Some(Session {
            id,
            mode,
            serial,
            hardware,
            phone_name: name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "your phone".into()),
            phase: Phase::Starting { step: 1, steps: 3, text: String::new() },
            since_ms: None,
            proxy: None,
            relay: None,
            proxy_set: false,
            manual: false,
            proxy_lost: false,
            proxy_other: None,
            setting_seq: 0,
            wait_why: String::new(),
            wait_lost: false,
            wait_hitch: Hitch::None,
            adapter: None,
            adapter_traffic: AdapterTraffic::default(),
            phone_net: None,
            ping_ms: None,
            stealth,
            stopping: Arc::new(AtomicBool::new(false)),
            watch,
            // Through the app the phone's own helper carries everything. A network is the phone's once the phone has said so.
            whose: if mode == Mode::Phone { Whose::Phone } else { Whose::Unchecked },
        });
        id
    };
    // From here on this session is the one that may point this computer at its relay, and no session before it.
    sysproxy::allow(id);
    Ok(id)
}

#[tauri::command(async)]
pub fn net_stop(app: AppHandle) -> Result<(), String> {
    let back = close_session();
    changed(&app);
    back
}

/// Ends the session, if there is one. An error is a proxy setting that could not be put back.
fn close_session() -> Result<(), String> {
    let _turn = turn();
    let session = hub().lock().unwrap().session.take();
    match session {
        Some(s) => {
            log::info!("internet: stopping the sharing on {}", s.phone_name);
            teardown(s).map(|_| ())
        }
        None => Ok(()),
    }
}

/// Puts this computer's proxy setting back, whatever the app thinks is going
/// on: the help menu's way out for someone whose internet seems stuck.
#[tauri::command(async)]
pub fn net_put_back(app: AppHandle) -> Result<bool, String> {
    let back = put_back_all();
    changed(&app);
    back
}

/// Ends the session and puts the setting back, as one step no start gets into.
/// The person asked: the setting from before goes back over whatever is in
/// place, a proxy another program set meanwhile too (which a session's end by
/// itself leaves alone).
fn put_back_all() -> Result<bool, String> {
    let _turn = turn();
    let session = hub().lock().unwrap().session.take();
    let ended = session.map(teardown);
    let now = sysproxy::put_back()?;
    // The note of a start that may have left the setting pointed at the app has had its answer.
    {
        let mut hub = hub().lock().unwrap();
        if let Some(reason) = hub.failure.as_deref().and_then(|f| f.strip_suffix(START_SETTING_OWED)) {
            hub.failure = Some(reason.trim_end().to_string());
        }
    }
    Ok(now || matches!(ended, Some(Ok(true))))
}

/// Keeps the proxy setting another program made while the sharing was on:
/// the copy of the setting from before is dropped, and the page stops
/// offering it. True when there was a copy.
#[tauri::command(async)]
pub fn net_keep_proxy(app: AppHandle) -> Result<bool, String> {
    let kept = keep_setting();
    changed(&app);
    kept
}

fn keep_setting() -> Result<bool, String> {
    let _turn = turn();
    // A session's copy is the session's: it goes back at the session's end.
    if hub().lock().unwrap().session.is_some() {
        return Err("Stop the sharing first.".into());
    }
    sysproxy::forget()
}

/// Points this computer at the relay again, after another program changed the setting.
#[tauri::command(async)]
pub fn net_repoint(app: AppHandle) -> Result<(), String> {
    let (id, port) = {
        let hub = hub().lock().unwrap();
        let s = hub.session.as_ref().filter(|s| matches!(s.phase, Phase::On)).ok_or("The sharing is not on.")?;
        (s.id, s.proxy.as_ref().map(|p| p.port()).ok_or("The sharing is not on.")?)
    };
    // The copy saved at the start is still the person's own: only the pointing again.
    point(id, port)?;
    changed(&app);
    Ok(())
}

/// The session `id`, if it is still the one: a stop or a newer start ends a worker's say.
fn with_session<T>(id: u64, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
    let mut hub = hub().lock().unwrap();
    match hub.session.as_mut() {
        Some(s) if s.id == id && !s.stopping.load(Ordering::SeqCst) => Some(f(s)),
        _ => None,
    }
}

fn step(app: &AppHandle, id: u64, step: u8, steps: u8, text: String) {
    log::info!("internet: [{step}/{steps}] {text}");
    if with_session(id, |s| s.phase = Phase::Starting { step, steps, text }).is_some() {
        changed(app);
    }
}

const STOPPED: &str = "stopped";

fn run(app: AppHandle, id: u64) {
    let Some(mode) = with_session(id, |s| s.mode) else { return };
    let result = match mode {
        Mode::Phone => start_phone(&app, id),
        Mode::Usb | Mode::Hotspot => start_adapter(&app, id, mode),
    };
    match result {
        Ok(()) => {
            let started = with_session(id, |s| {
                s.phase = Phase::On;
                s.since_ms = Some(watch::now_ms());
                (s.phone_name.clone(), s.stopping.clone(), s.whose, s.adapter.as_ref().map(|a| a.name.clone()))
            });
            let Some((name, stopping, whose, adapter)) = started else { return };
            match (whose, adapter) {
                (Whose::Unchecked, Some(adapter)) => {
                    log::info!("internet: this computer is online over {adapter}; no phone could be asked whose network {adapter} is")
                }
                _ => log::info!("internet: this computer is online through {name}"),
            }
            changed(&app);
            spawn_sampler(app.clone(), id, stopping.clone());
            spawn_probe(app.clone(), id, stopping);
        }
        Err(why) if why == STOPPED => {}
        Err(why) => {
            log::warn!("internet: could not start: {why}");
            fail_session(id, why);
            changed(&app);
        }
    }
}

/// What the page is told beside the reason, where a start that did not work
/// may have left this computer pointed at the relay.
const START_SETTING_OWED: &str = "The proxy setting may still point at the app: press Put back under Settings, More.";

/// A start that did not work: the session `id` ends, if it is still the one, and the page is told why.
///
/// The start's own ending puts back whatever the start changed. Where that
/// put back is not known to be made (a pointing that took effect and could
/// not be read back, with Windows still not saying what the setting is), the
/// page is told so beside the reason, with where the Put back button is:
/// nothing else tries again before the next ending (Put back, the quit, the
/// next start). Seen on a real run: the page said why the start did not
/// work, and nothing of the relay's address still in use.
fn fail_session(id: u64, why: String) {
    let _turn = turn();
    let ended = {
        let mut hub = hub().lock().unwrap();
        if hub.session.as_ref().is_some_and(|s| s.id == id) {
            hub.failure = Some(why.clone());
            hub.session.take()
        } else {
            None
        }
    };
    if let Some(s) = ended {
        if teardown(s).is_err() {
            hub().lock().unwrap().failure = Some(format!("{why} {START_SETTING_OWED}"));
        }
    }
}

/// Points this computer at the relay on `port`, or notes that it is for the
/// person to do here. A failure that changed nothing leaves the setting and
/// the copy on disk as before. One that may have changed the setting (the
/// change not read back as asked) keeps the copy of the setting from before
/// for the endings after (sysproxy.rs, `point`).
fn point(id: u64, port: u16) -> Result<(), String> {
    if !sysproxy::supported() {
        with_session(id, |s| s.manual = true);
        return Ok(());
    }
    match sysproxy::point_at(id, &format!("127.0.0.1:{port}")) {
        Ok(()) => pointed(id),
        // The session has ended, or a newer one has begun: this start is no longer wanted.
        Err(sysproxy::Refused::NotYours) => Err(STOPPED.into()),
        Err(sysproxy::Refused::Failed(why)) => Err(why),
    }
}

/// This computer points at the relay of the session `id`: the session is
/// told, if it is still there.
fn pointed(id: u64) -> Result<(), String> {
    if with_session(id, |s| {
        s.proxy_set = true;
        s.proxy_lost = false;
        s.proxy_other = None;
        s.setting_seq += 1;
    })
    .is_none()
    {
        // Stopped meanwhile. The session's end puts the setting back whenever
        // the pointing landed; this is its second pair of hands, and does
        // nothing once the setting is another session's.
        let _ = sysproxy::put_back_for(id);
        return Err(STOPPED.into());
    }
    Ok(())
}

/// Starts the relay for the session `id`, with that session's own lists, and
/// hands the relay to the session. A start that comes here after its session
/// has ended (cancelled, or stopped and started again meanwhile) starts
/// nothing: a relay must never get the lists of another session, whose
/// connections its closing would end.
fn install_relay(id: u64, port: u16, route: Route) -> Result<u16, String> {
    let (watch, rules) = {
        let hub = hub().lock().unwrap();
        let s = hub
            .session
            .as_ref()
            .filter(|s| s.id == id && !s.stopping.load(Ordering::SeqCst))
            .ok_or(STOPPED)?;
        (s.watch.clone(), hub.rules.clone())
    };
    let proxy = Proxy::start(port, route, watch, rules)?;
    let port = proxy.port();
    if with_session(id, |s| s.proxy = Some(proxy)).is_none() {
        return Err(STOPPED.into());
    }
    Ok(port)
}

/// After a start that turned the phone's networks off and on (every.rs,
/// `before_start`), the session's proof of the internet is tried again for
/// this long: the phone's own network can take a few seconds more to carry
/// connections, and a VPN over it to connect again.
const REACH_SETTLE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(20) };
const REACH_AGAIN: Duration = if cfg!(test) { Duration::from_millis(5) } else { Duration::from_secs(1) };

/// The session's proof that the phone reaches the internet: `open`, a
/// connection through the relay, tried again for `settle` while `still` (the
/// session on). Ok with the number of tries, Err with the last answer.
fn reach(open: impl Fn() -> Result<(), String>, settle: Duration, still: impl Fn() -> bool) -> Result<u32, String> {
    let t0 = Instant::now();
    let mut tries = 0;
    loop {
        tries += 1;
        match open() {
            Ok(()) => return Ok(tries),
            Err(e) if t0.elapsed() < settle && still() => {
                log::info!("internet: no connection through the phone yet ({e}), trying again");
                thread::sleep(REACH_AGAIN);
            }
            Err(e) => return Err(e),
        }
    }
}

/// A test build only (the `test-slow-start` feature, left out of every release
/// build): with OADX_SLOW_FIRST_CONNECTION_MS set, the session's first
/// connection through the phone waits that long first, a minute at most, as
/// with a VPN slow to carry connections again after the start's airplane mode.
/// A session that ends meanwhile ends the wait.
#[cfg(feature = "test-slow-start")]
fn slow_first_connection(name: &str, still: impl Fn() -> bool) {
    let Some(ms) = std::env::var("OADX_SLOW_FIRST_CONNECTION_MS").ok().and_then(|v| v.trim().parse::<u64>().ok()) else { return };
    let wait = Duration::from_millis(ms.min(60_000));
    log::warn!("internet: a test build's slow start: the first connection through {name} waits {} ms first", wait.as_millis());
    let until = Instant::now() + wait;
    while Instant::now() < until && still() {
        thread::sleep(Duration::from_millis(200));
    }
}

fn start_phone(app: &AppHandle, id: u64) -> Result<(), String> {
    let (serial, name, port, every) = {
        let hub = hub().lock().unwrap();
        let s = hub.session.as_ref().filter(|s| s.id == id).ok_or(STOPPED)?;
        (s.serial.clone().ok_or("Connect your phone first.")?, s.phone_name.clone(), hub.settings.port, hub.settings.every_program)
    };
    // "Every program" on: the phone's USB port goes to sharing before the
    // relay starts, so a phone that restarts its adb service at the switch
    // does so before the session has a relay running on it (every.rs). With
    // the phone's VPN on, the phone's Wi-Fi and mobile data are off from
    // before the sharing starts until the sharing is on the app's network.
    let blinked = every::before_start(every, id, &serial, &name, &|text| step(app, id, 1, 3, text.to_string()));
    step(app, id, 1, 3, format!("Starting the helper on {name}"));
    let relay = Relay::start(app, &serial).map_err(|e| format!("The helper did not start on {name}: {e}"))?;
    if with_session(id, |s| s.relay = Some(relay.clone())).is_none() {
        relay.stop();
        return Err(STOPPED.into());
    }

    step(app, id, 2, 3, format!("Checking how {name} is online"));
    match relay.status() {
        Ok(net) => {
            log::info!("internet: {name} says it is on {} (vpn {}, validated {})", net.transport, net.vpn, net.validated);
            with_session(id, |s| s.phone_net = Some(net));
        }
        Err(e) => log::warn!("internet: {name} did not say how it is online ({e})"),
    }
    // A test build's slow start only: no release build has it.
    #[cfg(feature = "test-slow-start")]
    slow_first_connection(&name, || with_session(id, |_| ()).is_some());
    // The proof is a connection: what the phone says about its network is for
    // the page, and a phone may not say, or say wrong. Right after a start
    // that turned the phone's networks off and on, tried again for a while.
    let t0 = Instant::now();
    let open = || relay.open("connectivitycheck.gstatic.com", 443).or_else(|_| relay.open("1.1.1.1", 443)).map(|_| ());
    let settle = if blinked { REACH_SETTLE } else { Duration::ZERO };
    match reach(open, settle, || with_session(id, |_| ()).is_some()) {
        Ok(tries) => log::info!("internet: {name} reached the internet in {} ms ({tries} tries)", t0.elapsed().as_millis()),
        Err(e) => {
            return Err(format!(
                "{name} could not reach the internet ({e}). Turn on mobile data or Wi-Fi on {name}, then try again."
            ))
        }
    }

    step(app, id, 3, 3, format!("Pointing {} at the phone", this_computer()));
    let port = install_relay(id, port, Route::Phone(relay))?;
    point(id, port)
}

/// Whether the network a session went online on is still there: the adapter
/// up, at the address and with the way out it had then. A Wi-Fi adapter that
/// has moved from the phone's hotspot to another network is up too, with
/// another address or another way out, and is the phone's network no more.
///
/// Or with the very same address and way out: private addresses repeat, and
/// every old Android hotspot hands out the same ones. So the way out's
/// hardware address, kept from when the session went online, is asked for
/// again (`way_out_now`): another one at the same address is another network.
/// With no answer then or now nothing has been shown to have changed, and a
/// network is not called gone for a question nobody answered.
///
/// None while the network is there as it was; else what has changed, in
/// words for the log.
fn network_change(
    was: &Adapter,
    now: &[Adapter],
    way_out_now: impl FnOnce(&Adapter) -> Option<adapters::Mac>,
) -> Option<&'static str> {
    let Some(same) = now
        .iter()
        .find(|a| a.index == was.index && a.up && a.ipv4.is_some() && a.ipv4 == was.ipv4 && a.gateway == was.gateway)
    else {
        return Some("the adapter is gone, down, or at another address or way out");
    };
    match (was.gateway_mac, way_out_now(same)) {
        (Some(then), Some(now)) if then != now => Some("another device answers at the way out's address: another network with the same addresses"),
        _ => None,
    }
}

/// What a session that waits goes on over, of what is up now. A session that
/// went online on a network known as the phone's own goes on only on the
/// phone's own: on anything else, and while the phone cannot be asked, it
/// waits. One that began with no phone to ask goes on as it began, never on a
/// network a phone has since said is not its own; and the phone saying "mine"
/// makes it the phone's from there.
fn goes_on(found: adapters::Pick, was: Whose) -> Option<(Adapter, Whose)> {
    match found {
        adapters::Pick::Phones(a) => Some((a, Whose::Phone)),
        adapters::Pick::Unchecked(a) if was == Whose::Unchecked => Some((a, Whose::Unchecked)),
        _ => None,
    }
}

/// The kind of network a session of the USB tethering or the hotspot way goes out by.
fn kind_of(mode: Mode) -> adapters::Kind {
    if mode == Mode::Usb {
        adapters::Kind::UsbTether
    } else {
        adapters::Kind::Wifi
    }
}

/// What the phone says of its own networks now (the addresses it holds, the
/// computers next to it), asked of the phone itself over whichever of its adb
/// links is up, the one the session began on first. `all` is what this
/// computer has up: the phone tries this computer's addresses on networks of
/// `kind` before it answers (adapters.rs, `ask`). None when there is no phone
/// to ask (none chosen, or the phone is off the cable and off Wi-Fi
/// debugging) or the phone did not answer: nothing is known then, and nothing
/// is taken for granted.
fn ask_phone(
    app: &AppHandle,
    serial: Option<&str>,
    hardware: Option<&str>,
    quiet: bool,
    all: &[Adapter],
    kind: adapters::Kind,
) -> Option<adapters::PhoneSays> {
    if serial.is_none() && hardware.is_none() {
        return None;
    }
    let reach: Vec<Ipv4Addr> = all.iter().filter(|a| a.kind == kind && a.up).filter_map(|a| a.ipv4).collect();
    let question = adapters::ask(&reach);
    let devices = adb::recent_devices(app, Duration::from_secs(3));
    let mut ready: Vec<&adb::DeviceInfo> = devices
        .iter()
        .filter(|d| d.state == "device")
        .filter(|d| Some(d.serial.as_str()) == serial || (hardware.is_some() && d.hardware_serial.as_deref() == hardware))
        .collect();
    ready.sort_by_key(|d| if Some(d.serial.as_str()) == serial { 0 } else { 1 });
    ready.into_iter().find_map(|d| {
        let args = ["-s", d.serial.as_str(), "shell", question.as_str()];
        // The phone's try at each address of this computer is a second when nothing answers the ping.
        let limit = Duration::from_secs(4 + reach.len().min(3) as u64);
        let answer = if quiet { adb::run_adb_quiet_timeout(app, &args, limit) } else { adb::run_adb_timeout(app, &args, limit) };
        adapters::phone_says(&answer.ok()?)
    })
}

/// The network a session goes online on, with the hardware address of its
/// way out as this computer has it now: kept for the session, to tell this
/// network later from another at the same addresses ([`network_change`]).
fn with_way_out(mut adapter: Adapter) -> Adapter {
    adapter.gateway_mac = adapters::way_out_mac(&adapter);
    adapter
}

fn start_adapter(app: &AppHandle, id: u64, mode: Mode) -> Result<(), String> {
    let (name, serial, hardware, port, stealth) = {
        let hub = hub().lock().unwrap();
        let s = hub.session.as_ref().filter(|s| s.id == id).ok_or(STOPPED)?;
        (s.phone_name.clone(), s.serial.clone(), s.hardware.clone(), hub.settings.port, s.stealth)
    };
    let usb = mode == Mode::Usb;
    let kind = kind_of(mode);
    let pc = this_computer();
    step(app, id, 1, 3, if usb { format!("Finding USB tethering on {pc}") } else { format!("Finding the Wi-Fi network of {pc}") });
    let nothing = || {
        if usb {
            format!("USB tethering does not show on {pc} yet. Turn on USB tethering on {name}, then try again.")
        } else {
            format!("Wi-Fi is not connected on {pc}. Join the hotspot of {name} from the Wi-Fi list of {pc}, then try again.")
        }
    };
    if adapters::pick(&adapters::list(), kind, None) == adapters::Pick::None {
        return Err(nothing());
    }

    // A network of the kind is up. Whose? Another phone's USB tethering may
    // be plugged in beside the chosen phone, and a Wi-Fi network is as a rule
    // the one this computer is on every day, not a hotspot at all: so the
    // phone itself is asked, and only its own network is called the phone's.
    let can_ask = serial.is_some() || hardware.is_some();
    if can_ask {
        step(
            app,
            id,
            2,
            3,
            if usb {
                format!("Checking that the USB tethering is from {name}")
            } else {
                format!("Checking that the Wi-Fi network is the hotspot of {name}")
            },
        );
    }
    let until = Instant::now() + ASK_PHONE;
    let (adapter, whose) = loop {
        let all = adapters::list();
        let phone = ask_phone(app, serial.as_deref(), hardware.as_deref(), false, &all, kind);
        match adapters::pick(&all, kind, phone.as_ref()) {
            adapters::Pick::Phones(a) => break (a, Whose::Phone),
            adapters::Pick::Another(a) => {
                log::warn!(
                    "internet: {} ({}) is not the network of {name}: the way out of {} is {:?}, and {name} holds {:?}",
                    a.name,
                    a.description,
                    a.name,
                    a.gateway,
                    phone.as_ref().map(|p| &p.holds)
                );
                return Err(if usb {
                    format!("The USB tethering on {pc} comes from another phone, not from {name}. Turn on USB tethering on {name}, then try again.")
                } else {
                    format!("The Wi-Fi network {pc} is on is not the hotspot of {name}. Join the hotspot of {name} from the Wi-Fi list of {pc}, then try again.")
                });
            }
            adapters::Pick::None => return Err(nothing()),
            // The phone did not answer, or has not shown the network to be its own: it holds the way
            // out's address and does not have this computer next to it there (yet: a computer that
            // has only just joined; or ever: the address is the same by chance). A phone chosen a
            // moment ago is given a little while: after that, and with no phone to ask at all, the
            // session goes on without the phone's name on it.
            adapters::Pick::Unchecked(a) => {
                if !can_ask || Instant::now() >= until {
                    if let Some(p) = &phone {
                        // What the phone has next to it is other people's devices too: the log gets the count, not the list.
                        log::warn!(
                            "internet: {name} holds the address of the way out of {} ({:?}) and {}",
                            a.name,
                            a.gateway,
                            match &p.neighbours {
                                None => "did not say which computers are next to it".to_string(),
                                Some(all) => format!(
                                    "does not have {} next to it there: of the {} computers next to {name}, {} at {:?}, with another hardware address or on another of the phone's networks",
                                    this_computer(),
                                    all.len(),
                                    all.iter().filter(|n| Some(n.ip) == a.ipv4).count(),
                                    a.ipv4
                                ),
                            }
                        );
                    }
                    break (a, Whose::Unchecked);
                }
            }
        }
        with_session(id, |_| ()).ok_or(STOPPED)?;
        thread::sleep(Duration::from_millis(500));
    };
    let adapter = with_way_out(adapter);
    log::info!(
        "internet: using {} ({}) at {:?}, way out {:?} ({}): {}",
        adapter.name,
        adapter.description,
        adapter.ipv4,
        adapter.gateway,
        if adapter.gateway_mac.is_some() { "its hardware address kept" } else { "no hardware address for it" },
        match whose {
            Whose::Phone => format!("{name} holds the way out's address and has {} next to it there: the network is its own", this_computer()),
            Whose::Unchecked => "no phone has shown the network to be its own".to_string(),
        }
    );

    step(
        app,
        id,
        3,
        3,
        if stealth { format!("Making the traffic of {pc} look like the phone's") } else { "Starting the relay".into() },
    );
    let route = Route::Direct { bind: adapter.ipv4, ttl: stealth.then_some(STEALTH_TTL) };
    let port = install_relay(id, port, route)?;
    let base = adapters::counters(adapter.index);
    let installed = with_session(id, |s| {
        if let Some((rx, tx)) = base {
            s.adapter_traffic.sample(rx, tx);
        }
        s.adapter = Some(adapter);
        s.whose = whose;
    });
    if installed.is_none() {
        return Err(STOPPED.into());
    }
    point(id, port)
}

// ── while it is on ──────────────────────────────────────────────────────

/// Once a second: the rates and the minute behind them.
fn spawn_sampler(app: AppHandle, id: u64, stopping: Arc<AtomicBool>) {
    let _ = thread::Builder::new().name("net-sample".into()).spawn(move || {
        let _ = app;
        while !stopping.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            let (watch, adapter) = {
                let hub = hub().lock().unwrap();
                match hub.session.as_ref() {
                    Some(s) if s.id == id => (s.watch.clone(), s.adapter.as_ref().map(|a| a.index)),
                    _ => return,
                }
            };
            watch.sample();
            if let Some(index) = adapter {
                if let Some((rx, tx)) = adapters::counters(index) {
                    with_session(id, |s| s.adapter_traffic.sample(rx, tx));
                }
            }
        }
    });
}

/// Every few seconds: is the phone still there, how is it online, the ping;
/// and while it is away, whether it is back.
fn spawn_probe(app: AppHandle, id: u64, stopping: Arc<AtomicBool>) {
    let _ = thread::Builder::new().name("net-probe".into()).spawn(move || {
        let mut tick: u64 = 0;
        let mut misses = 0;
        while !stopping.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            tick += 1;
            let Some((mode, phase, relay, adapter, route)) = with_session(id, |s| {
                (s.mode, s.phase.clone(), s.relay.clone(), s.adapter.clone(), s.proxy.as_ref().map(|p| p.shared.clone()))
            }) else {
                return;
            };
            match phase {
                Phase::On => {
                    match mode {
                        Mode::Phone => {
                            let Some(relay) = relay else { continue };
                            if !relay.alive() {
                                go_waiting(&app, id, "The connection to the phone ended");
                                continue;
                            }
                            if tick % 5 == 0 {
                                match relay.status() {
                                    Ok(net) => {
                                        misses = 0;
                                        with_session(id, |s| s.phone_net = Some(net));
                                    }
                                    Err(e) => {
                                        misses += 1;
                                        log::warn!("internet: the phone did not answer ({e}), {misses} in a row");
                                        if misses >= 2 {
                                            go_waiting(&app, id, "The phone stopped answering");
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                        Mode::Usb | Mode::Hotspot => {
                            if tick % 2 == 0 {
                                let moved = match adapter.as_ref() {
                                    Some(was) => network_change(was, &adapters::list(), adapters::way_out_mac),
                                    None => Some("the session has no adapter"),
                                };
                                if let Some(what) = moved {
                                    log::warn!(
                                        "internet: the network the session went online on ({}) is not there as it was: {what}",
                                        adapter.as_ref().map_or("none", |a| a.name.as_str())
                                    );
                                    go_waiting(&app, id, if mode == Mode::Usb { "USB tethering went off" } else { "The hotspot went away" });
                                    continue;
                                }
                            }
                        }
                    }
                    if tick % 10 == 7 && look_at_setting(id) {
                        changed(&app);
                    }
                    if tick % 10 == 2 {
                        if let Some(shared) = route {
                            let t0 = Instant::now();
                            if proxy::open(&shared.route(), "1.1.1.1", 443).is_ok() {
                                let ms = t0.elapsed().as_millis() as u32;
                                with_session(id, |s| s.ping_ms = Some(ms));
                            }
                        }
                    }
                }
                Phase::Waiting { .. } => {
                    if tick % 2 == 0 {
                        // The computer is to be on its own internet while waiting: a put back that failed is tried again.
                        if retry_put_back(id) {
                            changed(&app);
                        }
                        if resume(&app, id, mode) {
                            misses = 0;
                        }
                    }
                }
                _ => {}
            }
        }
    });
}

/// The wait's put back that has not worked, tried again (the probe, every
/// other second while the session waits). True when what the page shows has
/// changed: the setting is back and the waiting line says so, or what holds
/// the put back up is another thing by now (Windows saying what the setting
/// is again, or no longer), and the line says that.
fn retry_put_back(id: u64) -> bool {
    if !sysproxy::pending() {
        return false;
    }
    let port = with_session(id, |s| s.proxy.as_ref().map(|p| p.port())).flatten();
    let tried = match port {
        Some(port) => sysproxy::wait_for(id, &format!("127.0.0.1:{port}")).map(|_| ()),
        None => sysproxy::put_back_for(id).map(|_| ()).map_err(|why| sysproxy::NotBack { why, carried: None, still: None }),
    };
    if let Err(e) = tried {
        log::warn!("internet: the proxy setting is still not back while waiting: {}", e.why);
        // What holds the put back up may be another thing by now: Windows saying what the setting
        // is again (the relay's setting seen in place), or no longer saying.
        return with_session(id, |s| {
            if !matches!(s.wait_hitch, Hitch::PutBack | Hitch::Unseen) || !matches!(s.phase, Phase::Waiting { .. }) {
                return false;
            }
            let hitch = hitch_of(true, e.still, s.proxy_lost);
            if hitch == s.wait_hitch || hitch == Hitch::None {
                return false;
            }
            s.wait_hitch = hitch;
            s.proxy_set = hitch == Hitch::PutBack;
            s.setting_seq += 1;
            say_waiting(s);
            true
        })
        .unwrap_or(false);
    }
    // Back, or another program's by now and left: either way the relay's setting is out.
    with_session(id, |s| {
        if !matches!(s.wait_hitch, Hitch::PutBack | Hitch::Unseen) || !matches!(s.phase, Phase::Waiting { .. }) {
            return false;
        }
        log::info!("internet: the proxy setting is back after all: this computer is on its own internet while waiting");
        s.wait_hitch = Hitch::None;
        s.proxy_set = false;
        s.setting_seq += 1;
        say_waiting(s);
        true
    })
    .unwrap_or(false)
}

/// What holds a waiting session up after a put back of its wait. Nothing
/// where the put back was made. Where the put back is not known to be made,
/// what is in place after the try decides (`still`: whether the relay's
/// proxy is still in use): still in use is [`Hitch::PutBack`], and no word
/// from Windows on what is in place is [`Hitch::Unseen`]. Something else in
/// place after the try (another program's proxy put in at that very moment, a
/// change made in part) is nothing of the relay's in the way, and neither is
/// no word from Windows where the session knew another program to have the
/// setting (`lost`): the line says whose the setting is then, as for any
/// wait.
fn hitch_of(stuck: bool, still: Option<bool>, lost: bool) -> Hitch {
    match (stuck, still) {
        (false, _) => Hitch::None,
        (true, Some(true)) => Hitch::PutBack,
        (true, Some(false)) => Hitch::None,
        (true, None) if lost => Hitch::None,
        (true, None) => Hitch::Unseen,
    }
}

/// The phone is back for a session that waits, and this computer could not
/// be pointed at the relay: said on the page, where the page said the
/// session waits for the phone. True when the page shows it now.
fn note_return_hitch(id: u64) -> bool {
    with_session(id, |s| {
        // A put back of the wait that is still owed stays what the line says: "still goes online
        // the usual way" is not known to be so before the setting from before is back in place.
        if s.wait_hitch != Hitch::None || !matches!(s.phase, Phase::Waiting { .. }) {
            return false;
        }
        s.wait_hitch = Hitch::Return;
        s.setting_seq += 1;
        say_waiting(s);
        true
    })
    .unwrap_or(false)
}

/// The session `id` is on again after its wait: the phase, and whether
/// another program's setting is in place instead of the relay's. None when
/// the session is no longer the one.
fn went_on(id: u64) -> Option<bool> {
    with_session(id, |s| {
        s.phase = Phase::On;
        s.wait_hitch = Hitch::None;
        s.proxy_lost
    })
}

/// A look at this computer's proxy setting while the session is on: whether
/// the session's relay carries the apps, and what does instead. True when
/// what the page shows has changed.
///
/// Made for every answer the page asks for (`net_status`, each second with
/// the tab in front), for the close button's question, and every ten seconds
/// by the session itself. The page's title says which way this computer's
/// apps go, so the answer the title is made of looks now. Before, the answer
/// gave what the ten-second look had last seen: for up to ten seconds after
/// another program took the setting the page said "Online through" the
/// phone, with no warning at all.
///
/// For the page only, and both ways. Another program's proxy in use: the
/// page says apps do not go through the phone, names what carries the apps
/// instead, and offers "Use again". The relay's address in use again without
/// that button (a tool that gives back the setting it found when it ends):
/// apps go through the phone again, and the page says so. Windows not saying
/// what the setting is says nothing either way, and the page goes on with
/// what was last known: no answer was once taken for "not the relay's".
///
/// Nothing is decided by what a look has seen. What a wait, the phone's
/// return or an ending does to the setting goes by what Windows says is in
/// place at that moment (sysproxy.rs).
fn look_at_setting(id: u64) -> bool {
    if !sysproxy::supported() {
        return false;
    }
    let on = with_session(id, |s| {
        (matches!(s.phase, Phase::On) && !s.manual).then(|| s.proxy.as_ref().map(|p| (p.port(), s.setting_seq))).flatten()
    })
    .flatten();
    let Some((port, seq)) = on else { return false };
    let Some(carrier) = sysproxy::carrier(&format!("127.0.0.1:{port}")) else { return false };
    let (relays, other) = match carrier {
        sysproxy::Carrier::Relay => (true, None),
        sysproxy::Carrier::Other(what) => (false, Some(what)),
    };
    with_session(id, |s| {
        // Pointed, lost or waiting since the look began: what was seen is older than what the session knows.
        if s.setting_seq != seq || !matches!(s.phase, Phase::On) {
            return false;
        }
        if s.proxy_set == relays && s.proxy_lost != relays && s.proxy_other == other {
            return false;
        }
        if relays {
            log::info!("internet: this computer's proxy setting names the relay again: apps go through the relay once more");
        } else if s.proxy_lost {
            log::info!("internet: the proxy another program set is another one now ({other:?})");
        } else {
            log::warn!("internet: another program changed the proxy setting (in use now: {other:?})");
        }
        s.proxy_set = relays;
        s.proxy_lost = !relays;
        s.proxy_other = other;
        s.setting_seq += 1;
        true
    })
    .unwrap_or(false)
}

/// The phone, or its network here, is away: the computer back on its own
/// internet, and the session waiting.
fn go_waiting(app: &AppHandle, id: u64, why: &str) {
    if begin_waiting(id, why) {
        changed(app);
    }
}

/// The line under "Waiting for …": why the session waits, and what that
/// means for this computer.
///
/// Through the app the line says whether the phone's return puts this
/// computer through the phone again by itself. That goes by the proxy
/// setting as Windows has it (`lost`: the return will leave the setting,
/// sysproxy.rs `returns`), never by what the session noticed earlier:
///
/// - The setting is the session's own doing still: until the phone is back,
///   this computer goes online the usual way, and then through the phone
///   again.
/// - Another program's setting was in place when the wait began
///   (`lost_before`): new connections were not going through the phone, and
///   the line promises no return.
/// - Another program changed the setting while the session waits: new
///   connections will not go through the phone when the phone is back.
///
/// Over USB tethering or a hotspot the network itself has gone, and comes
/// back as the phone's network whatever the proxy setting says: the line is
/// the same either way. A network no phone could be asked about is not
/// called the phone's here either.
fn waiting_words(mode: Mode, whose: Whose, why: &str, name: &str, lost: bool, lost_before: bool, hitch: Hitch) -> String {
    let pc = this_computer();
    match hitch {
        // The relay's setting is still in place, and the relay has no phone behind it: not "goes online the usual way".
        Hitch::PutBack => {
            return format!("{why}. The proxy setting of {pc} could not be put back yet, so apps following the setting are not online. The app keeps trying.")
        }
        // The put back could not be made, and nothing is known of what is in place: no word on which way apps go.
        Hitch::Unseen => {
            return format!("{why}. Windows does not say what the proxy setting of {pc} is, so the app could not put the setting back yet. The app keeps trying.")
        }
        // What the session waited for is back, and this computer is not pointed at the relay.
        Hitch::Return => {
            let back = match (mode, whose) {
                (Mode::Phone, _) => format!("{name} is back"),
                (Mode::Usb, _) => "USB tethering is back on".to_string(),
                (Mode::Hotspot, Whose::Phone) => format!("The hotspot of {name} is back"),
                (Mode::Hotspot, Whose::Unchecked) => "The Wi-Fi network is back".to_string(),
            };
            return format!("{back}, and the proxy setting of {pc} could not be changed, so {pc} still goes online the usual way. The app keeps trying.");
        }
        Hitch::None => {}
    }
    match (mode, whose) {
        (Mode::Phone, _) if lost && lost_before => {
            format!("{why}. Another program has {pc}'s proxy setting, so new connections were not going through {name}.")
        }
        (Mode::Phone, _) if lost => format!(
            "{why}. Another program has changed {pc}'s proxy setting meanwhile, so new connections will not go through {name} when {name} is back."
        ),
        (Mode::Phone, _) => format!("{why}. Until {name} is back, {pc} goes online the usual way."),
        (Mode::Usb, Whose::Phone) => format!("{why} on {name}. Until USB tethering is back on, {pc} goes online the usual way."),
        (Mode::Usb, Whose::Unchecked) => format!("{why}. Until USB tethering is back on, {pc} goes online the usual way."),
        (Mode::Hotspot, Whose::Phone) => format!("{why}. Until the hotspot of {name} is back, {pc} goes online the usual way."),
        (Mode::Hotspot, Whose::Unchecked) => {
            format!("The Wi-Fi network went away. Until the Wi-Fi network is back, {pc} goes online the usual way.")
        }
    }
}

/// The waiting line of the session, made of what the session knows now: for
/// the page, and for an app that still asks the relay.
fn say_waiting(s: &mut Session) {
    let words = waiting_words(s.mode, s.whose, &s.wait_why, &s.phone_name, s.proxy_lost, s.wait_lost, s.wait_hitch);
    if let Some(p) = &s.proxy {
        p.shared.set_route(Route::Down(words.clone()));
    }
    s.phase = Phase::Waiting { why: words };
}

/// The session `id` begins to wait, if it is still the one. True when it did.
///
/// Two halves. The session is marked waiting first, so nothing points this
/// computer at a relay with no phone behind it. Then the proxy setting is put
/// back, and that put back is what looks at Windows: it says whether the
/// relay's proxy carried this computer's apps until this moment, and the
/// waiting line and the page's word on the return are made of its answer.
/// Nothing that answers the page reads the session between the halves
/// ([`telling`]).
///
/// Before, the line was made in the first half, of what the session's own
/// last look at the setting had seen. That look is as old as the page's last
/// question, or ten seconds with no page asking: with another program's proxy
/// set since, the line and the note on another tab said "Until the phone is
/// back, this PC goes online the usual way" and promised the way back through
/// the phone, while the put back, a moment later, found that proxy and left
/// it, and the phone's return left it too.
fn begin_waiting(id: u64, why: &str) -> bool {
    let whole = telling();
    let taken = with_session(id, |s| {
        s.wait_why = why.to_string();
        // The reason alone, until the put back below has looked at the setting.
        let words = format!("{why}.");
        s.phase = Phase::Waiting { why: words.clone() };
        if let Some(p) = &s.proxy {
            p.shared.set_route(Route::Down(words));
        }
        s.phone_net = None;
        s.ping_ms = None;
        s.proxy_set = false;
        s.proxy_other = None;
        s.setting_seq += 1;
        (s.relay.take(), s.proxy.as_ref().map(|p| p.port()))
    });
    let Some((relay, port)) = taken else { return false };
    log::warn!("internet: {why}, waiting for the phone");
    #[cfg(test)]
    tests::pause_point("the wait, before its put back");
    // A failure here is tried again every other second while waiting (the probe), and at the end.
    // A proxy another program set meanwhile is left in place, here as at every ending.
    let found = match port {
        Some(port) => sysproxy::wait_for(id, &format!("127.0.0.1:{port}")),
        None => sysproxy::put_back_for(id).map(|_| None).map_err(|why| sysproxy::NotBack { why, carried: None, still: None }),
    };
    // The put back is not known to be made (Windows refused, said "done" and kept the setting, does
    // not say what the setting is, or has another setting in place by now): the copy of the setting
    // from before is kept, and the put back tried again. What the put back found before the try,
    // and what is in place after the try, come with the failure.
    let stuck = found.is_err();
    let (carried, still) = match found {
        Ok(carried) => (carried, None),
        Err(e) => {
            log::warn!("internet: could not put the proxy setting back while waiting: {}", e.why);
            (e.carried, e.still)
        }
    };
    with_session(id, |s| {
        // Windows did not say, or the put back did not go through: what the session last knew of the setting stands.
        let lost = carried.map_or(s.proxy_lost, |carried| !carried);
        if lost {
            log::warn!("internet: another program has this computer's proxy setting as the wait begins: the phone's return will leave the setting");
        }
        s.wait_lost = lost;
        s.proxy_lost = lost;
        // Said on the page as what is so: this computer still points at the relay, and apps are
        // not online; or Windows does not say what the setting is, and nothing is known of that.
        // Before, the line said "goes online the usual way" here too.
        s.wait_hitch = hitch_of(stuck, still, lost);
        s.proxy_set = s.wait_hitch == Hitch::PutBack;
        s.setting_seq += 1;
        say_waiting(s);
    });
    // The wait is whole: the page may be told. Ending the helper's link takes a moment, and nobody waits for that.
    drop(whole);
    if let Some(r) = relay {
        r.stop();
    }
    true
}

/// A look at this computer's proxy setting while the session waits for the
/// phone: whether the phone's return would point this computer at the relay
/// by itself, as the setting is now, and the waiting line made of that. True
/// when what the page shows has changed.
///
/// The waiting line stays on the page for as long as the phone is away, and
/// another program may set or take away a proxy of its own under it. The
/// question is the very rule the return itself goes by (sysproxy.rs,
/// `returns` and `point_again`), asked of Windows for every answer the page
/// gets: so the line promises no return the app will not make, and holds back
/// none the app will. Before, no look was made while a session waited, and
/// the line said what was so when the wait began for as long as the wait
/// lasted.
///
/// For the page only, like [`look_at_setting`]: what the return does is
/// decided at the return. Windows not saying what the setting is changes
/// nothing.
fn look_while_waiting(id: u64) -> bool {
    if !sysproxy::supported() {
        return false;
    }
    let waiting = with_session(id, |s| {
        (matches!(s.phase, Phase::Waiting { .. }) && !s.manual).then(|| s.proxy.as_ref().map(|p| (p.port(), s.setting_seq))).flatten()
    })
    .flatten();
    let Some((port, seq)) = waiting else { return false };
    let relay = format!("127.0.0.1:{port}");
    let Some(returns) = sysproxy::returns(id, &relay) else { return false };
    let carrier = sysproxy::carrier(&relay);
    // The relay's setting is out of use: a put back that had not worked has nothing left to put back
    // (another hand took the setting meanwhile), and apps are no longer asking a relay with no phone.
    let relay_out = matches!(carrier, Some(sysproxy::Carrier::Other(_)));
    // What carries the apps meanwhile, for the page to name, where the return will leave the setting.
    let other = match (returns, carrier) {
        (false, Some(sysproxy::Carrier::Other(what))) => Some(what),
        _ => None,
    };
    with_session(id, |s| {
        // Back on, stopped or waiting anew since the look began: what was seen is older than what the session knows.
        if s.setting_seq != seq || !matches!(s.phase, Phase::Waiting { .. }) {
            return false;
        }
        let unstuck = matches!(s.wait_hitch, Hitch::PutBack | Hitch::Unseen) && relay_out;
        if s.proxy_lost != returns && s.proxy_other == other && !unstuck {
            return false;
        }
        if unstuck {
            s.wait_hitch = Hitch::None;
            s.proxy_set = false;
        }
        if s.proxy_lost == returns {
            if returns {
                log::info!("internet: this computer's proxy setting is the waiting session's own doing again: the phone's return will point at the relay");
            } else {
                log::warn!("internet: another program changed the proxy setting while the session waits (in use now: {other:?}): the phone's return will leave the setting");
            }
        }
        s.proxy_lost = !returns;
        s.proxy_other = other;
        s.setting_seq += 1;
        say_waiting(s);
        true
    })
    .unwrap_or(false)
}

/// The phone is back: this computer pointed at the relay again, by itself,
/// where the setting is still the session's own doing (as its wait left it,
/// or the relay's own still: sysproxy.rs, `point_again`).
///
/// A proxy another program has set meanwhile stays: while the session waited,
/// or just before, inside the ten seconds between two of the session's own
/// looks at the setting ([`look_at_setting`]). The session goes on, the page
/// says apps do not go through the phone and offers "Use again", and the
/// session's end leaves that proxy too. What is in place is asked of Windows
/// here, at the return: what the session had noticed by then is not what
/// decides. It was, and the return took the setting from the other program;
/// where the session still held its copy, the session's end then put the
/// setting from before the session over that program's proxy for good.
fn point_again(id: u64, port: u16) -> Result<(), String> {
    if !sysproxy::supported() {
        with_session(id, |s| s.manual = true);
        return Ok(());
    }
    let relay = format!("127.0.0.1:{port}");
    match sysproxy::point_again(id, &relay) {
        Ok(true) => pointed(id),
        Ok(false) => {
            // What carries the apps instead, for the page.
            let other = match sysproxy::carrier(&relay) {
                Some(sysproxy::Carrier::Other(what)) => Some(what),
                _ => None,
            };
            with_session(id, |s| {
                s.proxy_set = false;
                s.proxy_lost = true;
                s.proxy_other = other;
                s.setting_seq += 1;
            })
            .ok_or_else(|| STOPPED.to_string())
        }
        Err(sysproxy::Refused::NotYours) => Err(STOPPED.into()),
        Err(sysproxy::Refused::Failed(why)) => Err(why),
    }
}

/// Back from waiting, when the phone is: true when the session is on again.
fn resume(app: &AppHandle, id: u64, mode: Mode) -> bool {
    let Some((serial, hardware, name, port, whose)) = with_session(id, |s| {
        (s.serial.clone(), s.hardware.clone(), s.phone_name.clone(), s.proxy.as_ref().map(|p| p.port()), s.whose)
    }) else {
        return false;
    };
    let Some(port) = port else { return false };
    match mode {
        Mode::Phone => {
            let devices = adb::recent_devices(app, Duration::from_secs(3));
            let mut ready: Vec<&adb::DeviceInfo> = devices
                .iter()
                .filter(|d| d.state == "device")
                .filter(|d| {
                    Some(&d.serial) == serial.as_ref()
                        || (hardware.is_some() && d.hardware_serial.as_ref() == hardware.as_ref())
                })
                .collect();
            ready.sort_by_key(|d| if d.connection == "usb" { 0 } else { 1 });
            let Some(d) = ready.first() else { return false };
            // A helper started for a return that then could not point this computer at the relay (the
            // proxy setting did not take the change) is used for the next try: not a new helper on the
            // phone every other second for as long as the setting cannot be changed.
            let live = with_session(id, |s| s.relay.clone()).flatten().filter(|r| r.alive() && r.serial == d.serial);
            let relay = match live {
                Some(r) => r,
                None => match Relay::start(app, &d.serial) {
                    Ok(r) => r,
                    Err(e) => {
                        log::warn!("internet: {name} is back but its helper did not start: {e}");
                        return false;
                    }
                },
            };
            let net = relay.status().ok();
            let installed = with_session(id, |s| {
                s.serial = Some(d.serial.clone());
                s.relay = Some(relay.clone());
                s.phone_net = net;
                if let Some(p) = &s.proxy {
                    p.shared.set_route(Route::Phone(relay.clone()));
                }
            });
            if installed.is_none() {
                relay.stop();
                return false;
            }
        }
        Mode::Usb | Mode::Hotspot => {
            let kind = kind_of(mode);
            let all = adapters::list();
            // No network of the kind at all: nothing to ask the phone about.
            if adapters::pick(&all, kind, None) == adapters::Pick::None {
                return false;
            }
            let phone = ask_phone(app, serial.as_deref(), hardware.as_deref(), true, &all, kind);
            let Some((adapter, now)) = goes_on(adapters::pick(&all, kind, phone.as_ref()), whose) else {
                return false;
            };
            let adapter = with_way_out(adapter);
            let installed = with_session(id, |s| {
                if let Some(p) = &s.proxy {
                    p.shared.set_route(Route::Direct { bind: adapter.ipv4, ttl: s.stealth.then_some(STEALTH_TTL) });
                }
                s.adapter_traffic.rebase();
                s.adapter = Some(adapter.clone());
                s.whose = now;
            });
            if installed.is_none() {
                return false;
            }
        }
    }
    if let Err(e) = point_again(id, port) {
        if e != STOPPED {
            log::warn!("internet: the phone is back but the proxy setting could not be set: {e}");
            if note_return_hitch(id) {
                changed(app);
            }
        }
        return false;
    }
    let lost = went_on(id);
    if lost == Some(true) {
        log::warn!("internet: {name} is back; another program has this computer's proxy setting, so apps do not go through {name} until Use again is pressed");
    } else {
        log::info!("internet: {name} is back, this computer is online through it again");
    }
    changed(app);
    true
}

// ── the speed test ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedProgress {
    /// "ping", "down", "up" or "done".
    pub stage: &'static str,
    pub mbps: f64,
    /// 0 to 1, of the stage.
    pub progress: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedResult {
    pub ping_ms: Option<u32>,
    pub down_mbps: f64,
    pub up_mbps: f64,
    /// Megabytes of the phone's data the test used.
    pub used_mb: f64,
}

static SPEED_RUNNING: AtomicBool = AtomicBool::new(false);
const SPEED_DOWN_BYTES: u64 = 30_000_000;
const SPEED_UP_BYTES: u64 = 10_000_000;
const SPEED_STAGE: Duration = Duration::from_secs(8);

/// How fast the phone's internet is on this computer: made by the phone, timed here, so
/// the number is the whole way, the internet to the phone and the phone to this computer.
#[tauri::command(async)]
pub fn net_speed_test(app: AppHandle) -> Result<SpeedResult, String> {
    if SPEED_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("A speed test is already running.".into());
    }
    let result = speed_test(&app);
    SPEED_RUNNING.store(false, Ordering::SeqCst);
    let _ = app.emit(SPEED, SpeedProgress { stage: "done", mbps: 0.0, progress: 1.0 });
    result
}

fn speed_test(app: &AppHandle) -> Result<SpeedResult, String> {
    let found = {
        let hub = hub().lock().unwrap();
        match hub.session.as_ref() {
            Some(s) if s.mode == Mode::Phone && matches!(s.phase, Phase::On) => s.relay.clone().map(|r| (r, s.watch.clone())),
            _ => None,
        }
    };
    let (relay, watch) = found.ok_or("Start sharing the phone's internet first.")?;
    // The test's data is the phone's data too: counted with the rest, under the app's own name.
    let flow = watch.begin(owner::Identity::own(), "speed.cloudflare.com", 443, true, "CONNECT", "");
    let result = speed_run(app, &relay, &flow);
    match &result {
        Ok(_) => flow.done(),
        Err(why) => flow.fail(why),
    }
    result
}

fn speed_run(app: &AppHandle, relay: &Relay, flow: &watch::Flow) -> Result<SpeedResult, String> {
    let emit = |stage: &'static str, mbps: f64, progress: f64| {
        let _ = app.emit(SPEED, SpeedProgress { stage, mbps, progress });
    };

    emit("ping", 0.0, 0.0);
    let mut pings = Vec::new();
    for i in 0..3 {
        let t0 = Instant::now();
        if relay.open("1.1.1.1", 443).is_ok() {
            pings.push(t0.elapsed().as_millis() as u32);
        }
        emit("ping", 0.0, (i + 1) as f64 / 3.0);
    }
    let ping_ms = pings.into_iter().min();

    // Download: as much as arrives in the stage's time, or the whole file.
    emit("down", 0.0, 0.0);
    let mut s = relay.speed_down(SPEED_DOWN_BYTES)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = vec![0u8; 64 * 1024];
    let mut got: u64 = 0;
    let t0 = Instant::now();
    let mut last_emit = Instant::now();
    while got < SPEED_DOWN_BYTES && t0.elapsed() < SPEED_STAGE {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                got += n as u64;
                flow.add_down(n as u64);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        if last_emit.elapsed() >= Duration::from_millis(150) {
            last_emit = Instant::now();
            let mbps = got as f64 * 8.0 / t0.elapsed().as_secs_f64().max(0.05) / 1e6;
            let progress = (t0.elapsed().as_secs_f64() / SPEED_STAGE.as_secs_f64())
                .max(got as f64 / SPEED_DOWN_BYTES as f64)
                .min(1.0);
            emit("down", mbps, progress);
        }
    }
    let down_secs = t0.elapsed().as_secs_f64().max(0.05);
    drop(s);
    let down_mbps = got as f64 * 8.0 / down_secs / 1e6;
    emit("down", down_mbps, 1.0);
    if got == 0 {
        return Err("The speed test site sent nothing to the phone.".into());
    }

    // Upload: as much as the phone takes in the stage's time.
    emit("up", 0.0, 0.0);
    let mut sent: u64 = 0;
    let mut up_mbps = 0.0;
    match relay.speed_up(SPEED_UP_BYTES) {
        Ok(mut s) => {
            let chunk = vec![0x5au8; 64 * 1024];
            let t0 = Instant::now();
            let mut last_emit = Instant::now();
            let mut whole = true;
            while sent < SPEED_UP_BYTES {
                if t0.elapsed() >= SPEED_STAGE {
                    whole = false;
                    break;
                }
                let n = chunk.len().min((SPEED_UP_BYTES - sent) as usize);
                if s.write_all(&chunk[..n]).is_err() {
                    whole = false;
                    break;
                }
                sent += n as u64;
                flow.add_up(n as u64);
                if last_emit.elapsed() >= Duration::from_millis(150) {
                    last_emit = Instant::now();
                    let mbps = sent as f64 * 8.0 / t0.elapsed().as_secs_f64().max(0.05) / 1e6;
                    emit("up", mbps, (sent as f64 / SPEED_UP_BYTES as f64).max(t0.elapsed().as_secs_f64() / 8.0).min(1.0));
                }
            }
            let secs = if whole {
                // The site has every byte when the phone says so.
                match phone::finish_upload(&mut s) {
                    Ok(_) => t0.elapsed().as_secs_f64(),
                    Err(e) => {
                        log::warn!("internet: the upload's end: {e}");
                        t0.elapsed().as_secs_f64()
                    }
                }
            } else {
                t0.elapsed().as_secs_f64()
            };
            up_mbps = sent as f64 * 8.0 / secs.max(0.05) / 1e6;
            emit("up", up_mbps, 1.0);
        }
        Err(e) => log::warn!("internet: no upload test: {e}"),
    }
    let used_mb = (got + sent) as f64 / 1e6;
    log::info!(
        "internet: speed test: ping {ping_ms:?} ms, down {down_mbps:.1} Mbps, up {up_mbps:.1} Mbps, {used_mb:.1} MB used"
    );
    Ok(SpeedResult { ping_ms, down_mbps, up_mbps, used_mb })
}

// ── the phone's own settings ────────────────────────────────────────────

/// Opens the phone's tethering or hotspot screen, so the switch is in front of its owner.
#[tauri::command(async)]
pub fn net_phone_settings(app: AppHandle, serial: String, which: String) -> Result<(), String> {
    // Quoted for the phone's shell, which would read `$Wifi…` as a variable.
    let candidates: &[&str] = if which == "hotspot" {
        &[
            "am start -n 'com.android.settings/.Settings$WifiTetherSettingsActivity' 2>&1",
            "am start -n 'com.android.settings/.TetherSettings' 2>&1",
            "am start -a android.settings.WIRELESS_SETTINGS 2>&1",
        ]
    } else {
        &[
            "am start -n 'com.android.settings/.TetherSettings' 2>&1",
            "am start -n 'com.android.settings/.Settings$TetherSettingsActivity' 2>&1",
            "am start -a android.settings.WIRELESS_SETTINGS 2>&1",
        ]
    };
    let mut last = String::new();
    for command in candidates {
        match adb::run_adb(&app, &["-s", serial.as_str(), "shell", command]) {
            Ok(out) if !out.contains("Error") && !out.contains("Exception") => return Ok(()),
            Ok(out) => last = out,
            Err(e) => last = e,
        }
    }
    Err(format!("The phone did not open the setting ({})", last.lines().last().unwrap_or("").trim()))
}

/// What the phone's USB port did before USB tethering, per phone, to put back after.
fn usb_before() -> &'static Mutex<std::collections::HashMap<String, String>> {
    static BEFORE: OnceLock<Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();
    BEFORE.get_or_init(Default::default)
}

/// Whether the USB port of the chosen phone shares the phone's connection, by
/// everything that can show it: the phone's own word on its port, the network
/// here shown to be the phone's own, the phone's own tethering device here
/// (Windows lists a phone's tethering device only while the port offers it).
/// Some(false) only when the phone itself says its port does not share and
/// nothing here is the phone's. None when nothing says.
///
/// "Turn off USB tethering" goes by this twice: the page offers the button
/// only where the answer is yes (model.ts, `usbStep`), and the switch itself
/// asks again at the moment of the press ([`net_usb_tethering`]).
fn port_shares(phone_usb: Option<bool>, network: &adapters::Pick, problem: Option<adapters::Owner>) -> Option<bool> {
    if phone_usb == Some(true) || matches!(network, adapters::Pick::Phones(_)) || problem == Some(adapters::Owner::Own) {
        return Some(true);
    }
    phone_usb
}

/// What "Turn off USB tethering" does, by what is known of the chosen phone's
/// USB port at the moment of the press ([`port_shares`]).
#[derive(Debug, PartialEq)]
enum TurnOff {
    /// The port is known to share: switched back.
    Switch,
    /// The phone says its port does not share: left alone, and said as off already.
    AlreadyOff,
    /// Nothing says what the port does (the phone did not answer, and
    /// nothing on this computer is the phone's): left alone, and said.
    NotKnown,
}

/// What the page says when the switch was not made for want of the phone's word.
const TURN_OFF_NOT_KNOWN: &str =
    "The phone did not say whether USB tethering is on, so the app left the phone's USB port as the port was. Try again, or use the switch in the phone's Settings.";

/// The switch back is made only where the port is known to share. It sets
/// the port's functions, so on a port that does not share it takes the phone
/// out of file transfer and restarts the phone's USB connection for nothing.
///
/// Before, the switch was held back only where the phone said its port does
/// not share, and went ahead on a phone that did not answer: a press on the
/// row of the page as it was, for a phone that had not answered beside
/// another phone's USB tethering, reset the port of the phone that was not
/// sharing (seen on a real run, with the phone made silent on the phone).
fn turn_off_by(shares: Option<bool>) -> TurnOff {
    match shares {
        Some(true) => TurnOff::Switch,
        Some(false) => TurnOff::AlreadyOff,
        None => TurnOff::NotKnown,
    }
}

/// [`port_shares`] for the phone `serial`, asked of the phone and of Windows now.
fn port_shares_now(app: &AppHandle, serial: &str, hardware: Option<&str>) -> Option<bool> {
    let all = adapters::list();
    let phone = ask_phone(app, Some(serial), hardware, true, &all, adapters::Kind::UsbTether);
    let network = adapters::pick(&all, adapters::Kind::UsbTether, phone.as_ref());
    let chosen: Vec<&str> = [Some(serial), hardware].into_iter().flatten().collect();
    let problem = adapters::problem_for(adapters::tether_problems(), &chosen);
    port_shares(phone.as_ref().and_then(|p| p.usb_shares), &network, problem.as_ref().map(|p| p.whose))
}

/// Turns the phone's USB tethering on or off from here (Android 9 and later):
/// the phone's USB port switched to network sharing, which Android tethers by
/// itself. The phone's adb link drops for a moment as the port changes. True
/// when the port was switched.
///
/// Off looks at the phone first, at this moment: a port that does not share
/// is left exactly as it is, and the answer is false. The switch back sets
/// the port's functions (to what the port did before the tab's own Turn on,
/// or to none), so on a phone whose USB tethering is off it would take the
/// phone out of file transfer and restart the phone's USB connection for
/// nothing. The page offers the button only where the port is known to share,
/// but what the page knows is as old as its last question: USB tethering
/// switched off on the phone itself a moment ago, or a page that offered the
/// button before the phone had answered at all, as the page once did.
#[tauri::command(async)]
pub fn net_usb_tethering(app: AppHandle, serial: String, hardware: Option<String>, on: bool) -> Result<bool, String> {
    // The phones' turn (every.rs, `phones_turn`): no recovery of an earlier
    // run's airplane mode reads the port as not sharing and turns the radios
    // on while this switches the port to sharing, or the other way round.
    let _turn = every::phones_turn();
    if !on {
        match turn_off_by(port_shares_now(&app, &serial, hardware.as_deref())) {
            TurnOff::Switch => {}
            TurnOff::AlreadyOff => {
                log::info!("internet: {serial} says its USB port does not share, and nothing on this computer is that phone's: the port is left as it is");
                return Ok(false);
            }
            TurnOff::NotKnown => {
                log::warn!("internet: {serial} did not say what its USB port does, and nothing on this computer is that phone's: the port is left as it is");
                return Err(TURN_OFF_NOT_KNOWN.into());
            }
        }
    }
    if on {
        if let Ok(now) = adb::run_adb(&app, &["-s", &serial, "shell", "svc usb getFunctions 2>&1"]) {
            let now = now.trim().to_string();
            if !now.is_empty() && !now.contains("rndis") && !now.contains("ncm") && !now.contains("rror") {
                usb_before().lock().unwrap().insert(serial.clone(), now);
            }
        }
    }
    let target = if on {
        "rndis".to_string()
    } else {
        usb_before()
            .lock()
            .unwrap()
            .remove(&serial)
            .map(|f| f.split(',').filter(|x| x.trim() != "adb").collect::<Vec<_>>().join(","))
            .unwrap_or_default()
    };
    let script = format!("svc usb setFunctions {target} 2>&1");
    let out = adb::run_adb_timeout(&app, &["-s", &serial, "shell", &script], Duration::from_secs(8));
    match out {
        // The port changing takes the adb link with it, often before an answer comes.
        Ok(text) if text.to_ascii_lowercase().contains("error") || text.contains("Unknown") => {
            Err(format!("The phone refused: {}", text.trim()))
        }
        _ => {
            log::info!("internet: asked {serial} to turn USB tethering {}", if on { "on" } else { "off" });
            Ok(true)
        }
    }
}

/// The network of a way, and whose the network is: what the page's steps before a start go by.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub adapter: Option<Adapter>,
    /// "phone" (the chosen phone's own), "another" (up, and not that phone's),
    /// "unchecked" (up, and no phone has shown the network to be its own) or
    /// "none" (no such network is up).
    pub whose: &'static str,
    /// For the USB tethering way: the chosen phone's own word on its USB
    /// port, switched to sharing (USB tethering is on in the phone) or not.
    /// None when the phone was not asked or did not say. What the step's
    /// "Turn off USB tethering" goes by: that button switches the port of
    /// this very phone, whatever this computer shows of a network and
    /// whoever that network has been shown to be from.
    pub phone_usb: Option<bool>,
}

/// The USB tethering or the Wi-Fi network this computer has up, and whether
/// the network is the chosen phone's own: the phone is asked, as a start asks.
#[tauri::command(async)]
pub fn net_network(app: AppHandle, mode: Mode, serial: Option<String>, hardware: Option<String>) -> Network {
    if mode == Mode::Phone {
        return network_of(&[], adapters::Kind::Other, None);
    }
    let kind = kind_of(mode);
    let all = adapters::list();
    // With no Wi-Fi network up there is nothing to ask a phone about. The USB tethering way asks
    // all the same: the phone's USB port may share while this computer shows nothing of it (no
    // driver, the device turned off, the network still being set up), and the step says so.
    if mode == Mode::Hotspot && adapters::pick(&all, kind, None) == adapters::Pick::None {
        return network_of(&all, kind, None);
    }
    let phone = ask_phone(&app, serial.as_deref(), hardware.as_deref(), true, &all, kind);
    network_of(&all, kind, phone.as_ref())
}

/// The page's answer from what this computer has up and what the phone said.
fn network_of(all: &[Adapter], kind: adapters::Kind, phone: Option<&adapters::PhoneSays>) -> Network {
    let phone_usb = if kind == adapters::Kind::UsbTether { phone.and_then(|p| p.usb_shares) } else { None };
    let (adapter, whose) = match adapters::pick(all, kind, phone) {
        adapters::Pick::Phones(a) => (Some(a), "phone"),
        adapters::Pick::Another(a) => (Some(a), "another"),
        adapters::Pick::Unchecked(a) => (Some(a), "unchecked"),
        adapters::Pick::None => (None, "none"),
    };
    Network { adapter, whose, phone_usb }
}

/// A phone's tethering device, when Windows has the device but cannot use
/// it, and whose the device is for the phone chosen in the app (`serial`, the
/// phone's adb serial, and `hardware`, its own serial number): the chosen
/// phone's own before any other. Windows' ID for a phone carries the phone's
/// serial number, so the device is traced to its phone (adapters.rs).
///
/// Before, the first such device was reported as "the phone's", whichever
/// phone it was part of: with another phone's tethering device turned off in
/// Device Manager, the step of the chosen phone offered "Turn off USB
/// tethering" for a phone whose USB tethering was off, and hid "Turn on".
#[tauri::command(async)]
pub fn net_usb_problem(serial: Option<String>, hardware: Option<String>) -> Option<adapters::DeviceProblem> {
    let chosen: Vec<&str> = [serial.as_deref(), hardware.as_deref()].into_iter().flatten().collect();
    adapters::problem_for(adapters::tether_problems(), &chosen)
}

/// Device Manager, where a tethering device Windows turned off is turned on again.
#[tauri::command(async)]
pub fn net_open_device_manager() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("mmc.exe");
        cmd.arg("devmgmt.msc");
        return cmd.spawn().map(|_| ()).map_err(|e| format!("Device Manager did not open: {e}"));
    }
    #[cfg(not(windows))]
    Err("Device Manager is part of Windows.".into())
}

/// "Every program": Windows' question once more, after a No or a start that
/// did not work. The next look starts the helper again (every.rs).
#[tauri::command(async)]
pub fn net_every_again(app: AppHandle) {
    every::again();
    changed(&app);
}

/// Whether turning "Every program" on with this phone needs the phone's own
/// networks off and on for a few seconds (its VPN on, or Android 16 and
/// later).
#[tauri::command(async)]
pub fn net_every_blips(serial: String) -> bool {
    every::blips_for(&serial)
}

/// What a start with this phone does to the phone's networks, and why: the
/// page warns before the start (every.rs, `start_for`).
#[tauri::command(async)]
pub fn net_every_start(serial: String) -> every::EveryStart {
    every::start_for(&serial)
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;
    use std::sync::mpsc;

    use super::*;

    // ── what the tests of the sessions stand on ──

    /// A step of the code under test that a test has asked to hold: see [`pause_point`].
    struct Hold {
        reached: mpsc::Sender<()>,
        go: mpsc::Receiver<()>,
    }

    static HOLD: Mutex<Option<(&'static str, Hold)>> = Mutex::new(None);

    /// Called by the code under test at a named step: waits there when a test asked for it.
    pub(super) fn pause_point(name: &str) {
        let held = {
            let mut hold = HOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if hold.as_ref().is_some_and(|(n, _)| *n == name) {
                hold.take()
            } else {
                None
            }
        };
        if let Some((_, hold)) = held {
            let _ = hold.reached.send(());
            let _ = hold.go.recv_timeout(Duration::from_secs(10));
        }
    }

    /// The next pass of the step `name` waits: the first end says when the
    /// step is reached, the second lets the step go on.
    fn hold_at(name: &'static str) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (reached_tx, reached_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel();
        *HOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((name, Hold { reached: reached_tx, go: go_rx }));
        (reached_rx, go_tx)
    }

    /// Runs `body` on a thread of its own and gives up after `secs`: a test of
    /// things that must not wait for ever cannot itself wait for ever.
    fn within<T: Send + 'static>(secs: u64, body: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        let t = thread::spawn(move || {
            let _ = tx.send(body());
        });
        match rx.recv_timeout(Duration::from_secs(secs)) {
            Ok(v) => {
                let _ = t.join();
                v
            }
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("still not done after {secs} s: something waits for good"),
            Err(mpsc::RecvTimeoutError::Disconnected) => match t.join() {
                Err(panic) => std::panic::resume_unwind(panic),
                Ok(()) => unreachable!("the body ended without an answer"),
            },
        }
    }

    /// The hub is one, and so is the stand-in for this computer's proxy
    /// setting and the "Every program" state: the tests that use them take
    /// turns, each from a clean start. The `every` lock is held too, so these
    /// tests and `every`'s own never run at once over the one `every` state,
    /// and `every`'s gear is cleared so a session's teardown here does nothing
    /// to a phone (there is none).
    struct Clean(#[allow(dead_code)] MutexGuard<'static, ()>, #[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for Clean {
        fn drop(&mut self) {
            #[cfg(windows)]
            sysproxy::testing::reset();
        }
    }

    fn clean_start() -> Clean {
        static ONE: Mutex<()> = Mutex::new(());
        let guard = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let every = every::testing::alone();
        every::testing::fresh(None);
        within(20, || {
            let left = hub().lock().unwrap().session.take();
            if let Some(s) = left {
                let _ = teardown(s);
            }
            let mut hub = hub().lock().unwrap();
            hub.watch = Arc::new(Watch::default());
            hub.rules = Arc::new(Rules::load(None));
            hub.failure = None;
        });
        *HOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        #[cfg(windows)]
        sysproxy::testing::reset();
        Clean(guard, every)
    }

    /// Ports of their own for these tests' relays.
    const TEST_PORT: u16 = 48100;

    /// A session online in a way that needs no phone: its relay up (the phone
    /// "away", so the relay answers 502), this computer pointed at the relay.
    #[cfg(windows)]
    fn online() -> (u64, u16) {
        let id = open_session(Mode::Hotspot, None, None, Some("Test phone".into())).unwrap();
        let port = install_relay(id, TEST_PORT, Route::Down("the test has no phone".into())).unwrap();
        point(id, port).unwrap();
        with_session(id, |s| s.phase = Phase::On).unwrap();
        (id, port)
    }

    #[cfg(windows)]
    fn relay_address(port: u16) -> Option<String> {
        Some(format!("127.0.0.1:{port}"))
    }

    /// What a program that follows the proxy setting gets from the relay on `port`.
    #[cfg(windows)]
    fn ask_relay(port: u16) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        c.write_all(b"CONNECT example.com:443 HTTP/1.1\r\n\r\n").unwrap();
        let mut got = Vec::new();
        let _ = c.read_to_end(&mut got);
        String::from_utf8_lossy(&got).into_owned()
    }

    // ── "Every program": what a session calls for of the adapter ──

    #[test]
    fn the_adapter_carries_only_for_a_session_through_the_app_that_is_on_with_the_phone_there() {
        let on = Phase::On;
        let waiting = Phase::Waiting { why: "The connection to the phone ended".into() };
        let starting = Phase::Starting { step: 3, steps: 3, text: String::new() };
        let serial = || Some("R58T51N3G2X".to_string());
        // On, the phone there: carry.
        assert_eq!(
            every_want(7, Mode::Phone, serial(), &on, 47610, true),
            Some(every::Want { session: 7, relay_port: 47610, carry: true, serial: "R58T51N3G2X".into() })
        );
        // The relay up and the session not on yet, waiting for the phone, or on with the relay's
        // phone away for the moment: for the relay's port, carrying nothing.
        for (phase, phone) in [(&starting, true), (&waiting, false), (&waiting, true), (&on, false)] {
            assert_eq!(
                every_want(7, Mode::Phone, serial(), phase, 47611, phone),
                Some(every::Want { session: 7, relay_port: 47611, carry: false, serial: "R58T51N3G2X".into() }),
                "{phase:?} {phone}"
            );
        }
        // No phone on the session: nothing to switch, nothing called for.
        assert_eq!(every_want(7, Mode::Phone, None, &on, 47610, true), None);
        // The phone's own networks: every program is on them already, and no adapter is called for.
        for mode in [Mode::Usb, Mode::Hotspot] {
            assert_eq!(every_want(7, mode, serial(), &on, 47610, true), None, "{mode:?}");
        }
    }

    #[test]
    fn a_session_calls_for_the_adapter_from_the_moment_its_relay_is_up() {
        let _clean = clean_start();
        assert_eq!(every_wants(&hub().lock().unwrap()), None, "no session");
        let id = open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
        assert_eq!(every_wants(&hub().lock().unwrap()), None, "a session with no relay yet");
        let port = install_relay(id, TEST_PORT + 70, Route::Down("the test has no phone".into())).unwrap();
        let want = || every::Want { session: id, relay_port: port, carry: false, serial: "R58T51N3G2X".into() };
        assert_eq!(every_wants(&hub().lock().unwrap()), Some(want()));
        // On, and the relay with no phone behind it (as while the phone is away): nothing is carried.
        with_session(id, |s| s.phase = Phase::On).unwrap();
        assert_eq!(every_wants(&hub().lock().unwrap()), Some(want()));
        close_session().unwrap();
        assert_eq!(every_wants(&hub().lock().unwrap()), None, "the session has ended");
    }

    #[test]
    fn the_switch_is_off_until_turned_on_and_is_kept_with_the_other_settings() {
        // Settings saved before the switch was there: off.
        let old: Settings = serde_json::from_str(r#"{ "port": 47610, "stealth": true, "autoStart": false, "autoPhone": null, "dataAlertMb": 0, "mode": "phone" }"#).unwrap();
        assert!(!old.every_program);
        assert!(!Settings::default().every_program);
        let on: Settings = serde_json::from_str(r#"{ "everyProgram": true }"#).unwrap();
        assert!(on.every_program);
        assert!(serde_json::to_string(&on).unwrap().contains(r#""everyProgram":true"#));
    }

    // ── one session after another (the audit's first finding) ──

    /// Stop is pressed, and Start right behind it, while the stop is still
    /// ending the old session (its relay closing, the phone's helper
    /// stopping). Once both are done, what the page says and what this
    /// computer's proxy setting says must be the same thing.
    #[cfg(windows)]
    #[test]
    fn a_start_right_behind_a_stop_leaves_the_setting_and_the_page_agreeing() {
        let _clean = clean_start();
        within(40, || {
            let (_, first_port) = online();
            assert_eq!(sysproxy::testing::points_at(), relay_address(first_port));
            // Stop: held just before the last step of its end.
            let (reached, go) = hold_at("the end of a session, before its last put back");
            let stop = thread::spawn(close_session);
            reached.recv_timeout(Duration::from_secs(5)).expect("the stop got to the last step of its end");
            // Start, pressed now.
            let (started_tx, started_rx) = mpsc::channel();
            let start = thread::spawn(move || {
                let second = online();
                let _ = started_tx.send(());
                second
            });
            // The start may wait for the stop's end or go ahead: either way the two must agree once both are done.
            let went_ahead = started_rx.recv_timeout(Duration::from_millis(500)).is_ok();
            go.send(()).unwrap();
            stop.join().unwrap().unwrap();
            let (_, second_port) = start.join().unwrap();
            let status = net_status();
            assert!(matches!(status.phase, Phase::On), "the new session is on");
            assert_eq!(status.proxy, "set", "the page says the apps go through the phone");
            assert_eq!(
                sysproxy::testing::points_at(),
                relay_address(second_port),
                "so this computer's setting must point at the new session's relay (the start {} the stop's end)",
                if went_ahead { "did not wait for" } else { "waited for" }
            );
            assert!(sysproxy::testing::copy_waiting(), "with the copy of the person's own setting kept for the end");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The same with Put back in the place of Stop: the button ends the
    /// session and puts the setting back, as one step.
    #[cfg(windows)]
    #[test]
    fn a_start_right_behind_put_back_leaves_the_setting_and_the_page_agreeing() {
        let _clean = clean_start();
        within(40, || {
            online();
            let (reached, go) = hold_at("the end of a session, before its last put back");
            let back = thread::spawn(put_back_all);
            reached.recv_timeout(Duration::from_secs(5)).expect("the put back got to the last step of the session's end");
            let (started_tx, started_rx) = mpsc::channel();
            let start = thread::spawn(move || {
                let second = online();
                let _ = started_tx.send(());
                second
            });
            let went_ahead = started_rx.recv_timeout(Duration::from_millis(500)).is_ok();
            go.send(()).unwrap();
            assert_eq!(back.join().unwrap(), Ok(true));
            let (_, second_port) = start.join().unwrap();
            assert_eq!(net_status().proxy, "set");
            assert_eq!(
                sysproxy::testing::points_at(),
                relay_address(second_port),
                "the page says the apps go through the phone, so the setting must (the start {} the put back)",
                if went_ahead { "did not wait for" } else { "waited for" }
            );
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }

    /// A start is cancelled as its last steps are on their way, and the next
    /// session is online before they come in. The old start's pointing must
    /// not happen, and its "stopped meanwhile, put back" must not take the
    /// new session's pointing away.
    #[cfg(windows)]
    #[test]
    fn a_start_cancelled_late_does_not_touch_the_setting_of_the_next_session() {
        let _clean = clean_start();
        within(40, || {
            let old = open_session(Mode::Hotspot, None, None, None).unwrap();
            let old_port = install_relay(old, TEST_PORT + 10, Route::Down("the test has no phone".into())).unwrap();
            close_session().unwrap();
            let (_, new_port) = online();
            // The old start gets to its pointing only now.
            assert_eq!(point(old, old_port), Err(STOPPED.to_string()));
            assert_eq!(net_status().proxy, "set");
            assert_eq!(sysproxy::testing::points_at(), relay_address(new_port), "the new session's pointing stands");
            assert!(sysproxy::testing::copy_waiting());
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }

    /// A start is cancelled before its relay is up, and the next session is
    /// online before the old start gets to that step. The old start must not
    /// start a relay with the new session's lists: closing that relay would
    /// mark the new session as ended, and every connection of it refused.
    #[cfg(windows)]
    #[test]
    fn a_start_cancelled_late_does_not_end_the_connections_of_the_next_session() {
        let _clean = clean_start();
        within(40, || {
            let old = open_session(Mode::Hotspot, None, None, None).unwrap();
            close_session().unwrap();
            let (_, new_port) = online();
            assert!(ask_relay(new_port).starts_with("HTTP/1.1 502"), "the new session's relay answers");
            // The old start gets to its relay only now.
            assert_eq!(install_relay(old, TEST_PORT + 20, Route::Down("the test has no phone".into())), Err(STOPPED.to_string()));
            let answer = ask_relay(new_port);
            assert!(
                answer.starts_with("HTTP/1.1 502"),
                "the new session's relay still answers a connection (got {answer:?}: with nothing, the relay took the session for ended)"
            );
            close_session().unwrap();
        });
    }

    /// The app quits while a start is on its way: the setting is back, and
    /// the start cannot point this computer at a relay that goes with the app.
    #[cfg(windows)]
    #[test]
    fn after_the_quit_a_start_still_on_its_way_cannot_point() {
        let _clean = clean_start();
        within(40, || {
            let id = open_session(Mode::Hotspot, None, None, None).unwrap();
            // The relay is the start's own for this test: the quit has taken the session by the time the start gets on.
            let relay = Proxy::start(TEST_PORT + 30, Route::Down("the test has no phone".into()), Arc::new(Watch::default()), Arc::new(Rules::load(None))).unwrap();
            shutdown();
            let changes = sysproxy::testing::changes();
            assert_eq!(point(id, relay.port()), Err(STOPPED.to_string()));
            assert_eq!(
                sysproxy::testing::changes(),
                changes,
                "the setting is not changed at all once the app has closed, not even for a moment"
            );
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    // ── whose network (the audit's fourth finding) ──

    /// A USB tethering or a Wi-Fi network no phone could be asked about is
    /// not called the phone's: not by the status the page reads, and not by
    /// the close button's question.
    #[cfg(windows)]
    #[test]
    fn a_network_nobody_could_ask_a_phone_about_is_not_called_the_phones() {
        let _clean = clean_start();
        within(40, || {
            // The Hotspot way with a phone chosen on the page, and no word from the phone yet.
            let id = open_session(Mode::Hotspot, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            assert_eq!(net_status().whose, Some(Whose::Unchecked), "a network is the phone's once the phone has said so, not before");
            let asked = || sharing().map(|s| (s.whose, s.describe()));
            assert_eq!(asked(), Some((Whose::Unchecked, "the internet over the Wi-Fi network (starting)".into())));
            // The phone said the network is its own hotspot.
            with_session(id, |s| s.whose = Whose::Phone).unwrap();
            assert_eq!(net_status().whose, Some(Whose::Phone));
            assert_eq!(asked(), Some((Whose::Phone, "the internet through Galaxy A13 (starting)".into())));
            close_session().unwrap();
            assert_eq!(net_status().whose, None);
            assert_eq!(sharing(), None);

            let id = open_session(Mode::Usb, None, None, None).unwrap();
            assert_eq!(asked(), Some((Whose::Unchecked, "the internet over USB tethering (starting)".into())));
            // Through the app the phone's own helper carries everything: the phone, always.
            close_session().unwrap();
            let _ = id;
            open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            assert_eq!(net_status().whose, Some(Whose::Phone));
            assert_eq!(asked(), Some((Whose::Phone, "the internet through Galaxy A13 (starting)".into())));
            close_session().unwrap();
        });
    }

    fn a_network(index: u32, ipv4: [u8; 4], gateway: [u8; 4]) -> Adapter {
        Adapter {
            index,
            name: "Wi-Fi".into(),
            description: String::new(),
            kind: adapters::Kind::Wifi,
            up: true,
            ipv4: Some(Ipv4Addr::from(ipv4)),
            gateway: Some(Ipv4Addr::from(gateway)),
            mac: Some([0x02, 0x00, 0x5e, 0x10, 0x00, 0x22]),
            gateway_mac: None,
            device_serial: None,
        }
    }

    /// Nobody answers for the way out's hardware address.
    fn nobody(_: &Adapter) -> Option<adapters::Mac> {
        None
    }

    /// Whether the network a session went online on is there as it was.
    fn same_network(was: &Adapter, now: &[Adapter], way_out_now: impl FnOnce(&Adapter) -> Option<adapters::Mac>) -> bool {
        network_change(was, now, way_out_now).is_none()
    }

    /// The Wi-Fi adapter stays up when this computer moves from the phone's
    /// hotspot to another Wi-Fi network: the session must see the move.
    #[test]
    fn a_wifi_adapter_that_moved_to_another_network_is_not_the_same_network() {
        let hotspot = a_network(20, [192, 168, 43, 77], [192, 168, 43, 1]);
        assert!(same_network(&hotspot, &[a_network(3, [10, 0, 0, 2], [10, 0, 0, 1]), hotspot.clone()], nobody));
        // The same adapter on the home Wi-Fi a moment later.
        assert!(!same_network(&hotspot, &[a_network(20, [192, 168, 2, 34], [192, 168, 2, 254])], nobody));
        // The same address range by chance, another way out.
        assert!(!same_network(&hotspot, &[a_network(20, [192, 168, 43, 77], [192, 168, 43, 254])], nobody));
        let mut down = hotspot.clone();
        down.up = false;
        assert!(!same_network(&hotspot, &[down], nobody));
        assert!(!same_network(&hotspot, &[], nobody));
    }

    /// The second audit's finding: the Wi-Fi adapter moves from the phone's
    /// hotspot to another network that hands out the very same addresses, as
    /// any two old Android hotspots do. The adapter, its address and the way
    /// out's address are what they were; the device at the way out is not.
    #[test]
    fn another_network_with_the_very_same_addresses_is_not_the_same_network() {
        const PHONE: adapters::Mac = [0x02, 0x00, 0x5e, 0x20, 0x00, 0x01];
        const OTHER: adapters::Mac = [0x02, 0x00, 0x5e, 0x20, 0x00, 0x02];
        let mut hotspot = a_network(20, [192, 168, 43, 77], [192, 168, 43, 1]);
        hotspot.gateway_mac = Some(PHONE);
        let now = [a_network(20, [192, 168, 43, 77], [192, 168, 43, 1])];
        assert!(same_network(&hotspot, &now, |_| Some(PHONE)), "the phone's hotspot still");
        assert!(
            !same_network(&hotspot, &now, |_| Some(OTHER)),
            "the same addresses with another device at the way out: another network"
        );
        // Nobody answered for the way out just now: nothing has been shown to have changed.
        assert!(same_network(&hotspot, &now, nobody));
        // Nothing was known of the way out when the session went online: the addresses are all there is to go by.
        let unknown = a_network(20, [192, 168, 43, 77], [192, 168, 43, 1]);
        assert!(same_network(&unknown, &now, |_| Some(OTHER)));
        // The way out is asked about on the session's adapter as the adapter is now.
        assert!(same_network(&hotspot, &now, |a| {
            assert_eq!((a.index, a.gateway), (20, Some(Ipv4Addr::new(192, 168, 43, 1))));
            Some(PHONE)
        }));
        // An adapter that is gone is not asked about at all.
        assert!(!same_network(&hotspot, &[], |_| panic!("there is no adapter to ask about")));
        // And the log is told which of the two happened.
        assert!(network_change(&hotspot, &now, |_| Some(OTHER)).is_some_and(|what| what.contains("another device answers")));
        assert!(network_change(&hotspot, &[], nobody).is_some_and(|what| what.contains("the adapter is gone")));
        assert_eq!(network_change(&hotspot, &now, |_| Some(PHONE)), None);
    }

    /// A session that waits for its phone's network goes on only over what it may.
    #[test]
    fn a_waiting_session_goes_on_only_over_the_network_it_may() {
        use adapters::Pick;
        let net = a_network(20, [192, 168, 43, 77], [192, 168, 43, 1]);
        // Known as the phone's own: only the phone's own again.
        assert_eq!(goes_on(Pick::Phones(net.clone()), Whose::Phone), Some((net.clone(), Whose::Phone)));
        assert_eq!(goes_on(Pick::Another(net.clone()), Whose::Phone), None, "another phone's tethering, or the home Wi-Fi, came up instead");
        assert_eq!(goes_on(Pick::Unchecked(net.clone()), Whose::Phone), None, "the phone cannot be asked yet: wait");
        assert_eq!(goes_on(Pick::None, Whose::Phone), None);
        // Begun with no phone to ask: as it began, unless a phone now says otherwise.
        assert_eq!(goes_on(Pick::Unchecked(net.clone()), Whose::Unchecked), Some((net.clone(), Whose::Unchecked)));
        assert_eq!(goes_on(Pick::Another(net.clone()), Whose::Unchecked), None);
        assert_eq!(goes_on(Pick::Phones(net.clone()), Whose::Unchecked), Some((net, Whose::Phone)), "the phone can be asked now, and says the network is its own");
    }

    // ── the status and the block list (the audit's second finding) ──

    /// The page asks for the status once a second, a block is allowed again
    /// from the list, and Stop and the close button's question need the hub
    /// too. None of them may end up waiting on another for good.
    #[test]
    fn the_status_and_a_block_allowed_again_never_keep_stop_waiting() {
        let _clean = clean_start();
        within(60, || {
            const ROUNDS: usize = 4_000;
            let (done_tx, done_rx) = mpsc::channel::<&'static str>();
            let run = |name: &'static str, work: fn(usize)| {
                let tx = done_tx.clone();
                thread::spawn(move || {
                    for i in 0..ROUNDS {
                        work(i);
                    }
                    let _ = tx.send(name);
                });
            };
            run("the status", |_| {
                let _ = net_status();
            });
            run("the status, asked a second time at once", |_| {
                let _ = net_status();
            });
            run("a block made and allowed again", |i| {
                let (rule, _) = net_block(NewRule {
                    kind: rules::Kind::Site,
                    exe: None,
                    app_name: None,
                    site: Some(format!("s{i}.example")),
                    subdomains: false,
                })
                .unwrap();
                assert!(net_unblock(rule.id));
            });
            run("what Stop and the close button ask of the hub", |_| {
                let _ = sharing();
            });
            let mut finished = Vec::new();
            for _ in 0..4 {
                match done_rx.recv_timeout(Duration::from_secs(30)) {
                    Ok(name) => finished.push(name),
                    Err(_) => panic!("stuck: only {finished:?} got through, the rest wait on each other for good"),
                }
            }
        });
    }

    // ── another program's proxy (the second audit's recommendation) ──

    const THEIRS: &str = "127.0.0.1:7890";

    /// Another program sets a proxy of its own while the sharing is on, and
    /// Stop is pressed. The other program's proxy stays in use, the setting
    /// from before is kept, the page is told, and Put back is the way back.
    #[cfg(windows)]
    #[test]
    fn stop_leaves_another_programs_proxy_and_put_back_is_the_way_back() {
        let _clean = clean_start();
        within(40, || {
            online();
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(net_status().proxy_kept, None, "nothing is said of a kept copy while the sharing is on");
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the other program's proxy is still the one in use");
            assert!(sysproxy::testing::copy_waiting(), "the setting from before is kept");
            let status = net_status();
            assert!(matches!(status.phase, Phase::Off));
            assert_eq!(status.proxy_kept.as_deref(), Some(THEIRS), "and the page is told whose proxy is in place");
            // The Put back button.
            assert_eq!(put_back_all(), Ok(true));
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
            assert_eq!(net_status().proxy_kept, None);
        });
    }

    /// The other button: the new setting is kept, the copy goes, and the
    /// offer ends. Not while a session is on, whose copy is the session's own.
    #[cfg(windows)]
    #[test]
    fn keeping_the_new_setting_ends_the_offer_and_touches_nothing() {
        let _clean = clean_start();
        within(40, || {
            let (id, _) = online();
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(keep_setting(), Err("Stop the sharing first.".to_string()));
            assert!(sysproxy::testing::copy_waiting(), "the session's copy is still there");
            let _ = id;
            close_session().unwrap();
            let changes = sysproxy::testing::changes();
            assert_eq!(keep_setting(), Ok(true));
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert_eq!(sysproxy::testing::changes(), changes, "the setting in place was not touched");
            assert!(!sysproxy::testing::copy_waiting());
            assert_eq!(net_status().proxy_kept, None, "nothing left to offer");
            assert_eq!(keep_setting(), Ok(false));
        });
    }

    /// The quit is an ending like Stop: another program's proxy stays.
    #[cfg(windows)]
    #[test]
    fn the_quit_leaves_another_programs_proxy_too() {
        let _clean = clean_start();
        within(40, || {
            online();
            sysproxy::testing::another_program_sets(THEIRS);
            shutdown();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert!(sysproxy::testing::copy_waiting(), "kept for the Put back button at the next start");
        });
    }

    /// The phone goes away and comes back while another program has the
    /// setting and "Use again" was not pressed. The phone's return does not
    /// take the setting back by itself: the page goes on offering "Use
    /// again", and pressing it is what points this computer at the relay.
    #[cfg(windows)]
    #[test]
    fn a_phone_that_returns_does_not_take_the_setting_back_from_another_program() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_program_sets(THEIRS);
            // The app's own look notices, as it does within ten seconds.
            assert!(look_at_setting(id));
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the wait leaves the other program's proxy");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "and so does the phone's return");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the page goes on offering Use again");
            // "Use again": the person's own choice.
            point(id, port).unwrap();
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            assert_eq!(net_status().proxy, "set");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own(), "back to the setting from the session's start");
        });
    }

    /// With nobody else at the setting, the phone's return points this
    /// computer at the relay again by itself, as it always did: the setting
    /// is still as the session's own wait left it. Each time the phone goes
    /// and comes back.
    #[cfg(windows)]
    #[test]
    fn a_phone_that_returns_points_again_when_nobody_else_has_the_setting() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            for _ in 0..2 {
                assert!(begin_waiting(id, "The connection to the phone ended"));
                assert!(sysproxy::testing::is_the_persons_own(), "on its own internet while waiting");
                assert!(matches!(net_status().phase, Phase::Waiting { .. }));
                the_phone_returns(id, port);
                assert_eq!(sysproxy::testing::points_at(), relay_address(port));
                let status = net_status();
                assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            }
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    // ── the phone's return, and another program's proxy (the third audit) ──

    /// The phone is back for a session that waited: what the app does by
    /// itself then, once the phone answers again (`resume`).
    #[cfg(windows)]
    fn the_phone_returns(id: u64, port: u16) {
        assert_eq!(point_again(id, port), Ok(()));
        went_on(id).unwrap();
    }

    /// Another program sets a proxy of its own while the session waits for
    /// the phone. The app had put the setting from before back when the wait
    /// began, so the other program's proxy is this computer's own setting
    /// now: the phone's return does not take the setting from that program,
    /// the first time or the next, and the page offers "Use again". The
    /// session's end finds nothing of its own in the setting, and leaves
    /// nothing to offer.
    ///
    /// Before, the return pointed this computer at the relay again, over the
    /// other program's proxy.
    #[cfg(windows)]
    #[test]
    fn a_proxy_set_while_the_session_waits_is_left_when_the_phone_returns() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::is_the_persons_own(), "on its own internet while waiting");
            sysproxy::testing::another_program_sets(THEIRS);
            let changes = sysproxy::testing::changes();
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the phone's return left the other program's proxy");
            assert_eq!(sysproxy::testing::changes(), changes, "the setting was not touched at all");
            let status = net_status();
            assert!(matches!(status.phase, Phase::On));
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the page says so, and offers Use again");
            // The phone goes and comes back once more.
            assert!(begin_waiting(id, "The connection to the phone ended"));
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert_eq!(sysproxy::testing::changes(), changes);
            assert!(net_status().proxy_lost);
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert_eq!(sysproxy::testing::changes(), changes);
            assert!(!sysproxy::testing::copy_waiting(), "the setting from before went back when the wait began: no copy is left");
            assert_eq!(net_status().proxy_kept, None, "and nothing is offered");
        });
    }

    /// The audit's other case: the other program's proxy comes just before
    /// the phone goes away, inside the ten seconds between two of the app's
    /// own looks at the setting, so the session has not noticed. The wait
    /// leaves that proxy, the phone's return leaves it, and Stop does not put
    /// the setting from before the session over it: the copy is kept, and
    /// Put back is the way back.
    ///
    /// Before, the return pointed at the relay over the other program's
    /// proxy, and Stop then put the setting from before the session in place:
    /// the other program's proxy was gone for good.
    #[cfg(windows)]
    #[test]
    fn a_proxy_set_just_before_the_wait_is_left_when_the_phone_returns_and_at_stop() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(with_session(id, |s| s.proxy_lost), Some(false), "the app's own look has not seen the change");
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the wait leaves the other program's proxy");
            let changes = sysproxy::testing::changes();
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "and so does the phone's return");
            assert_eq!(sysproxy::testing::changes(), changes, "the setting was not touched at all");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the page says so, and offers Use again");
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "Stop leaves the other program's proxy");
            assert_eq!(sysproxy::testing::changes(), changes);
            assert!(sysproxy::testing::copy_waiting(), "the setting from before is kept");
            assert_eq!(net_status().proxy_kept.as_deref(), Some(THEIRS), "and the page offers Put back and Keep");
            assert_eq!(put_back_all(), Ok(true));
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }

    /// Another program puts a setup script beside the relay's address while
    /// the sharing is on. The wait takes the relay's address out and leaves
    /// the script; the phone's return leaves the script too.
    ///
    /// Before, the return put the relay's own setting in place, and the
    /// script was gone.
    #[cfg(windows)]
    #[test]
    fn a_setup_script_put_beside_the_relays_address_is_left_when_the_phone_returns() {
        const SCRIPT: &str = "http://127.0.0.1:1080/proxy.pac";
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_program_adds_a_script(SCRIPT);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::points_at(), None, "the relay's address is out while waiting");
            assert_eq!(sysproxy::testing::script_in_use().as_deref(), Some(SCRIPT), "and the other program's script is in place");
            let changes = sysproxy::testing::changes();
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::script_in_use().as_deref(), Some(SCRIPT), "the phone's return left the other program's script");
            assert_eq!(sysproxy::testing::changes(), changes, "the setting was not touched at all");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true));
            close_session().unwrap();
            assert_eq!(sysproxy::testing::script_in_use().as_deref(), Some(SCRIPT));
            assert!(sysproxy::testing::copy_waiting(), "the setting from before is kept for Put back");
            assert_eq!(net_status().proxy_kept.as_deref(), Some(SCRIPT));
        });
    }

    /// Another hand puts the setting from before the session back while the
    /// sharing is on: the person in Windows' Settings, a tool that gives back
    /// what it found. This computer was taken off the phone on purpose, and
    /// the phone's return does not put it back on by itself.
    ///
    /// Before, the return pointed this computer at the relay again.
    #[cfg(windows)]
    #[test]
    fn a_setting_put_back_by_another_hand_is_left_when_the_phone_returns() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_hand_puts_the_persons_own_back();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::is_the_persons_own());
            let changes = sysproxy::testing::changes();
            the_phone_returns(id, port);
            assert!(sysproxy::testing::is_the_persons_own(), "the phone's return left the setting as the other hand made it");
            assert_eq!(sysproxy::testing::changes(), changes, "the setting was not touched at all");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the page offers Use again");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
            assert_eq!(net_status().proxy_kept, None);
        });
    }

    /// Another hand switches the relay's proxy off and leaves its address in
    /// place: the switch in Windows' Settings. This computer was taken off
    /// the phone on purpose. The wait puts the setting from before back (the
    /// relay's address must not stay behind), and the phone's return does not
    /// switch a proxy on again by itself.
    #[cfg(windows)]
    #[test]
    fn a_relay_switched_off_by_another_hand_stays_off_when_the_phone_returns() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_hand_switches_the_proxy_off();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::is_the_persons_own(), "the setting from before is back while waiting");
            let changes = sysproxy::testing::changes();
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), None, "the phone's return did not switch the relay's proxy on again");
            assert!(sysproxy::testing::is_the_persons_own());
            assert_eq!(sysproxy::testing::changes(), changes, "the setting was not touched at all");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the page offers Use again");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The quit after such a return is an ending like Stop: the other
    /// program's proxy stays, and the copy of the setting from before is kept
    /// for the Put back button at the next start.
    ///
    /// Before, the return had pointed at the relay, so the quit put the
    /// setting from before the session over the other program's proxy.
    #[cfg(windows)]
    #[test]
    fn the_quit_after_such_a_return_leaves_the_other_programs_proxy() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            the_phone_returns(id, port);
            shutdown();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the other program's proxy is in use after the quit");
            assert!(sysproxy::testing::copy_waiting());
        });
    }

    /// "Use again", pressed after such a return, is the person's own choice,
    /// and points this computer at the relay over the other program's proxy.
    /// What the session's end gives back then: the proxy that was in place
    /// when the person chose, where the app had already put the setting from
    /// before back (the other program came while the session waited); the
    /// setting from the session's start, where the session still held its
    /// copy (the other program came while the relay had the setting).
    #[cfg(windows)]
    #[test]
    fn use_again_after_such_a_return_is_the_persons_choice() {
        let _clean = clean_start();
        within(40, || {
            // The other program's proxy came while the session waited.
            let (id, port) = online();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            sysproxy::testing::another_program_sets(THEIRS);
            the_phone_returns(id, port);
            point(id, port).unwrap();
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "back to what was in place when the person chose");
            assert!(!sysproxy::testing::copy_waiting());
        });
        drop(_clean);
        let _clean = clean_start();
        within(40, || {
            // The other program's proxy came while the relay had the setting.
            let (id, port) = online();
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            the_phone_returns(id, port);
            point(id, port).unwrap();
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own(), "back to the setting from the session's start");
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The wait's put back that Windows refuses leaves the relay's own
    /// setting in place. Nobody else has the setting then: the phone's return
    /// goes on with it, and the session's end puts the setting from before
    /// back as ever.
    #[cfg(windows)]
    #[test]
    fn a_return_while_the_relays_own_setting_is_still_in_place_goes_on_with_it() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            sysproxy::testing::windows_refuses(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "Windows refused the put back");
            sysproxy::testing::windows_refuses(false);
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            assert!(sysproxy::testing::copy_waiting(), "the copy from the session's start is still the one kept");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }

    /// The app's own look at the setting, every ten seconds while on: what
    /// the page says follows what the setting names, both ways. Another
    /// program's proxy in place: the page says so, once. That program gone
    /// and the relay's own setting back in place (a tool that gives back what
    /// it found when it ends): apps go through the phone again, and the page
    /// stops saying otherwise.
    ///
    /// Before, the page went on saying apps no longer go through the phone
    /// while they did, until "Use again" was pressed.
    #[cfg(windows)]
    #[test]
    fn the_page_follows_what_the_setting_names_both_ways() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            assert!(!look_at_setting(id), "nothing has changed");
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(look_at_setting(id), "the page is told");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "the same as after a return that left the setting");
            assert!(!look_at_setting(id), "told once, not at every look");
            sysproxy::testing::another_program_gives_the_relays_setting_back(&format!("127.0.0.1:{port}"));
            assert!(look_at_setting(id), "the page is told again");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            assert!(!look_at_setting(id));
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own(), "the relay's setting was in place at the end: the setting from before goes back");
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    // ── what the page says of the way the apps go (the fourth audit) ──

    /// Another program sets a proxy of its own while the sharing is on. What
    /// the page asks for says so at once: the page's title is made of this
    /// answer, and a title that says "Online through" the phone while another
    /// proxy carries the apps is wrong for as long as the answer is behind.
    ///
    /// Before, the answer gave what the session's own look had last seen, up
    /// to ten seconds old.
    #[cfg(windows)]
    #[test]
    fn the_status_says_at_once_when_another_program_has_the_setting() {
        let _clean = clean_start();
        within(40, || {
            let (_, port) = online();
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            sysproxy::testing::another_program_sets(THEIRS);
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true), "said by the very next answer");
            // And the other way: the relay's own setting back in place.
            sysproxy::testing::another_program_gives_the_relays_setting_back(&format!("127.0.0.1:{port}"));
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            close_session().unwrap();
        });
    }

    /// What carries this computer's apps in the relay's place, for the page
    /// to name: another proxy's address, a setup script's address, or nothing
    /// (no proxy, the relay's own address switched off). A setup script
    /// switched on beside the relay's own address counts: Windows asks the
    /// script before any proxy named beside it.
    #[cfg(windows)]
    #[test]
    fn the_status_names_what_carries_the_apps_instead() {
        const SCRIPT: &str = "http://127.0.0.1:1080/proxy.pac";
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            let relay = format!("127.0.0.1:{port}");
            let says = || {
                let s = net_status();
                (s.proxy_lost, s.proxy_other)
            };
            assert_eq!(says(), (false, None), "the relay carries the apps");
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(says(), (true, Some(THEIRS.to_string())), "another proxy, by its address");
            sysproxy::testing::another_program_adds_a_script(SCRIPT);
            assert_eq!(says(), (true, Some(SCRIPT.to_string())), "a setup script beside a proxy: the script is asked first");
            sysproxy::testing::another_hand_puts_the_persons_own_back();
            assert_eq!(says(), (true, Some(String::new())), "a proxy's address kept and switched off, a script's address kept and not in use: nothing");
            sysproxy::testing::another_program_gives_the_relays_setting_back(&relay);
            assert_eq!(says(), (false, None), "the relay again");
            sysproxy::testing::another_hand_switches_the_proxy_off();
            assert_eq!(says(), (true, Some(String::new())), "the relay's own address switched off: nothing carries the apps but this computer's own internet");
            sysproxy::testing::another_program_gives_the_relays_setting_back(&relay);
            sysproxy::testing::another_program_adds_a_script(SCRIPT);
            assert_eq!(says(), (true, Some(SCRIPT.to_string())), "a setup script beside the relay's own address");
            // While the session waits with that script still in place, the page goes on naming the script:
            // the phone's return will leave the script, and the page says so (the fifth audit's round;
            // before, the page named nothing while a session waited).
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(says(), (true, Some(SCRIPT.to_string())));
            // The script gone, the setting from before in place by another hand: not as the wait left
            // the setting (the wait wrote nothing), so the return still leaves it, with nothing to name.
            sysproxy::testing::another_hand_puts_the_persons_own_back();
            assert_eq!(says(), (true, Some(String::new())));
            close_session().unwrap();
            assert_eq!(net_status().proxy_other, None);
        });
    }

    /// A session through the app, online the way [`online`] is, with the
    /// phone's helper away: the way where the relay is the only road to the phone.
    #[cfg(windows)]
    fn online_through_the_app() -> (u64, u16) {
        let id = open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
        let port = install_relay(id, TEST_PORT + 60, Route::Down("the test has no phone".into())).unwrap();
        point(id, port).unwrap();
        with_session(id, |s| s.phase = Phase::On).unwrap();
        (id, port)
    }

    /// The words of the wait, through the app. With the relay carrying the
    /// apps they say the computer goes online the usual way until the phone
    /// is back. With another program's proxy carrying the apps the computer
    /// was not online through the phone, and the phone's return will not put
    /// it there by itself: the words say what was so, and promise nothing.
    ///
    /// Before, the words were the same either way.
    #[cfg(windows)]
    #[test]
    fn the_wait_does_not_promise_the_phones_return_to_a_session_another_program_has_the_setting_of() {
        let _clean = clean_start();
        within(40, || {
            let why = || match net_status().phase {
                Phase::Waiting { why } => why,
                other => panic!("not waiting: {other:?}"),
            };
            let (id, _) = online_through_the_app();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(why(), "The connection to the phone ended. Until Galaxy A13 is back, this PC goes online the usual way.");
            close_session().unwrap();

            let (id, _) = online_through_the_app();
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(net_status().proxy_lost, "the page has said so");
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(why(), "The connection to the phone ended. Another program has this PC's proxy setting, so new connections were not going through Galaxy A13.");
            close_session().unwrap();
        });
    }

    // ── what the page is told of a wait (the fifth audit) ──

    /// The waiting line as the page is given it.
    #[cfg(windows)]
    fn waiting_line() -> String {
        match net_status().phase {
            Phase::Waiting { why } => why,
            other => panic!("not waiting: {other:?}"),
        }
    }

    /// What the session holds for the page, with no new look at the setting:
    /// whether another program has the setting, and the waiting line.
    #[cfg(windows)]
    fn the_session_holds(id: u64) -> (bool, String) {
        with_session(id, |s| {
            let line = match &s.phase {
                Phase::Waiting { why } => why.clone(),
                other => panic!("not waiting: {other:?}"),
            };
            (s.proxy_lost, line)
        })
        .expect("the session is there")
    }

    #[cfg(windows)]
    const WAIT_USUAL: &str = "The connection to the phone ended. Until Galaxy A13 is back, this PC goes online the usual way.";
    #[cfg(windows)]
    const WAIT_WAS_ANOTHERS: &str =
        "The connection to the phone ended. Another program has this PC's proxy setting, so new connections were not going through Galaxy A13.";
    #[cfg(windows)]
    const WAIT_ANOTHERS_SINCE: &str = "The connection to the phone ended. Another program has changed this PC's proxy setting meanwhile, so new connections will not go through Galaxy A13 when Galaxy A13 is back.";

    /// The fifth audit's case. Another program sets a proxy of its own just
    /// before the phone goes away, after the session's last look at the
    /// setting. The wait's own put back finds that proxy and leaves it, and
    /// so will the phone's return: the session is to say so, by what Windows
    /// says at that moment. The waiting line promises no return through the
    /// phone, and the note on another tab is made of the same answer.
    ///
    /// Before, the line was made of what the session's last look had seen,
    /// before the put back looked: "Until Galaxy A13 is back, this PC goes
    /// online the usual way", with another program's proxy in place, and a
    /// return that then rightly left that proxy.
    #[cfg(windows)]
    #[test]
    fn the_wait_goes_by_the_setting_as_it_is_when_the_wait_begins_not_by_the_sessions_last_look() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            assert!(!net_status().proxy_lost, "the page's last answer: the relay carries the apps");
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(with_session(id, |s| s.proxy_lost), Some(false), "the session's own look has not seen the change");
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(the_session_holds(id), (true, WAIT_WAS_ANOTHERS.to_string()), "what the wait itself left for the page, with no look after it");
            let status = net_status();
            assert!(status.proxy_lost, "what the note on another tab is made of");
            assert_eq!(waiting_line(), WAIT_WAS_ANOTHERS);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the wait left the other program's proxy");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "and the phone's return did what the line said");
            assert!(net_status().proxy_lost);
            close_session().unwrap();
        });
    }

    /// The same hole the other way round. The page has said another program
    /// has the setting. That program ends and gives back what it found, the
    /// relay's setting, and the phone goes away before the session's next
    /// look. The relay's proxy is in use when the wait begins: the put back
    /// puts the setting from before in its place, and the phone's return
    /// points again by itself. The waiting line says so.
    ///
    /// Before, the line was made of the stale look here too: "new connections
    /// were not going through" the phone, for a session they were going
    /// through, and no word of the return the app then made.
    #[cfg(windows)]
    #[test]
    fn a_wait_that_finds_the_relays_proxy_in_use_says_so_whatever_the_session_saw_last() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(net_status().proxy_lost, "the page has said another program has the setting");
            sysproxy::testing::another_program_gives_the_relays_setting_back(&format!("127.0.0.1:{port}"));
            assert_eq!(with_session(id, |s| s.proxy_lost), Some(true), "the session's own look has not seen that yet");
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(the_session_holds(id), (false, WAIT_USUAL.to_string()), "what the wait itself left for the page, with no look after it");
            assert!(sysproxy::testing::is_the_persons_own(), "the wait put the setting from before in the relay's place");
            assert!(!net_status().proxy_lost);
            assert_eq!(waiting_line(), WAIT_USUAL);
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "and the phone's return did what the line said");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            close_session().unwrap();
        });
    }

    /// The waiting line stays on the page for as long as the phone is away,
    /// and the setting can change under it. Another program sets a proxy of
    /// its own while the session waits: the phone's return will leave that
    /// proxy, so the line stops promising the return with the very next
    /// answer, and the page is told what carries the apps. The program takes
    /// its proxy away again (the setting as the wait left it): the return
    /// will point again, and the line says so again. Each answer agrees with
    /// what the phone's return then does.
    ///
    /// Before, the line was made once, when the wait began, and no look at
    /// the setting was made while a session waited.
    #[cfg(windows)]
    #[test]
    fn the_waiting_line_follows_the_setting_while_the_session_waits() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            let told = || {
                let s = net_status();
                (s.proxy_lost, s.proxy_other.clone(), waiting_line())
            };
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(told(), (false, None, WAIT_USUAL.to_string()));
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(told(), (true, Some(THEIRS.to_string()), WAIT_ANOTHERS_SINCE.to_string()), "said by the very next answer");
            sysproxy::testing::another_hand_puts_the_persons_own_back();
            assert_eq!(told(), (false, None, WAIT_USUAL.to_string()), "the setting as the wait left it: the return will point again");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "and the return did");
            // Once more, the other program's proxy staying this time.
            assert!(begin_waiting(id, "The connection to the phone ended"));
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(told(), (true, Some(THEIRS.to_string()), WAIT_ANOTHERS_SINCE.to_string()));
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the return left the proxy, as the line said");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("off", true));
            close_session().unwrap();
        });
    }

    /// The start of a wait has two halves: the session marked waiting, and
    /// the put back, which is what looks at the setting. The page asks for
    /// its answer between the two, and so does the close button. Neither is
    /// told of a wait whose put back has not looked yet: the answer comes
    /// when the wait is whole, and is the put back's own finding.
    ///
    /// Before, an answer in between gave the waiting line made of the
    /// session's last look.
    #[cfg(windows)]
    #[test]
    fn the_page_is_not_told_of_a_wait_before_the_waits_put_back_has_looked() {
        let _clean = clean_start();
        within(40, || {
            let (id, _) = online_through_the_app();
            assert!(!net_status().proxy_lost);
            sysproxy::testing::another_program_sets(THEIRS);
            let (reached, go) = hold_at("the wait, before its put back");
            let wait = thread::spawn(move || begin_waiting(id, "The connection to the phone ended"));
            reached.recv_timeout(Duration::from_secs(5)).expect("the wait got as far as its put back");
            let (told_tx, told_rx) = mpsc::channel();
            let asking = thread::spawn(move || {
                let status = net_status();
                let _ = told_tx.send((status.proxy_lost, status.phase, sharing().map(|s| s.state)));
            });
            // Half a second for an answer that does not wait for the wait to be whole.
            let early = told_rx.recv_timeout(Duration::from_millis(500)).ok();
            go.send(()).unwrap();
            assert!(wait.join().unwrap());
            let (lost, phase, closing) = early.clone().unwrap_or_else(|| told_rx.recv_timeout(Duration::from_secs(5)).expect("an answer once the wait is whole"));
            asking.join().unwrap();
            match phase {
                Phase::Waiting { why } => assert_eq!((lost, why.as_str()), (true, WAIT_WAS_ANOTHERS), "the put back's own finding, whenever the answer came (early: {})", early.is_some()),
                other => panic!("the page was told {other:?}"),
            }
            assert_eq!(closing, Some("waiting"));
            close_session().unwrap();
        });
    }

    /// The waiting line in every case there is: each way, a network known as
    /// the phone's own or not, the return left to another program's setting
    /// or not, and that setting there when the wait began or made since.
    /// Through the app the line says "Until … is back" exactly where the
    /// phone's return will point this computer at the relay by itself. Over
    /// USB tethering or a hotspot the network itself comes back, whatever
    /// the proxy setting says: the line is the same in all four cases.
    #[test]
    fn the_waiting_line_promises_the_return_only_where_the_return_will_be_made() {
        let pc = this_computer();
        let why = "The connection to the phone ended";
        let mut seen = 0;
        for mode in [Mode::Phone, Mode::Usb, Mode::Hotspot] {
            for whose in [Whose::Phone, Whose::Unchecked] {
                let plain = waiting_words(mode, whose, why, "Galaxy A13", false, false, Hitch::None);
                for lost in [false, true] {
                    for lost_before in [false, true] {
                        seen += 1;
                        let line = waiting_words(mode, whose, why, "Galaxy A13", lost, lost_before, Hitch::None);
                        let case = format!("{mode:?}, {whose:?}, the return leaves the setting: {lost}, another program's setting when the wait began: {lost_before}");
                        assert!(!line.contains("  ") && line.ends_with('.'), "{case}: {line}");
                        if mode != Mode::Phone {
                            assert_eq!(line, plain, "{case}: the network's own return does not go by the proxy setting");
                            assert!(line.contains(&format!("{pc} goes online the usual way")), "{case}: {line}");
                            continue;
                        }
                        assert_eq!(line.contains("Until Galaxy A13 is back"), !lost, "{case}: {line}");
                        assert_eq!(line.contains("goes online the usual way"), !lost, "{case}: {line}");
                        match (lost, lost_before) {
                            (false, _) => assert_eq!(line, format!("{why}. Until Galaxy A13 is back, {pc} goes online the usual way."), "{case}"),
                            (true, true) => {
                                assert_eq!(line, format!("{why}. Another program has {pc}'s proxy setting, so new connections were not going through Galaxy A13."), "{case}")
                            }
                            (true, false) => assert_eq!(
                                line,
                                format!("{why}. Another program has changed {pc}'s proxy setting meanwhile, so new connections will not go through Galaxy A13 when Galaxy A13 is back."),
                                "{case}"
                            ),
                        }
                    }
                }
            }
        }
        assert_eq!(seen, 24);
        // A network no phone has shown to be its own is not called the phone's in the line.
        for mode in [Mode::Usb, Mode::Hotspot] {
            assert!(!waiting_words(mode, Whose::Unchecked, "USB tethering went off", "Galaxy A13", true, true, Hitch::None).contains("Galaxy A13"));
        }
    }

    /// The put back Windows refuses when the wait begins says nothing of the
    /// setting: the session goes on with what it last knew, and each answer
    /// after looks at the setting itself. The relay's proxy is still in
    /// place, so the return would go on with it; another program's proxy set
    /// meanwhile is said by the next answer, and so is the setting once the
    /// put back has worked.
    #[cfg(windows)]
    #[test]
    fn a_wait_whose_put_back_windows_refuses_goes_by_each_answers_own_look() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            let told = || {
                let s = net_status();
                (s.proxy_lost, s.proxy_other.clone(), waiting_line())
            };
            sysproxy::testing::windows_refuses(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "the put back did not work");
            // The relay's setting is still in place, with no phone behind the relay: said as what is so.
            // (This test said "goes online the usual way" here until the same was seen false on a real run.)
            assert_eq!(the_session_holds(id), (false, WAIT_PUT_BACK_STUCK.to_string()), "nothing was learnt of who has the setting: what the session last knew");
            assert_eq!(told(), (false, None, WAIT_PUT_BACK_STUCK.to_string()), "the relay's proxy is still the session's own doing, and still in place");
            assert_eq!(net_status().proxy, "set", "the page is told this computer still points at the relay");
            // Another program takes the setting: the relay's setting is out, nothing is left to put back, and the line says what is so now.
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(told(), (true, Some(THEIRS.to_string()), WAIT_ANOTHERS_SINCE.to_string()));
            assert_eq!(net_status().proxy, "off");
            sysproxy::testing::another_program_gives_the_relays_setting_back(&format!("127.0.0.1:{port}"));
            sysproxy::testing::windows_refuses(false);
            // The probe's next try at the put back, every other second while waiting.
            assert_eq!(sysproxy::put_back_for(id), Ok(true));
            assert!(sysproxy::testing::is_the_persons_own());
            assert_eq!(told(), (false, None, WAIT_USUAL.to_string()));
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            close_session().unwrap();
        });
    }

    /// Windows not saying what the setting is says nothing of the return
    /// either: the waiting line stays as it was, whichever it was.
    #[cfg(windows)]
    #[test]
    fn a_look_windows_does_not_answer_leaves_the_waiting_line_as_it_was() {
        let _clean = clean_start();
        within(40, || {
            let (id, _) = online_through_the_app();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(waiting_line(), WAIT_USUAL);
            sysproxy::testing::windows_is_silent(true);
            assert!(!look_while_waiting(id), "nothing seen, nothing to tell the page");
            assert_eq!((net_status().proxy_lost, waiting_line()), (false, WAIT_USUAL.to_string()));
            sysproxy::testing::windows_is_silent(false);
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(look_while_waiting(id), "the page is told");
            assert!(!look_while_waiting(id), "once, not at every look");
            sysproxy::testing::windows_is_silent(true);
            assert!(!look_while_waiting(id));
            assert_eq!((net_status().proxy_lost, waiting_line()), (true, WAIT_ANOTHERS_SINCE.to_string()), "still what was last known");
            sysproxy::testing::windows_is_silent(false);
            // A wait that began with Windows silent learnt nothing of the setting: what the session last knew stands.
            close_session().unwrap();
            let (id, _) = online_through_the_app();
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(net_status().proxy_lost);
            sysproxy::testing::windows_is_silent(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(the_session_holds(id), (true, WAIT_WAS_ANOTHERS.to_string()));
            // And nothing was done to the setting on Windows' bare word: the copy of the setting from before is kept.
            assert!(sysproxy::testing::copy_waiting());
            assert_eq!(net_status().proxy, "off");
            sysproxy::testing::windows_is_silent(false);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the other program's proxy stands");
            close_session().unwrap();
        });
    }

    /// Over a hotspot (and USB tethering, the same rule) the waiting line
    /// does not go by the proxy setting: the network itself has gone and
    /// comes back. The page is still told that the return will leave another
    /// program's setting, for the note about the app's own part then.
    #[cfg(windows)]
    #[test]
    fn a_session_over_a_network_waits_with_the_same_line_whatever_the_setting() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online();
            assert!(begin_waiting(id, "The hotspot went away"));
            let line = waiting_line();
            assert!(line.contains("goes online the usual way"), "{line}");
            assert!(!net_status().proxy_lost);
            sysproxy::testing::another_program_sets(THEIRS);
            let status = net_status();
            assert_eq!((status.proxy_lost, status.proxy_other.as_deref(), waiting_line()), (true, Some(THEIRS), line));
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert!(net_status().proxy_lost);
            close_session().unwrap();
        });
    }

    /// Whether the chosen phone's USB port shares, by everything that can
    /// show it, in every combination: the phone's own word (shares, does not,
    /// said nothing), the network here (the phone's own, another's, nobody's
    /// shown, none) and a tethering device Windows cannot use (none, the
    /// phone's own, another phone's, nobody's known). "Turn off USB
    /// tethering" switches the chosen phone's port, and is refused at the
    /// press exactly where the phone says its port does not share and
    /// nothing here is the phone's.
    #[test]
    fn the_usb_port_is_said_to_share_only_by_the_phone_or_by_what_is_the_phones_here() {
        use adapters::{Owner, Pick};
        let a = a_network(8, [192, 168, 42, 10], [192, 168, 42, 129]);
        let networks = [Pick::Phones(a.clone()), Pick::Another(a.clone()), Pick::Unchecked(a.clone()), Pick::None];
        let problems = [None, Some(Owner::Own), Some(Owner::Another), Some(Owner::Unknown)];
        let (mut yes, mut no, mut unknown) = (0, 0, 0);
        for phone in [Some(true), Some(false), None] {
            for network in &networks {
                for problem in problems {
                    let case = format!("the phone says {phone:?}, the network here: {network:?}, a device Windows cannot use: {problem:?}");
                    let shown_here = matches!(network, Pick::Phones(_)) || problem == Some(Owner::Own);
                    match port_shares(phone, network, problem) {
                        Some(true) => {
                            yes += 1;
                            assert!(phone == Some(true) || shown_here, "{case}: said to share with nothing to show it");
                        }
                        Some(false) => {
                            no += 1;
                            assert!(phone == Some(false) && !shown_here, "{case}: the switch refused where the port may share");
                        }
                        None => {
                            unknown += 1;
                            assert!(phone.is_none() && !shown_here, "{case}: nothing said where something was");
                        }
                    }
                }
            }
        }
        assert_eq!((yes, no, unknown), (30, 9, 9), "of 48 cases");
        // The fifth audit's case: a device nobody can be named for, and a phone that has not answered. Nothing says the port shares.
        assert_eq!(port_shares(None, &Pick::None, Some(Owner::Unknown)), None);
        // And the moment after: the phone says its port does not share.
        assert_eq!(port_shares(Some(false), &Pick::None, Some(Owner::Unknown)), Some(false));
    }

    /// The switch back, over the same 48 combinations: made only where
    /// something shows the chosen phone's port to share. A phone that does
    /// not answer, beside a network or a device that may be another phone's,
    /// is not switched on a guess: the port is left, and the page is told why.
    ///
    /// Before, the switch went ahead wherever the phone had not said "does
    /// not share": 9 of the 48 cases, a real run of one among them (the
    /// Galaxy A13 made silent beside the N55's USB tethering: the A13's port
    /// lost its file transfer).
    #[test]
    fn the_switch_back_is_made_only_where_the_port_is_known_to_share() {
        use adapters::{Owner, Pick};
        let a = a_network(8, [192, 168, 42, 10], [192, 168, 42, 129]);
        let networks = [Pick::Phones(a.clone()), Pick::Another(a.clone()), Pick::Unchecked(a.clone()), Pick::None];
        let problems = [None, Some(Owner::Own), Some(Owner::Another), Some(Owner::Unknown)];
        let (mut switched, mut left_off, mut left_unknown) = (0, 0, 0);
        for phone in [Some(true), Some(false), None] {
            for network in &networks {
                for problem in problems {
                    let case = format!("the phone says {phone:?}, the network here: {network:?}, a device Windows cannot use: {problem:?}");
                    let shown = phone == Some(true) || matches!(network, Pick::Phones(_)) || problem == Some(Owner::Own);
                    match turn_off_by(port_shares(phone, network, problem)) {
                        TurnOff::Switch => {
                            switched += 1;
                            assert!(shown, "{case}: switched with nothing to show the port shares");
                        }
                        TurnOff::AlreadyOff => {
                            left_off += 1;
                            assert!(phone == Some(false) && !shown, "{case}");
                        }
                        TurnOff::NotKnown => {
                            left_unknown += 1;
                            assert!(phone.is_none() && !shown, "{case}");
                        }
                    }
                }
            }
        }
        assert_eq!((switched, left_off, left_unknown), (30, 9, 9), "of 48 cases");
        // The real run's case: the chosen phone silent, a network up that no phone has shown to be its own.
        assert_eq!(turn_off_by(port_shares(None, &Pick::Unchecked(a), None)), TurnOff::NotKnown);
        // The words for the page keep to the page's plain language.
        for word in [" it ", " its ", " they ", " them ", " that "] {
            assert!(!format!(" {TURN_OFF_NOT_KNOWN} ").to_lowercase().contains(word), "{word}");
        }
    }

    // ── a change of the setting Windows only says it made, in a session (found on real Windows) ──

    #[cfg(windows)]
    const WAIT_PUT_BACK_STUCK: &str = "The connection to the phone ended. The proxy setting of this PC could not be put back yet, so apps following the setting are not online. The app keeps trying.";
    #[cfg(windows)]
    const WAIT_RETURN_STUCK: &str = "Galaxy A13 is back, and the proxy setting of this PC could not be changed, so this PC still goes online the usual way. The app keeps trying.";

    /// The phone goes away, and Windows only says the put back was made: the
    /// relay's setting is still in place, with no phone behind the relay.
    /// The copy of the setting from before is kept, the page is told this
    /// computer still points at the relay and that apps are not online, and
    /// the put back is tried again: once Windows takes the change, the line
    /// says the computer goes online the usual way, and the session's end
    /// goes back to the setting from before the session.
    ///
    /// Before (seen on a real run): the copy was dropped, the page said "Until
    /// Galaxy A13 is back, this PC goes online the usual way" while a program
    /// that followed the setting got a refusal from the relay, nothing tried
    /// again, and after Stop the setting was "no proxy at all" where the
    /// setting from before the session had been.
    #[cfg(windows)]
    #[test]
    fn a_put_back_windows_only_says_it_made_is_said_on_the_page_and_tried_again() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::windows_only_says_done(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "the relay's setting is still in place");
            assert!(sysproxy::testing::copy_waiting(), "the copy of the setting from before is kept");
            assert_eq!(net_status().proxy, "set", "the page is told this computer still points at the relay");
            assert_eq!(waiting_line(), WAIT_PUT_BACK_STUCK);
            assert!(!retry_put_back(id), "still not taken: nothing new for the page");
            assert_eq!(waiting_line(), WAIT_PUT_BACK_STUCK);
            // Windows takes changes again: the next try puts the setting back, and the line says so.
            sysproxy::testing::windows_only_says_done(false);
            assert!(retry_put_back(id), "the page is told");
            assert!(sysproxy::testing::is_the_persons_own());
            assert_eq!((net_status().proxy, waiting_line()), ("off", WAIT_USUAL.to_string()));
            assert!(!retry_put_back(id), "nothing more to do");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own(), "the setting from before the session, not a guess at one");
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The phone is back, and Windows only says this computer was pointed at
    /// the relay. The session is not called on: the computer goes on on its
    /// own internet, the page says the phone is back and what did not work,
    /// and the pointing is tried again.
    ///
    /// Before (seen on a real run): the session was called on, the page then
    /// said "Another program turned this PC's proxy off", and "Use Galaxy A13
    /// again" answered "New connections go through Galaxy A13 again" with
    /// nothing changed.
    #[cfg(windows)]
    #[test]
    fn a_return_windows_only_says_it_pointed_keeps_the_session_waiting_and_says_so() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::is_the_persons_own());
            sysproxy::testing::windows_only_says_done(true);
            assert!(point_again(id, port).is_err(), "the pointing is not taken for done");
            assert!(note_return_hitch(id), "the page is told");
            assert!(!note_return_hitch(id), "once");
            let status = net_status();
            assert!(matches!(status.phase, Phase::Waiting { .. }));
            assert_eq!((status.proxy, status.proxy_lost), ("off", false));
            assert_eq!(waiting_line(), WAIT_RETURN_STUCK);
            assert!(sysproxy::testing::is_the_persons_own(), "nothing was changed");
            assert!(!sysproxy::testing::copy_waiting(), "and no copy is left to go stale");
            sysproxy::testing::windows_only_says_done(false);
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            let status = net_status();
            assert!(matches!(status.phase, Phase::On));
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            // The next wait starts clean of the hitch.
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(waiting_line(), WAIT_USUAL);
            close_session().unwrap();
        });
    }

    /// Go online, and Windows only says this computer was pointed at the
    /// relay: the start fails and says why. Before (seen on a real run), the
    /// session was called on and the page blamed another program.
    #[cfg(windows)]
    #[test]
    fn a_start_windows_only_says_it_pointed_fails_and_says_why() {
        let _clean = clean_start();
        within(40, || {
            sysproxy::testing::windows_only_says_done(true);
            let id = open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            let port = install_relay(id, TEST_PORT + 61, Route::Down("the test has no phone".into())).unwrap();
            let why = point(id, port).expect_err("the pointing is not taken for done");
            assert!(why.contains("kept the setting as before"), "{why}");
            for word in [" it ", " its ", " they ", " them ", " that "] {
                assert!(!format!(" {why} ").to_lowercase().contains(word), "{word} in: {why}");
            }
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
            close_session().unwrap();
        });
    }

    // ── Windows not saying what the setting is, in a session (found on real Windows) ──

    #[cfg(windows)]
    const WAIT_PUT_BACK_UNSEEN: &str = "The connection to the phone ended. Windows does not say what the proxy setting of this PC is, so the app could not put the setting back yet. The app keeps trying.";

    /// The phone goes away while Windows does not say what the setting is.
    /// Real Windows takes no change then either, and says each change was
    /// made. The copy of the setting from before is kept, the page is told
    /// the put back has not been made, in words that claim nothing of which
    /// way apps go, and the put back is tried again. With Windows saying
    /// what the setting is again, the line says what is seen then: the
    /// relay's setting still in place where Windows still takes no change,
    /// the usual way once the setting is back.
    ///
    /// Before (seen on a real run, the registry key of the setting made
    /// unreadable for a moment): Windows answered "no proxy", the app took
    /// the setting from before for in place already and dropped its copy,
    /// and the page said another program had the setting. With the key
    /// readable again the relay's setting was still in place with no phone
    /// behind the relay, the page said "goes online the usual way", and Stop
    /// left "no proxy at all" where the setting from before had been.
    #[cfg(windows)]
    #[test]
    fn a_wait_that_begins_while_windows_does_not_say_the_setting_keeps_the_copy_and_tries_again() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::windows_is_silent(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::copy_waiting(), "the copy of the setting from before is kept");
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            assert!(!retry_put_back(id), "still no word from Windows: nothing new for the page");
            assert!(!look_while_waiting(id), "and a look sees nothing");
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            // The phone is back meanwhile, and nothing is pointed without a look. The put back is still
            // owed: the line stays with that, and does not say this computer goes online the usual way.
            assert!(point_again(id, port).is_err());
            assert!(!note_return_hitch(id), "what is owed first is what the line says");
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            // Windows says what the setting is again, and still takes no change: the relay's setting is seen in place now.
            sysproxy::testing::windows_only_says_done(true);
            sysproxy::testing::windows_is_silent(false);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "nothing was changed meanwhile");
            assert!(retry_put_back(id), "the page is told what is seen now");
            assert_eq!((net_status().proxy, waiting_line()), ("set", WAIT_PUT_BACK_STUCK.to_string()));
            assert!(!retry_put_back(id), "once");
            // And silent again: the line goes back to what is known.
            sysproxy::testing::windows_is_silent(true);
            assert!(retry_put_back(id));
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            // Windows takes changes again: the next try puts the setting from before back.
            sysproxy::testing::windows_is_silent(false);
            sysproxy::testing::windows_only_says_done(false);
            assert!(retry_put_back(id), "the page is told");
            assert!(sysproxy::testing::is_the_persons_own());
            assert_eq!((net_status().proxy, waiting_line()), ("off", WAIT_USUAL.to_string()));
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own(), "the setting from before the session");
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// Windows did not say what the setting is when the wait began, and
    /// another program's proxy is in place when Windows says again: nothing
    /// of the relay's is in the way any more. The line says whose the
    /// setting is, as for any wait, the other program's proxy stands, and
    /// the copy of the setting from before is kept for Put back.
    #[cfg(windows)]
    #[test]
    fn a_wait_windows_did_not_answer_at_first_goes_by_another_programs_setting_once_seen() {
        let _clean = clean_start();
        within(40, || {
            let (id, _) = online_through_the_app();
            sysproxy::testing::windows_is_silent(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            sysproxy::testing::another_program_sets(THEIRS);
            sysproxy::testing::windows_is_silent(false);
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost, status.proxy_other.as_deref()), ("off", true, Some(THEIRS)));
            assert_eq!(waiting_line(), WAIT_ANOTHERS_SINCE);
            assert!(!retry_put_back(id), "nothing of the relay's is left to put back, and nothing new for the page");
            assert_eq!(waiting_line(), WAIT_ANOTHERS_SINCE);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the other program's proxy stands");
            assert!(sysproxy::testing::copy_waiting(), "the setting from before is kept for Put back");
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
        });
    }
    /// Stop while Windows does not say what the setting is: the put back is
    /// not known to be made, Stop says so, and the copy is kept for the next
    /// try (the Put back button, the quit, the next start).
    ///
    /// Before (seen on a real run): the copy was dropped and nothing was
    /// said. With the registry key readable again, the relay's address was
    /// still in use with nothing listening there, and a program following
    /// the setting was refused.
    #[cfg(windows)]
    #[test]
    fn a_stop_while_windows_does_not_say_the_setting_keeps_the_copy_and_says_so() {
        let _clean = clean_start();
        within(40, || {
            let (_, port) = online_through_the_app();
            sysproxy::testing::windows_is_silent(true);
            let why = close_session().expect_err("the put back is not taken for done");
            assert!(why.contains("Windows does not say what the proxy setting is"), "{why}");
            for word in [" it ", " its ", " they ", " them ", " that "] {
                assert!(!format!(" {why} ").to_lowercase().contains(word), "{word} in: {why}");
            }
            assert!(sysproxy::testing::copy_waiting(), "the copy of the setting from before is kept");
            sysproxy::testing::windows_is_silent(false);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "nothing was changed");
            // The Put back button.
            assert_eq!(put_back_all(), Ok(true));
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The phone is back while Windows does not say what the setting is:
    /// nothing is pointed, the session waits on and says what is back and
    /// what did not work, and the next try, with Windows saying again, goes
    /// on. (The rules held this already: nothing is pointed without a look.)
    #[cfg(windows)]
    #[test]
    fn a_return_while_windows_does_not_say_the_setting_keeps_the_session_waiting_and_says_so() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::is_the_persons_own());
            sysproxy::testing::windows_is_silent(true);
            assert!(point_again(id, port).is_err(), "nothing is pointed without a look");
            assert!(note_return_hitch(id), "the page is told");
            assert_eq!((net_status().proxy, waiting_line()), ("off", WAIT_RETURN_STUCK.to_string()));
            sysproxy::testing::windows_is_silent(false);
            assert!(sysproxy::testing::is_the_persons_own(), "nothing was changed");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port));
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }
    // ── a change of the setting that takes effect, and the look after, in a session (the sixth review) ──

    /// The phone goes away, the wait's put back takes effect, and Windows
    /// stops saying what the setting is the instant after. The copy stays and
    /// the line says the put back could not be seen. Once Windows says again,
    /// the setting from before, in place, is the session's own doing: nothing
    /// is said of another program, the next try finds nothing left to put
    /// back, and the phone's return points this computer at the relay by
    /// itself.
    ///
    /// Before (seen on a real run): "Another program has changed this PC's
    /// proxy setting meanwhile", with no other program near the setting, and
    /// the phone's return left the session off the phone.
    #[cfg(windows)]
    #[test]
    fn a_put_back_that_takes_effect_and_cannot_be_read_back_is_the_sessions_own_once_seen() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::the_next_change_cannot_be_read_back();
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::copy_waiting(), "the copy of the setting from before is kept");
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            sysproxy::testing::windows_is_silent(false);
            assert!(sysproxy::testing::is_the_persons_own(), "the put back had taken effect");
            // The very next answer to the page looks at the setting, and says what is seen.
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost, status.proxy_other.clone()), ("off", false, None), "the setting is the session's own wait's doing");
            assert_eq!(waiting_line(), WAIT_USUAL);
            assert!(!retry_put_back(id), "the next try finds nothing left to put back, and nothing new for the page");
            assert!(!sysproxy::testing::copy_waiting(), "and the copy goes");
            assert_eq!(waiting_line(), WAIT_USUAL);
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "the phone's return points by itself");
            assert!(!net_status().proxy_lost);
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }

    /// A next try of the put back takes effect and cannot be read back, in a
    /// wait that began with Windows saying nothing. Nothing new is known, so
    /// the line stays as it is: not "apps are not online", which went by the
    /// relay's setting found in place before the try. Once Windows says
    /// again, the setting from before, in place, is the session's own doing.
    #[cfg(windows)]
    #[test]
    fn a_next_try_that_takes_effect_and_cannot_be_read_back_claims_nothing_of_the_apps() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::windows_is_silent(true);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(waiting_line(), WAIT_PUT_BACK_UNSEEN);
            sysproxy::testing::windows_is_silent(false);
            sysproxy::testing::the_next_change_cannot_be_read_back();
            assert!(!retry_put_back(id), "nothing new is known, and nothing new is said");
            assert_eq!((net_status().proxy, waiting_line()), ("unseen", WAIT_PUT_BACK_UNSEEN.to_string()));
            assert!(sysproxy::testing::copy_waiting());
            sysproxy::testing::windows_is_silent(false);
            assert!(sysproxy::testing::is_the_persons_own(), "the try had taken effect");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost, status.proxy_other.clone()), ("off", false, None));
            assert_eq!(waiting_line(), WAIT_USUAL);
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "the phone's return points by itself");
            close_session().unwrap();
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }
    /// Go online: the pointing takes effect, and Windows stops saying what
    /// the setting is the instant after. The start fails and says why, and
    /// the copy of the setting from before stays for the endings after: the
    /// start's own, which cannot check anything either, and the person's Put
    /// back once Windows says again.
    ///
    /// Before (seen on a real run): the copy was deleted, the relay's address
    /// stayed in use with nothing listening there, and Put back left "no
    /// proxy at all".
    #[cfg(windows)]
    #[test]
    fn a_start_whose_pointing_cannot_be_read_back_keeps_the_copy_for_the_endings_after() {
        let _clean = clean_start();
        within(40, || {
            let id = open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            let port = install_relay(id, TEST_PORT + 62, Route::Down("the test has no phone".into())).unwrap();
            sysproxy::testing::the_next_change_cannot_be_read_back();
            let why = point(id, port).expect_err("not known to be made, so not called made");
            assert!(why.contains("Windows does not say what the proxy setting is"), "{why}");
            assert!(sysproxy::testing::copy_waiting(), "the copy of the setting from before is kept");
            // The start has failed. Its own ending cannot check anything either, and the page is told
            // beside the reason: the setting may still point at the app, and where the button is.
            fail_session(id, why.clone());
            assert!(sysproxy::testing::copy_waiting());
            let told = net_status().failure.expect("the page is told why");
            assert_eq!(told, format!("{why} The proxy setting may still point at the app: press Put back under Settings, More."));
            for word in [" it ", " its ", " they ", " them ", " that "] {
                assert!(!format!(" {told} ").to_lowercase().contains(word), "{word} in: {told}");
            }
            sysproxy::testing::windows_is_silent(false);
            assert_eq!(sysproxy::testing::points_at(), relay_address(port), "the pointing had taken effect");
            assert_eq!(put_back_all(), Ok(true), "the Put back button");
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
            assert_eq!(net_status().failure, Some(why), "and the note says no more of a setting to put back");
        });
    }

    /// A start that did not work and changed nothing says nothing of a
    /// setting to put back: there is none.
    #[cfg(windows)]
    #[test]
    fn a_start_that_changed_nothing_says_nothing_of_a_setting_to_put_back() {
        let _clean = clean_start();
        within(40, || {
            sysproxy::testing::windows_only_says_done(true);
            let id = open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            let port = install_relay(id, TEST_PORT + 63, Route::Down("the test has no phone".into())).unwrap();
            let why = point(id, port).expect_err("the pointing is not taken for done");
            fail_session(id, why.clone());
            assert_eq!(net_status().failure, Some(why));
            assert!(sysproxy::testing::is_the_persons_own());
            assert!(!sysproxy::testing::copy_waiting());
        });
    }

    /// The phone goes away, and another program puts its own proxy in place
    /// the instant the wait's put back is written. The put back is not called
    /// made: the copy stays, the line says whose the setting is, the phone's
    /// return and the session's end leave that program's proxy, and the
    /// setting from before can still be put back by the person.
    ///
    /// Before: the copy was dropped, and nothing was left to put back.
    #[cfg(windows)]
    #[test]
    fn a_put_back_another_program_overwrites_at_once_keeps_the_copy_and_says_whose_the_setting_is() {
        let _clean = clean_start();
        within(40, || {
            let (id, port) = online_through_the_app();
            sysproxy::testing::another_program_takes_the_setting_at_the_next_change(THEIRS);
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert!(sysproxy::testing::copy_waiting(), "the setting from before can still be put back");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost, status.proxy_other.as_deref()), ("off", true, Some(THEIRS)));
            assert_eq!(waiting_line(), WAIT_ANOTHERS_SINCE);
            assert!(!retry_put_back(id), "nothing of the relay's is in the way, and nothing new for the page");
            the_phone_returns(id, port);
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS), "the return leaves the other program's proxy");
            close_session().unwrap();
            assert_eq!(sysproxy::testing::proxy_in_use().as_deref(), Some(THEIRS));
            assert!(sysproxy::testing::copy_waiting(), "kept for Put back");
            assert_eq!(put_back_all(), Ok(true));
            assert!(sysproxy::testing::is_the_persons_own());
        });
    }
    /// The waiting line with something holding the session up besides the
    /// phone being away, in every case: each way, a network known as the
    /// phone's own or not. A put back that has not worked is said in the
    /// place of "goes online the usual way", which is not so then. A return
    /// that could not point says what is back, and promises nothing.
    #[test]
    fn the_waiting_line_says_a_change_of_the_setting_that_did_not_go_through() {
        let pc = this_computer();
        let why = "The connection to the phone ended";
        let mut seen = 0;
        for mode in [Mode::Phone, Mode::Usb, Mode::Hotspot] {
            for whose in [Whose::Phone, Whose::Unchecked] {
                for lost in [false, true] {
                    for lost_before in [false, true] {
                        seen += 3;
                        let case = format!("{mode:?}, {whose:?}, {lost}, {lost_before}");
                        // No word from Windows: the line claims nothing of which way apps go, and names no phone.
                        let unseen = waiting_words(mode, whose, why, "Galaxy A13", lost, lost_before, Hitch::Unseen);
                        assert_eq!(unseen, format!("{why}. Windows does not say what the proxy setting of {pc} is, so the app could not put the setting back yet. The app keeps trying."), "{case}");
                        for word in [" it ", " its ", " they ", " them ", " that "] {
                            assert!(!format!(" {unseen} ").to_lowercase().contains(word), "{word} in: {unseen}");
                        }
                        let stuck = waiting_words(mode, whose, why, "Galaxy A13", lost, lost_before, Hitch::PutBack);
                        assert_eq!(stuck, format!("{why}. The proxy setting of {pc} could not be put back yet, so apps following the setting are not online. The app keeps trying."), "{case}");
                        let back = waiting_words(mode, whose, why, "Galaxy A13", lost, lost_before, Hitch::Return);
                        assert!(!back.contains("Until") && back.contains("still goes online the usual way") && back.ends_with("The app keeps trying."), "{case}: {back}");
                        let what = match (mode, whose) {
                            (Mode::Phone, _) => "Galaxy A13 is back, ",
                            (Mode::Usb, _) => "USB tethering is back on, ",
                            (Mode::Hotspot, Whose::Phone) => "The hotspot of Galaxy A13 is back, ",
                            (Mode::Hotspot, Whose::Unchecked) => "The Wi-Fi network is back, ",
                        };
                        assert!(back.starts_with(what), "{case}: {back}");
                        // A network no phone has shown to be its own is not called the phone's here either.
                        if whose == Whose::Unchecked && mode != Mode::Phone {
                            assert!(!back.contains("Galaxy A13") && !stuck.contains("Galaxy A13"), "{case}");
                        }
                    }
                }
            }
        }
        assert_eq!(seen, 72);
    }

    /// What holds a waiting session up after a put back of its wait, by
    /// what the put back found in place.
    #[test]
    fn a_put_back_that_did_not_go_through_is_said_by_what_was_found_in_place() {
        for lost in [false, true] {
            for carried in [None, Some(false), Some(true)] {
                assert_eq!(hitch_of(false, carried, lost), Hitch::None, "a put back that went through holds nothing up");
            }
            assert_eq!(hitch_of(true, Some(true), lost), Hitch::PutBack, "the relay's proxy found still in use: apps are not online");
            assert_eq!(hitch_of(true, Some(false), lost), Hitch::None, "another hand's setting found in place: the line says whose the setting is");
        }
        assert_eq!(hitch_of(true, None, false), Hitch::Unseen, "no word from Windows: nothing is claimed of which way apps go");
        assert_eq!(hitch_of(true, None, true), Hitch::None, "no word from Windows, and the session knew another program to have the setting");
    }

    /// What the close button's question is told of the sharing: what the
    /// session is doing right now, looked at for the question, so the
    /// question does not say "the internet through" the phone when the apps
    /// go another way.
    #[cfg(windows)]
    #[test]
    fn the_close_question_is_told_what_the_sharing_is_doing() {
        let _clean = clean_start();
        within(40, || {
            assert_eq!(sharing(), None);
            let (id, port) = online();
            let state = || sharing().map(|s| s.state);
            assert_eq!(state(), Some("on"));
            // Another program's proxy carries the apps: said by the very next question, with no look in between.
            sysproxy::testing::another_program_sets(THEIRS);
            assert_eq!(state(), Some("unused"));
            // "Use again".
            point(id, port).unwrap();
            assert_eq!(state(), Some("on"));
            // The phone away, and back.
            assert!(begin_waiting(id, "The connection to the phone ended"));
            assert_eq!(state(), Some("waiting"));
            the_phone_returns(id, port);
            assert_eq!(state(), Some("on"));
            close_session().unwrap();
            assert_eq!(sharing(), None);
            // A start on its way, through the app: the phone by name.
            open_session(Mode::Phone, Some("R58T51N3G2X".into()), None, Some("Galaxy A13".into())).unwrap();
            assert_eq!(sharing(), Some(Sharing { mode: Mode::Phone, whose: Whose::Phone, phone_name: "Galaxy A13".into(), state: "starting" }));
            close_session().unwrap();
        });
    }

    /// Windows not saying what the setting is says nothing about the setting:
    /// the page goes on saying what was last known, and no warning about
    /// another program comes up.
    ///
    /// Before, no answer from Windows was taken for "not the relay's".
    #[cfg(windows)]
    #[test]
    fn a_look_that_windows_does_not_answer_changes_nothing_on_the_page() {
        let _clean = clean_start();
        within(40, || {
            let (id, _) = online();
            sysproxy::testing::windows_is_silent(true);
            assert!(!look_at_setting(id), "nothing seen, nothing to tell the page");
            let status = net_status();
            assert_eq!((status.proxy, status.proxy_lost), ("set", false));
            sysproxy::testing::windows_is_silent(false);
            // The same for a session another program has the setting of.
            sysproxy::testing::another_program_sets(THEIRS);
            assert!(look_at_setting(id));
            sysproxy::testing::windows_is_silent(true);
            assert!(!look_at_setting(id));
            assert!(net_status().proxy_lost, "still what was last known");
            sysproxy::testing::windows_is_silent(false);
            close_session().unwrap();
        });
    }

    /// What the USB tethering step is told beside whose the network is: the
    /// chosen phone's own word on its USB port. The step's "Turn off USB
    /// tethering" goes by that word, so the word comes with every answer a
    /// phone gave: with a network this computer shows and with none, and
    /// whoever the network has been shown to be from.
    #[test]
    fn the_usb_step_is_told_what_the_phone_says_of_its_usb_port() {
        use adapters::Kind::{UsbTether, Wifi};
        let wifi = a_network(3, [192, 168, 2, 34], [192, 168, 2, 254]);
        let tether = Adapter { name: "Ethernet 4".into(), kind: UsbTether, ..a_network(8, [192, 168, 42, 10], [192, 168, 42, 129]) };
        let says = |answer: &str| adapters::phone_says(answer).expect("the phone's answer has an address in it");
        let on_wifi = "12: wlan0    inet 192.168.2.10/24 brd 192.168.2.255 scope global dynamic wlan0\n#neighbours\n";
        let told = |all: &[Adapter], kind, phone: Option<&adapters::PhoneSays>| {
            let n = network_of(all, kind, phone);
            (n.whose, n.phone_usb, n.adapter.map(|a| a.name))
        };
        // The phone's port shares, and this computer shows nothing of the phone's network.
        let shares = says(&format!("{on_wifi}#usb\nrndis,adb\n"));
        assert_eq!(told(std::slice::from_ref(&wifi), UsbTether, Some(&shares)), ("none", Some(true), None));
        // The port does not share, and nothing shows: USB tethering is off.
        let off = says(&format!("{on_wifi}#usb\nmtp,adb\n"));
        assert_eq!(told(std::slice::from_ref(&wifi), UsbTether, Some(&off)), ("none", Some(false), None));
        // Another phone's tethering shows here, and the chosen phone's own port does not share.
        assert_eq!(told(&[wifi.clone(), tether.clone()], UsbTether, Some(&off)), ("another", Some(false), Some("Ethernet 4".into())));
        // A tethering network shows, the phone holds the address of its way out and does not have
        // this computer next to it there, and the phone's port shares: not shown to be the phone's own.
        let holds_the_way_out = says(&format!(
            "12: wlan0    inet 192.168.2.10/24 brd 192.168.2.255 scope global dynamic wlan0\n24: rndis0    inet 192.168.42.129/24 brd 192.168.42.255 scope global rndis0\n#neighbours\n#usb\nrndis,adb\n"
        ));
        assert_eq!(told(&[wifi.clone(), tether.clone()], UsbTether, Some(&holds_the_way_out)), ("unchecked", Some(true), Some("Ethernet 4".into())));
        // Nobody to ask: nothing is known of any phone's port.
        assert_eq!(told(&[wifi.clone(), tether.clone()], UsbTether, None), ("unchecked", None, Some("Ethernet 4".into())));
        assert_eq!(told(std::slice::from_ref(&wifi), UsbTether, None), ("none", None, None));
        // A phone that did not say what its port does.
        assert_eq!(told(std::slice::from_ref(&wifi), UsbTether, Some(&says(on_wifi))), ("none", None, None));
        // The hotspot way has no step for the port.
        assert_eq!(told(std::slice::from_ref(&wifi), Wifi, Some(&shares)), ("another", None, Some("Wi-Fi".into())));
    }

    // ── a block that lands while a connection is being opened (the second audit) ──

    /// The Block menu's own command, pressed while the relay is still opening
    /// a connection to the website: the website must get nothing of the
    /// request once it answers. Real sockets and a real connection that
    /// succeeds only after the block, as in proxy.rs: the website starts
    /// listening after it.
    #[cfg(windows)]
    #[test]
    fn a_website_blocked_from_the_page_while_its_connection_is_being_opened_gets_nothing() {
        use std::net::TcpListener;

        let _clean = clean_start();
        within(40, || {
            let id = open_session(Mode::Hotspot, None, None, Some("Test phone".into())).unwrap();
            let port = install_relay(id, TEST_PORT + 40, Route::Direct { bind: None, ttl: None }).unwrap();
            with_session(id, |s| s.phase = Phase::On).unwrap();
            let relay = with_session(id, |s| s.proxy.as_ref().map(|p| p.shared.clone())).unwrap().unwrap();
            let site_port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();

            let mut app = TcpStream::connect(("127.0.0.1", port)).unwrap();
            app.write_all(format!("GET http://127.0.0.1:{site_port}/account?secret=1234 HTTP/1.1\r\nHost: 127.0.0.1:{site_port}\r\n\r\n").as_bytes())
                .unwrap();
            // Past the block list's check, and the website not reached yet: nobody listens there.
            let t0 = Instant::now();
            while relay.opening.load(Ordering::SeqCst) == 0 {
                assert!(t0.elapsed() < Duration::from_secs(5), "the relay did not begin to open the connection");
                thread::sleep(Duration::from_millis(2));
            }
            let (rule, closed) = net_block(NewRule {
                kind: rules::Kind::Site,
                exe: None,
                app_name: None,
                site: Some("127.0.0.1".into()),
                subdomains: false,
            })
            .unwrap();
            assert_eq!(closed, 1, "the block finds the connection that is being opened");

            // The website comes up after the block: Windows tries the refused connection again
            // after half a second and after a second, and one of those tries gets through.
            let t0 = Instant::now();
            let site = TcpListener::bind(("127.0.0.1", site_port)).unwrap();
            site.set_nonblocking(true).unwrap();
            let mut website_end = loop {
                match site.accept() {
                    Ok((s, _)) => break s,
                    Err(_) if t0.elapsed() < Duration::from_secs(4) => thread::sleep(Duration::from_millis(5)),
                    Err(e) => panic!("the relay's connection never reached the website, so the test showed nothing ({e})"),
                }
            };
            website_end.set_nonblocking(false).unwrap();
            website_end.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut got = Vec::new();
            let _ = website_end.read_to_end(&mut got);
            assert!(got.is_empty(), "the website received {:?} after the block", String::from_utf8_lossy(&got));
            assert!(net_unblock(rule.id));
            close_session().unwrap();
        });
    }

    #[test]
    fn the_data_used_carries_over_a_new_adapter() {
        let mut t = AdapterTraffic::default();
        // The adapter had counted this much before the session began.
        t.sample(1_000, 500);
        t.sample(5_000, 900);
        assert_eq!((t.traffic().down, t.traffic().up), (4_000, 400));
        // The phone is unplugged and plugged in again: a new adapter, its counters at the start.
        t.rebase();
        t.sample(10, 5);
        assert_eq!((t.traffic().down, t.traffic().up), (4_000, 400), "nothing is lost with the old adapter");
        t.sample(2_010, 105);
        assert_eq!((t.traffic().down, t.traffic().up), (6_000, 500));
    }

    /// After a start that turned the phone's networks off and on, the proof
    /// of the internet is tried again for a while (the Redmi 9A on 2026-11-27
    /// at 22:03: no route 2 s after the phone listed its Wi-Fi again, and the
    /// session failed); with no such start, the first answer is the answer.
    #[test]
    fn a_phone_back_from_airplane_mode_is_given_a_few_seconds_to_reach_the_internet() {
        let tries = std::cell::Cell::new(0u32);
        let open = || {
            tries.set(tries.get() + 1);
            if tries.get() < 4 {
                Err("the phone has no route to the address".to_string())
            } else {
                Ok(())
            }
        };
        assert_eq!(reach(open, REACH_SETTLE, || true), Ok(4));
        tries.set(0);
        assert_eq!(reach(open, Duration::ZERO, || true), Err("the phone has no route to the address".to_string()));
        assert_eq!(tries.get(), 1, "one try with no start that turned the networks off");
        // A phone still off the internet once the wait is over fails the start.
        let t0 = Instant::now();
        assert!(reach(|| Err("no route".to_string()), REACH_SETTLE, || true).is_err());
        assert!(t0.elapsed() >= REACH_SETTLE);
        // A session that ends meanwhile stops the tries.
        let n = std::cell::Cell::new(0u32);
        let ended = reach(
            || {
                n.set(n.get() + 1);
                Err("no route".to_string())
            },
            REACH_SETTLE,
            || false,
        );
        assert!(ended.is_err());
        assert_eq!(n.get(), 1);
    }
}
