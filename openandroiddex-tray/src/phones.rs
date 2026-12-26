//! The phones adb has, as a person knows them: by name, with battery and
//! room, and one phone once however many ways it is connected.
//!
//! Nothing runs here until something is shown or opened ([`Phones::start`]),
//! and then one thread waits on the adb server, which tells of every change
//! itself: a phone plugged in is known at once, and nothing is polled.

use std::collections::{HashMap, HashSet};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::adb::{self, Device, State, Track};
use crate::json::Json;
use crate::log;

/// One phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Its own serial number: the same over the cable and over Wi-Fi. The adb
    /// one until the phone has said.
    pub id: String,
    /// The adb serial it is reached by now; the cable's when it has both.
    pub serial: String,
    pub name: String,
    pub state: State,
    pub wifi: bool,
    /// 0 to 100.
    pub battery: Option<u8>,
    pub charging: bool,
    /// Bytes of its own storage; 0 while not known.
    pub free: u64,
    pub total: u64,
}

impl Known {
    /// One that adb no longer has.
    pub fn away(id: &str, name: &str) -> Known {
        Known { id: id.into(), serial: String::new(), name: name.into(), state: State::Away, wifi: false, battery: None, charging: false, free: 0, total: 0 }
    }
}

/// What a phone says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Details {
    id: String,
    name: String,
    battery: Option<u8>,
    charging: bool,
    free: u64,
    total: u64,
}

/// adb reaches by itself for a phone it has just lost or just heard of, once and at once. That comes first.
const ADBS_OWN: Duration = Duration::from_millis(600);

/// How the search stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    Off,
    /// The adb server is being started, or has not answered yet.
    Looking,
    On,
    /// adb would not start: why.
    Failed(String),
}

struct Inner {
    devices: Vec<Device>,
    details: HashMap<String, Details>,
    asking: HashSet<String>,
    /// The numbers of the phones in the app's list, now or earlier in this run: one that has gone from it was forgotten there,
    /// and is not reached for from here either.
    of_app: HashSet<String>,
    /// When phones on the Wi-Fi were last reached for: each wanted one by its number, "" for all; and each that is on the
    /// cable as well.
    called: HashMap<String, Instant>,
    called_beside: HashMap<String, Instant>,
    /// Where phones on the Wi-Fi were reached in this run, by the names they announce, the latest first. adb's server can go
    /// deaf to announcements (on a busy Mac it did after a gap in the Wi-Fi), and the phone is still where it was.
    heard: Vec<(String, String)>,
    /// The adb server that runs was started from here (hear.rs).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    own_server: bool,
    search: Search,
    /// Raised by every start and stop: a thread of an earlier one ends itself.
    round: u64,
    stopper: Option<TcpStream>,
}

pub struct Phones {
    inner: Mutex<Inner>,
    /// The app's own adb, for starting the server.
    adb: PathBuf,
    /// The app's list of phones it has reached over Wi-Fi.
    remembered: PathBuf,
    changed: Box<dyn Fn() + Send + Sync>,
    also: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Inner {
    /// Whether it has said who it is, or cannot be asked at all (it waits for "Allow USB debugging").
    fn said(&self, d: &Device) -> bool {
        d.state != State::Ready || self.details.contains_key(&d.serial)
    }

    /// The phone `id` is reached by `serial` now, and `now` is announced.
    fn hear(&mut self, id: &str, serial: &str, now: Vec<(String, String)>) {
        let own = serial.contains(':').then(|| (reached_as(id), serial.to_string()));
        let mut all: Vec<(String, String)> = own.into_iter().chain(now).collect();
        for h in self.heard.drain(..) {
            if !all.iter().any(|a| a.1 == h.1) {
                all.push(h);
            }
        }
        all.truncate(24);
        self.heard = all;
    }

    /// The address on the Wi-Fi the phone `id` was reached at last in this run. None for one that is reached by its name.
    fn reached_at(&self, id: &str) -> Option<String> {
        let own = reached_as(id);
        self.heard.iter().find(|h| h.0 == own).map(|h| h.1.clone())
    }
}

/// What stands in [`Inner::heard`] for an address the phone `id` was reached at: like its name on the network, and yet none.
fn reached_as(id: &str) -> String {
    format!("adb-{id}-")
}

impl Phones {
    pub fn new(adb: PathBuf, remembered: PathBuf, changed: Box<dyn Fn() + Send + Sync>) -> Arc<Phones> {
        let inner = Inner {
            devices: Vec::new(),
            details: HashMap::new(),
            asking: HashSet::new(),
            of_app: HashSet::new(),
            called: HashMap::new(),
            called_beside: HashMap::new(),
            heard: Vec::new(),
            own_server: false,
            search: Search::Off,
            round: 0,
            stopper: None,
        };
        Arc::new(Phones { inner: Mutex::new(inner), adb, remembered, changed, also: OnceLock::new() })
    }

    /// Who hears of every change too, from now on: the windows of phones' screens (screen.rs).
    pub fn also(&self, f: Box<dyn Fn() + Send + Sync>) {
        let _ = self.also.set(f);
    }

    fn changed(&self) {
        (self.changed)();
        if let Some(f) = self.also.get() {
            f();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks for phones from now on, until [`Phones::stop`].
    pub fn start(self: &Arc<Self>) {
        let round = {
            let mut i = self.lock();
            if i.search != Search::Off {
                return;
            }
            i.search = Search::Looking;
            i.round += 1;
            i.round
        };
        let me = self.clone();
        let _ = std::thread::Builder::new().name("phones".into()).spawn(move || me.look(round));
    }

    pub fn stop(&self) {
        let mut i = self.lock();
        i.round += 1;
        i.search = Search::Off;
        if let Some(s) = i.stopper.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    pub fn search(&self) -> Search {
        let i = self.lock();
        // One is there and has not said yet who it is: not "no phone connected" for that moment.
        if i.search == Search::On && i.devices.iter().any(|d| !i.said(d)) && i.devices.iter().all(|d| matches!(d.state, State::Offline | State::Away) || !i.said(d)) {
            return Search::Looking;
        }
        i.search.clone()
    }

    fn look(self: Arc<Self>, round: u64) {
        let mut tries = 0u32;
        loop {
            let mut own = false;
            let track = Track::start().or_else(|_| {
                start_server(&self.adb)?;
                own = true;
                Track::start()
            });
            {
                let mut i = self.lock();
                if i.round != round {
                    return;
                }
                i.own_server = own;
                match &track {
                    Ok(t) => i.stopper = t.stopper(),
                    Err(e) => {
                        log!("phones: no adb: {e}");
                        i.search = Search::Failed(e.clone());
                    }
                }
            }
            match track {
                Ok(mut t) => {
                    tries = 0;
                    while let Ok(list) = t.next() {
                        if !self.found(round, list) {
                            return;
                        }
                    }
                    if self.lock().round != round {
                        return;
                    }
                    // The server ended: another program's adb of another version does that.
                    log!("phones: the adb server ended");
                }
                Err(_) => self.changed(),
            }
            tries += 1;
            std::thread::sleep(Duration::from_millis(500 * u64::from(tries.min(10))));
            if self.lock().round != round {
                return;
            }
        }
    }

    /// The server's new list. `false` when nobody looks for phones any more.
    fn found(self: &Arc<Self>, round: u64, list: Vec<Device>) -> bool {
        let new: Vec<String> = {
            let mut i = self.lock();
            if i.round != round {
                return false;
            }
            i.search = Search::On;
            i.devices = list;
            i.devices.iter().for_each(|d| crate::log::is_phone(&d.serial, &d.serial));
            let ready: Vec<String> = i.devices.iter().filter(|d| d.state == State::Ready).map(|d| d.serial.clone()).collect();
            ready.into_iter().filter(|s| !i.details.contains_key(s)).collect()
        };
        for serial in new {
            self.ask(serial);
        }
        self.call_back(None);
        self.changed();
        true
    }

    /// Reaches for the phones the app knows over Wi-Fi and does not have now. adb does that itself for a paired phone whose
    /// announcement it hears; not for one the app made reachable with the cable once, not where the router keeps
    /// announcements to itself, and not any more when a phone was away for longer than a minute and a half.
    ///
    /// `wanted` is one whose folder is open: only that one is reached for, and it need not be known to the app.
    ///
    /// Not more than every ten seconds, so it can be called whenever it might help.
    pub fn call_back(self: &Arc<Self>, wanted: Option<&str>) {
        let key = wanted.unwrap_or_default();
        {
            let mut i = self.lock();
            if i.search != Search::On || i.called.get(key).is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
                return;
            }
            i.called.insert(key.to_string(), Instant::now());
        }
        let known = self.known(wanted);
        if known.is_empty() {
            return;
        }
        let me = self.clone();
        let _ = std::thread::Builder::new().name("phones-wifi".into()).spawn(move || me.reach(known, false));
    }

    /// The same at once, and for as long as it takes: for a window that has lost the phone `id`, and asks for it again and
    /// again (screen/own.rs).
    ///
    /// Where it was a moment ago it most likely is again, so each time only that address is tried here. Old announcements can
    /// lie beside it, and it takes up to eight seconds to learn that nobody answers at one: they are for a thread of their own.
    pub fn call_now(self: &Arc<Self>, id: &str) {
        if self.lock().search != Search::On {
            return;
        }
        let known = self.known(Some(id));
        let last = self.lock().reached_at(id).filter(|_| !known.is_empty() && adb::allowed(id));
        let Some(at) = last else {
            return self.reach(known, true);
        };
        std::thread::sleep(ADBS_OWN);
        if self.useful().iter().any(|k| k.id == id || k.serial == at) {
            return;
        }
        self.let_go(&at);
        if adb::connect_wifi(&at).is_ok() {
            log!("phones: one is back over Wi-Fi");
        } else {
            self.call_back(Some(id));
        }
    }

    /// The phones to reach for: all the app knows over Wi-Fi, or the `wanted` one.
    fn known(&self, wanted: Option<&str>) -> Vec<Remembered> {
        let mut known = remembered(&std::fs::read_to_string(&self.remembered).unwrap_or_default());
        let mut i = self.lock();
        i.of_app.extend(known.iter().map(|r| r.number().to_string()));
        if let Some(id) = wanted {
            known.retain(|r| r.number() == id);
            // Paired in another way, and adb found it by itself: its announcement has its number.
            if !i.of_app.contains(id) {
                known.push(Remembered { id: id.to_string(), guid: String::new(), address: String::new() });
            }
        }
        known
    }

    fn reach(&self, known: Vec<Remembered>, urgent: bool) {
        std::thread::sleep(ADBS_OWN);
        let here = self.useful();
        let away: Vec<Remembered> = known
            .into_iter()
            .filter(|r| {
                adb::allowed(r.number())
                    && !here.iter().any(|k| k.id == r.number() || k.serial == r.address || !r.guid.is_empty() && k.serial.starts_with(&r.guid))
            })
            .collect();
        if away.is_empty() {
            return;
        }
        let (announced, heard) = (adb::announced(), self.lock().heard.clone());
        #[cfg(target_os = "macos")]
        let own_server = self.lock().own_server;
        std::thread::scope(|s| {
            for r in &away {
                let (mut now, heard) = (announced.clone(), &heard);
                s.spawn(move || {
                    // A server that starts while macOS asks whether this program may reach the Wi-Fi hears no phone for
                    // minutes, also after "Allow", and one beside another program's hears some and not others. macOS knows
                    // them all. Only when the server was started from here: with the app's, macOS would only now begin to
                    // ask about this program, which had no need of the Wi-Fi so far.
                    #[cfg(target_os = "macos")]
                    if own_server && !now.iter().any(|(name, _)| r.is_called(name)) {
                        now.extend(crate::hear::ways(r.number(), Duration::from_secs(3)));
                    }
                    now.extend(heard.iter().cloned());
                    let connect = |at: &str| {
                        if urgent {
                            self.let_go(at);
                        }
                        adb::connect_wifi(at).is_ok()
                    };
                    if r.ways(&now).into_iter().any(connect) {
                        log!("phones: one is back over Wi-Fi");
                    }
                });
            }
        });
    }

    /// An address adb still has in its list and gets no answer from: it says "already connected" of that one, and tries it
    /// again by itself only every ten seconds. Somebody waits in front of a window, so adb gives it up.
    fn let_go(&self, at: &str) {
        let is_offline = || self.lock().devices.iter().any(|d| d.serial == at && d.state == State::Offline);
        if is_offline() && adb::let_go(at).is_ok() {
            let t = Instant::now();
            while is_offline() && t.elapsed() < Duration::from_secs(1) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Somebody looks at the phones. Those that are away are reached for, and each of the others is asked again how full its
    /// battery and its storage are.
    pub fn refresh(self: &Arc<Self>) {
        self.call_back(None);
        let ready: Vec<String> = self.lock().devices.iter().filter(|d| d.state == State::Ready).map(|d| d.serial.clone()).collect();
        for s in ready {
            self.ask(s);
        }
    }

    fn ask(self: &Arc<Self>, serial: String) {
        if !self.lock().asking.insert(serial.clone()) {
            return;
        }
        let me = self.clone();
        let _ = std::thread::Builder::new().name("phone-details".into()).spawn(move || {
            let said = adb::run(&serial, QUESTION, Duration::from_secs(15));
            let wifi = said.is_ok() && adb::by_wifi(&serial);
            let announced = if wifi { adb::announced() } else { Vec::new() };
            let mut i = me.lock();
            i.asking.remove(&serial);
            match said {
                Ok(text) => {
                    let new = details(&text);
                    crate::log::is_phone(&new.id, &serial);
                    if wifi {
                        i.hear(&new.id, &serial, announced);
                    }
                    let old = i.details.insert(serial, new.clone());
                    drop(i);
                    if old.as_ref() != Some(&new) {
                        me.changed();
                    }
                }
                Err(e) => {
                    log!("phones: one said nothing of itself: {e}");
                    // It is not shown before it has ([`Phones::list`]), so once more, for as long as adb has it.
                    let again = i.search == Search::On && i.devices.iter().any(|d| d.serial == serial && !i.said(d));
                    drop(i);
                    if again {
                        std::thread::sleep(Duration::from_secs(3));
                        me.ask(serial);
                    }
                }
            }
        });
    }

    /// The phones to show, by name. One that was only just connected is not among them until it has said who it is: its
    /// folder goes by its own number and name, and over Wi-Fi adb's word for it is neither. A folder made under that word
    /// would belong to a phone nobody has.
    pub fn list(&self) -> Vec<Known> {
        let i = self.lock();
        let said: Vec<Device> = i.devices.iter().filter(|d| i.said(d)).cloned().collect();
        merge(&said, &i.details)
    }

    /// All that adb has, also one that has not said who it is.
    fn all(&self) -> Vec<Known> {
        let i = self.lock();
        merge(&i.devices, &i.details)
    }

    /// Those of them that can be used: a cable whose "Allow USB debugging" nobody has tapped brings nothing, and the phone is
    /// reached for over the Wi-Fi all the same.
    fn useful(&self) -> Vec<Known> {
        self.all().into_iter().filter(|k| k.state == State::Ready).collect()
    }

    /// Another adb serial of a phone that is reached by `serial` now: its Wi-Fi,
    /// when that is the cable. One the app knows there and adb does not have is
    /// reached for, and is there the next time.
    pub fn beside(self: &Arc<Self>, id: &str, serial: &str) -> Option<String> {
        let mut i = self.lock();
        if i.devices.iter().any(|d| d.serial == serial && d.by_wifi()) {
            return None;
        }
        let there = |d: &&Device| d.by_wifi() && d.state == State::Ready && i.details.get(&d.serial).is_some_and(|x| x.id == id);
        let mut ways: Vec<&str> = i.devices.iter().filter(there).map(|d| d.serial.as_str()).collect();
        // The encrypted one first, which goes by a name and not by an address.
        ways.sort_by_key(|w| w.contains(':'));
        if let Some(way) = ways.first() {
            return Some(way.to_string());
        }
        if i.called_beside.get(id).is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return None;
        }
        i.called_beside.insert(id.to_string(), Instant::now());
        drop(i);
        let known = remembered(&std::fs::read_to_string(&self.remembered).unwrap_or_default());
        if let Some(r) = known.into_iter().find(|r| r.number() == id) {
            let _ = std::thread::Builder::new().name("phones-wifi".into()).spawn(move || {
                if r.ways(&adb::announced()).into_iter().any(|at| adb::connect_wifi(at).is_ok()) {
                    log!("phones: one on the cable is reached over Wi-Fi too");
                }
            });
        }
        None
    }

    /// The phone that goes by `name`: its own number, or the adb serial of any
    /// way to it. The app can be on a phone's Wi-Fi while its cable is in, and
    /// then the cable's is the one in the list.
    pub fn find(&self, name: &str) -> Option<Known> {
        let own = self.lock().details.get(name).map(|d| d.id.clone()).filter(|id| !id.is_empty());
        self.list().into_iter().find(|k| k.id == name || k.serial == name || own.as_ref() == Some(&k.id))
    }

    /// The own number of the phone that goes by `name`, as above. It need not be there now: one that was, in this run, is known.
    pub fn id_of(&self, name: &str) -> Option<String> {
        let own = self.lock().details.get(name).map(|d| d.id.clone()).filter(|id| !id.is_empty());
        own.or_else(|| self.find(name).map(|k| k.id))
    }

    /// The adb serial a phone is reached by now, if it is.
    pub fn serial_of(&self, id: &str) -> Option<String> {
        self.list().into_iter().find(|k| k.id == id && k.state == State::Ready).map(|k| k.serial)
    }

    /// How the cable of a phone stands that is in and brings nothing: adb has no answer through it, or the phone waits
    /// there for somebody to allow this computer. By its number alone when it has never answered: that is the cable's serial.
    pub fn bad_cable(&self, id: &str) -> Option<State> {
        let i = self.lock();
        let this = |d: &&Device| !d.by_wifi() && (d.serial == id || i.details.get(&d.serial).is_some_and(|x| x.id == id));
        i.devices.iter().find(this).map(|d| d.state).filter(|s| *s != State::Ready)
    }
}

/// A phone in the app's list of those it has reached over Wi-Fi (wireless.rs, `KnownDevice`).
#[derive(Debug, PartialEq, Eq)]
struct Remembered {
    /// `ro.serialno`; "" when the app did not learn it.
    id: String,
    /// What it calls itself on the network; "" when it was reached with the cable's help.
    guid: String,
    address: String,
}

impl Remembered {
    /// The phone's own number: also when the app only learned the name `adb-<number>-<six letters>`.
    fn number(&self) -> &str {
        if !self.id.is_empty() {
            return &self.id;
        }
        self.guid.strip_prefix("adb-").and_then(|n| n.rsplit_once('-')).map_or("", |(n, _)| n)
    }

    /// Is this its name on the network? `adb-<number>-<six letters>`, and there can be a ` (2)` behind it.
    fn is_called(&self, name: &str) -> bool {
        let by_number = || name.strip_prefix("adb-")?.strip_prefix(self.number()).map(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()));
        !self.guid.is_empty() && name.starts_with(&self.guid) || !self.number().is_empty() && by_number() == Some(true)
    }

    /// Where it may be, the likeliest first: where it says it is, and then where it once was. The router gives addresses
    /// anew, and Android the port each time Wireless debugging is switched on. An old announcement can still be there beside
    /// the new one, so there can be several.
    fn ways<'a>(&'a self, announced: &'a [(String, String)]) -> Vec<&'a str> {
        let mut all: Vec<&str> = Vec::new();
        for at in announced.iter().filter(|(n, _)| self.is_called(n)).map(|(_, at)| at.as_str()).chain([self.address.as_str()]) {
            if !at.is_empty() && !all.contains(&at) {
                all.push(at);
            }
        }
        all
    }
}

fn remembered(text: &str) -> Vec<Remembered> {
    let list = Json::parse(text).unwrap_or(Json::Null);
    list.list()
        .iter()
        .filter_map(|p| {
            let of = |k: &str| p.get(k).and_then(Json::text).unwrap_or("").to_string();
            let r = Remembered { id: of("hardwareSerial"), guid: of("guid"), address: of("address") };
            // It goes into a line to adb as it is.
            let fine = !r.address.is_empty() && r.address.chars().all(|c| c.is_ascii_alphanumeric() || ".:-_".contains(c));
            fine.then_some(r)
        })
        .collect()
}

/// All of it in one go: each question on its own would be a round trip.
const QUESTION: &str = "echo \"id $(getprop ro.serialno)\"; echo \"model $(getprop ro.product.model)\"; \
    echo \"df $(df -k /storage/emulated/0 2>/dev/null | tail -n 1)\"; dumpsys battery 2>/dev/null; \
    echo \"name $(settings get global device_name 2>/dev/null)\"";

fn details(text: &str) -> Details {
    let mut d = Details::default();
    let mut model = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("id ") {
            d.id = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("model ") {
            model = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("name ") {
            let v = v.trim();
            // A phone nobody named says "null" (the app has the same rule, clean_device_name).
            if !v.is_empty() && v != "null" && v.chars().count() <= 64 {
                d.name = v.to_string();
            }
        } else if let Some(v) = line.strip_prefix("df ") {
            // What it is on, all, used, free, in kilobytes.
            let n: Vec<u64> = v.split_whitespace().skip(1).filter_map(|w| w.parse().ok()).collect();
            if let [total, _, free, ..] = n[..] {
                (d.total, d.free) = (total * 1024, free * 1024);
            }
        } else if let Some(v) = line.strip_prefix("level: ") {
            d.battery = v.parse().ok().filter(|l| *l <= 100);
        } else if line.ends_with("powered: true") {
            d.charging = true;
        }
    }
    if d.name.is_empty() {
        d.name = model;
    }
    d
}

fn merge(devices: &[Device], details: &HashMap<String, Details>) -> Vec<Known> {
    let mut out: Vec<Known> = Vec::new();
    for v in devices {
        // One that is starting up or was just unplugged is no use to anyone yet.
        if matches!(v.state, State::Offline | State::Away) {
            continue;
        }
        let d = details.get(&v.serial);
        let known = Known {
            id: d.map(|d| d.id.clone()).filter(|i| !i.is_empty()).unwrap_or_else(|| v.serial.clone()),
            serial: v.serial.clone(),
            name: d.map(|d| d.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                if v.model.is_empty() { "Android phone".to_string() } else { v.model.clone() }
            }),
            state: v.state,
            wifi: v.by_wifi(),
            battery: d.and_then(|d| d.battery),
            charging: d.is_some_and(|d| d.charging),
            free: d.map_or(0, |d| d.free),
            total: d.map_or(0, |d| d.total),
        };
        // The same phone both ways: the one that can be used, and the cable of two, which is the faster one.
        let good = |k: &Known| (k.state == State::Ready, !k.wifi);
        match out.iter_mut().find(|k| k.id == known.id) {
            Some(k) if good(&known) > good(k) => *k = known,
            Some(_) => {}
            None => out.push(known),
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
    out
}

fn start_server(exe: &std::path::Path) -> adb::Res<()> {
    let mut c = if exe.exists() { Command::new(exe) } else { Command::new("adb") };
    // As the app starts it (adb.rs, adb_command): a leftover of these turns off finding phones over Wi-Fi.
    c.arg("start-server").env_remove("ADB_MDNS_OPENSCREEN").env_remove("ADB_MDNS");
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    // The server runs on after this, and must not take files of this program along.
    #[cfg(target_os = "macos")]
    crate::mac::alone(&mut c);
    let done = c.status().map_err(|e| format!("adb would not start: {e}"))?;
    if done.success() { Ok(()) } else { Err(format!("adb would not start ({done})")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "id R5CT10TRY01\r\nmodel SM-A135F\r\ndf /dev/fuse         51379880 28311552  23068328  56% /storage/emulated\r\n\
        Current Battery Service state:\r\n  AC powered: false\r\n  USB powered: true\r\n  Wireless powered: false\r\n  status: 2\r\n  level: 84\r\n  scale: 100\r\nname Galaxy A13\r\n";

    #[test]
    fn what_a_phone_says_of_itself() {
        let d = details(SAID);
        assert_eq!((d.id.as_str(), d.name.as_str()), ("R5CT10TRY01", "Galaxy A13"));
        assert_eq!((d.battery, d.charging), (Some(84), true));
        assert_eq!((d.total, d.free), (51379880 * 1024, 23068328 * 1024));
        let bare = details("id X\nmodel M2006C3LG\ndf \nname null\n");
        assert_eq!((bare.name.as_str(), bare.battery, bare.free), ("M2006C3LG", None, 0));
        assert_eq!(details(""), Details::default());
    }

    #[test]
    fn phones_known_over_wifi() {
        let text = r#"[{"label":"A","address":"192.168.1.20:5555","guid":null,"hardwareSerial":"R5CT"},
            {"label":"B","address":"192.168.1.21:37015","guid":"adb-N55-x","hardwareSerial":null},{"label":"C","address":"1.2.3.4:5 && x"}]"#;
        let r = remembered(text);
        assert_eq!(r.len(), 2, "an address that is none is left out");
        assert_eq!((r[0].id.as_str(), r[0].guid.as_str(), r[0].address.as_str()), ("R5CT", "", "192.168.1.20:5555"));
        assert_eq!((r[1].id.as_str(), r[1].guid.as_str()), ("", "adb-N55-x"));
        assert!(remembered("").is_empty() && remembered("{}").is_empty() && remembered("[1, null]").is_empty());
    }

    #[test]
    fn where_a_phone_may_be() {
        let say = |n: &str, at: &str| (n.to_string(), at.to_string());
        let now = [
            say("adb-N55-x", "192.168.1.22:37417"),
            say("adb-R5CT10-y", "192.168.1.20:1"),
            say("adb-N55-x (2)", "192.168.1.22:46035"),
            say("adb-R5CT", "192.168.1.23:5555"),
        ];
        let r = remembered(
            r#"[{"address":"192.168.1.24:5555","guid":null,"hardwareSerial":"R5CT"},{"address":"192.168.1.22:46035","guid":"adb-N55-x","hardwareSerial":null}]"#,
        );
        assert_eq!(r[0].ways(&now), ["192.168.1.23:5555", "192.168.1.24:5555"], "not the phone whose number only begins the same");
        assert_eq!((r[1].number(), r[1].ways(&now)), ("N55", vec!["192.168.1.22:37417", "192.168.1.22:46035"]), "an old announcement is not the only one tried");
        let only_its_number = Remembered { id: "N55".into(), guid: String::new(), address: String::new() };
        assert_eq!(only_its_number.ways(&now), r[1].ways(&now));

        // Nobody announces it any more: where it was reached last, by its address or by its name.
        let p = Phones::new("adb".into(), "none.json".into(), Box::new(|| {}));
        p.lock().hear("N55", "adb-N55-x (2)._adb-tls-connect._tcp", now.to_vec());
        p.lock().hear("N55", "192.168.1.22:46035", Vec::new());
        assert_eq!(only_its_number.ways(&p.lock().heard), ["192.168.1.22:46035", "192.168.1.22:37417"]);
        assert_eq!(p.lock().heard.len(), 4, "each address once");

        // In front of a window that has lost it, only the address it was reached at is tried over and over.
        assert_eq!(p.lock().reached_at("N55").as_deref(), Some("192.168.1.22:46035"));
        assert_eq!(p.lock().reached_at("R5CT"), None, "announced, and not reached yet");
    }

    #[test]
    fn a_phone_is_shown_once_it_has_said_who_it_is() {
        let p = Phones::new("adb".into(), "none.json".into(), Box::new(|| {}));
        let wifi = "adb-R5CT10TRY01-a._adb-tls-connect._tcp";
        {
            let mut i = p.lock();
            i.search = Search::On;
            i.devices = vec![Device { serial: wifi.into(), state: State::Ready, model: "SM A135F".into() }];
        }
        assert!(p.list().is_empty(), "a folder would be made under adb's word for it");
        assert_eq!((p.all().len(), p.search()), (1, Search::Looking), "it is there all the same");
        p.lock().details.insert(wifi.into(), details(SAID));
        assert_eq!((p.list()[0].id.as_str(), p.list()[0].name.as_str(), p.search()), ("R5CT10TRY01", "Galaxy A13", Search::On));
        // One that waits for its "Allow" cannot be asked: shown at once.
        p.lock().devices.push(Device { serial: "0123".into(), state: State::Unauthorized, model: String::new() });
        assert_eq!((p.list().len(), p.search()), (2, Search::On));
        assert_eq!(p.useful().len(), 1, "and it is still reached for over the Wi-Fi");
        // Gone from adb's list it is still known by that name: its window may wait for it.
        p.lock().devices.clear();
        assert_eq!((p.find(wifi), p.id_of(wifi).as_deref()), (None, Some("R5CT10TRY01")));
    }

    #[test]
    fn a_phone_on_the_cable_and_on_wifi_is_one() {
        let dev = |serial: &str, state| Device { serial: serial.into(), state, model: "SM A135F".into() };
        let mut said = HashMap::new();
        said.insert("adb-R5CT10TRY01-a._adb-tls-connect._tcp".to_string(), details(SAID));
        let wifi = dev("adb-R5CT10TRY01-a._adb-tls-connect._tcp", State::Ready);
        let cable = dev("R5CT10TRY01", State::Ready);
        // Before the cable's one has answered they are two; its serial is its id, so they are not for long.
        let k = merge(&[wifi.clone(), cable.clone()], &said);
        assert_eq!(k.len(), 1);
        assert_eq!((k[0].serial.as_str(), k[0].wifi), ("R5CT10TRY01", false));
        said.insert("R5CT10TRY01".to_string(), details(SAID));
        for order in [[wifi.clone(), cable.clone()], [cable.clone(), wifi.clone()]] {
            let k = merge(&order, &said);
            assert_eq!(k.len(), 1);
            assert_eq!((k[0].serial.as_str(), k[0].name.as_str()), ("R5CT10TRY01", "Galaxy A13"));
        }
        for state in [State::Offline, State::Away, State::Unauthorized] {
            for order in [[wifi.clone(), dev("R5CT10TRY01", state)], [dev("R5CT10TRY01", state), wifi.clone()]] {
                let k = merge(&order, &said);
                assert!(k.len() == 1 && k[0].wifi, "a cable that brings nothing: the Wi-Fi one is it");
            }
        }
        assert_eq!(merge(&[dev("0123", State::Unauthorized)], &said)[0].state, State::Unauthorized);
    }
}
