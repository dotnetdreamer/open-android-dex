//! What went through the phone: every app on this computer that went online,
//! the websites each one reached, the data each moved, live.
//!
//! The counting is on the relay's hot path (proxy.rs), so it is atomics there:
//! a flow holds its app's and its website's counters and adds to them as the
//! bytes pass. The lock is for the lists, taken when a connection starts or
//! ends and once a second by the sampler.
//!
//! For a secure website (https) the relay sees the name, the port, the time and
//! the size: the content is encrypted between the app and the website. Nothing
//! here is written to disk.

use std::collections::{HashMap, VecDeque};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::owner::Identity;

/// A minute of samples, one a second.
const HISTORY: usize = 60;
/// The connections kept for the details, newest last.
const MAX_FLOWS: usize = 800;

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Closes a connection's socket from outside the thread that works on it.
///
/// The shutdown tells the other end, and makes every read and write begun
/// after it fail at once. One already waiting on the socket in another thread
/// is a different matter on Windows: the shutdown does not end it (seen for a
/// read and, with an app or a website that has stopped reading, for a write,
/// which then waits for as long as that end likes). So what waits on the
/// socket is ended too, whichever thread began it.
pub fn close_now(s: &TcpStream) {
    let _ = s.shutdown(std::net::Shutdown::Both);
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        // SAFETY: the socket is open (borrowed), and no operation of our own is named: all of the socket's are ended.
        unsafe {
            windows_sys::Win32::System::IO::CancelIoEx(s.as_raw_socket() as usize as *mut core::ffi::c_void, std::ptr::null());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Open,
    Done,
    Failed,
    Blocked,
}

impl Outcome {
    fn from_u8(v: u8) -> Outcome {
        match v {
            1 => Outcome::Done,
            2 => Outcome::Failed,
            3 => Outcome::Blocked,
            _ => Outcome::Open,
        }
    }
}

/// One website one app reached.
pub struct Site {
    pub host: String,
    bytes: AtomicU64,
    conns: AtomicU32,
    blocked: AtomicU32,
    last_ms: AtomicU64,
}

/// One app on this computer.
pub struct App {
    pub who: Identity,
    up: AtomicU64,
    down: AtomicU64,
    conns: AtomicU32,
    open: AtomicU32,
    blocked: AtomicU32,
    failed: AtomicU32,
    last_ms: AtomicU64,
    sites: Mutex<HashMap<String, Arc<Site>>>,
    rates: Mutex<Rates>,
}

#[derive(Default)]
struct Rates {
    last_up: u64,
    last_down: u64,
    up: f64,
    down: f64,
    hist_up: VecDeque<f32>,
    hist_down: VecDeque<f32>,
}

impl Rates {
    fn sample(&mut self, up: u64, down: u64, secs: f64) {
        self.up = (up.saturating_sub(self.last_up)) as f64 / secs;
        self.down = (down.saturating_sub(self.last_down)) as f64 / secs;
        self.last_up = up;
        self.last_down = down;
        push(&mut self.hist_up, self.up as f32);
        push(&mut self.hist_down, self.down as f32);
    }

    /// Nothing moves any more: the speed is none, and the minute ends there.
    fn rest(&mut self) {
        self.up = 0.0;
        self.down = 0.0;
        push(&mut self.hist_up, 0.0);
        push(&mut self.hist_down, 0.0);
    }
}

fn push(q: &mut VecDeque<f32>, v: f32) {
    q.push_back(v);
    while q.len() > HISTORY {
        q.pop_front();
    }
}

/// One connection an app made.
pub struct Flow {
    pub id: u64,
    pub app: Arc<App>,
    pub site: Arc<Site>,
    pub port: u16,
    /// A tunnel (https and anything else secure): only its size and timing are seen.
    pub secure: bool,
    pub method: String,
    pub path: String,
    pub started_ms: u64,
    ended_ms: AtomicU64,
    up: AtomicU64,
    down: AtomicU64,
    outcome: AtomicU8,
    connect_ms: AtomicU32,
    reason: Mutex<Option<String>>,
    /// The sockets to shut when a block made now covers the connection.
    sockets: Mutex<Vec<TcpStream>>,
    /// The connection is to end now, whatever its two ends do.
    gone: AtomicBool,
    watch: Arc<Totals>,
}

impl Flow {
    pub fn add_up(&self, n: u64) {
        self.up.fetch_add(n, Ordering::Relaxed);
        self.app.up.fetch_add(n, Ordering::Relaxed);
        self.site.bytes.fetch_add(n, Ordering::Relaxed);
        self.watch.up.fetch_add(n, Ordering::Relaxed);
    }

    pub fn add_down(&self, n: u64) {
        self.down.fetch_add(n, Ordering::Relaxed);
        self.app.down.fetch_add(n, Ordering::Relaxed);
        self.site.bytes.fetch_add(n, Ordering::Relaxed);
        self.watch.down.fetch_add(n, Ordering::Relaxed);
    }

    pub fn connected(&self, ms: u32) {
        self.connect_ms.store(ms.max(1), Ordering::Relaxed);
    }

    /// Keeps a socket of the connection, for [`Flow::cut`] and the session's
    /// end to close. False when the connection is not to be carried any more:
    /// a block cut it, or the session ended, while this socket was on its way.
    /// The socket is closed here and now then, and nothing of the connection
    /// is kept.
    ///
    /// The app's end is handed over as the request comes in, the website's
    /// end only once the website has answered, which takes a moment and
    /// through a phone a long one. A block made in that moment closes the
    /// app's end; the website's end comes here after it. This once looked
    /// only at whether the session had ended, so the website's end was kept,
    /// and the relay went on to send the website the request the app had
    /// made: of a website blocked a second before.
    ///
    /// The look and the keeping are one step under the sockets' lock, and so
    /// are a cut's taking of the sockets and its mark on the connection. So a
    /// socket is either kept before the cut, and closed by the cut, or handed
    /// over after the cut, and closed here: never kept open past either.
    pub fn hold(&self, s: &TcpStream) -> bool {
        let left = {
            let mut sockets = self.sockets.lock().unwrap();
            if !self.is_gone() && !self.watch.ended.load(Ordering::SeqCst) {
                if let Ok(c) = s.try_clone() {
                    sockets.push(c);
                }
                return true;
            }
            std::mem::take(&mut *sockets)
        };
        self.let_go();
        for held in &left {
            close_now(held);
        }
        close_now(s);
        false
    }

    /// Says how the connection ended, once: the first end's word stands. True for that first end.
    fn settle(&self, outcome: Outcome, reason: Option<String>) -> bool {
        if self
            .outcome
            .compare_exchange(Outcome::Open as u8, outcome as u8, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        self.ended_ms.store(now_ms(), Ordering::Relaxed);
        if reason.is_some() {
            *self.reason.lock().unwrap() = reason;
        }
        self.app.open.fetch_sub(1, Ordering::Relaxed);
        match outcome {
            Outcome::Failed => {
                self.app.failed.fetch_add(1, Ordering::Relaxed);
            }
            Outcome::Blocked => {
                self.app.blocked.fetch_add(1, Ordering::Relaxed);
                self.site.blocked.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
        true
    }

    fn finish(&self, outcome: Outcome, reason: Option<String>) {
        if self.settle(outcome, reason) {
            self.sockets.lock().unwrap().clear();
        }
    }

    pub fn fail(&self, why: &str) {
        self.finish(Outcome::Failed, Some(why.to_string()));
    }

    pub fn block(&self, why: &str) {
        self.finish(Outcome::Blocked, Some(why.to_string()));
    }

    pub fn done(&self) {
        self.finish(Outcome::Done, None);
    }

    /// The connection is to end now, whatever its two ends do: the relay's
    /// reads look here every little while (proxy.rs, `pump`), on top of what
    /// [`close_now`] does to the sockets.
    pub fn let_go(&self) {
        self.gone.store(true, Ordering::SeqCst);
    }

    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::SeqCst)
    }

    /// Closes the connection where it stands, for a block made while it is
    /// open: every socket it has so far, and any that is handed over after
    /// (the website's end, when the website was still being reached).
    ///
    /// False for a connection with no socket yet: its request has only just
    /// come in, and the relay checks the block list after handing over the
    /// app's end (proxy.rs, `serve`), so the new block stops it there.
    pub fn cut(&self, why: &str) -> bool {
        let sockets: Vec<TcpStream> = {
            let mut held = self.sockets.lock().unwrap();
            if held.is_empty() {
                return false;
            }
            // Under the lock a hand-over looks under: a socket that comes after this is refused.
            self.let_go();
            // And blocked is how the connection ended, before its own thread can say anything else of it.
            self.settle(Outcome::Blocked, Some(why.to_string()));
            std::mem::take(&mut *held)
        };
        for s in &sockets {
            close_now(s);
        }
        true
    }

    pub fn is_open(&self) -> bool {
        Outcome::from_u8(self.outcome.load(Ordering::Relaxed)) == Outcome::Open
    }

    fn row(&self) -> FlowRow {
        let ended = self.ended_ms.load(Ordering::Relaxed);
        let connect = self.connect_ms.load(Ordering::Relaxed);
        FlowRow {
            id: self.id,
            app: self.app.who.key.clone(),
            host: self.site.host.clone(),
            port: self.port,
            secure: self.secure,
            method: if self.secure { String::new() } else { self.method.clone() },
            path: if self.secure { String::new() } else { self.path.clone() },
            started_ms: self.started_ms,
            took_ms: if ended > 0 { ended.saturating_sub(self.started_ms) } else { now_ms().saturating_sub(self.started_ms) },
            connect_ms: if connect > 0 { Some(connect) } else { None },
            up: self.up.load(Ordering::Relaxed),
            down: self.down.load(Ordering::Relaxed),
            outcome: Outcome::from_u8(self.outcome.load(Ordering::Relaxed)),
            reason: self.reason.lock().unwrap().clone(),
        }
    }
}

/// The relay's totals, every app together.
#[derive(Default)]
pub struct Totals {
    pub up: AtomicU64,
    pub down: AtomicU64,
    /// The session has ended: every connection is closed, a late one as it arrives.
    ended: AtomicBool,
}

#[derive(Default)]
struct Lists {
    apps: HashMap<String, Arc<App>>,
    flows: VecDeque<Arc<Flow>>,
    next_id: u64,
    rates: Rates,
    sampled: Option<Instant>,
}

#[derive(Default)]
pub struct Watch {
    pub totals: Arc<Totals>,
    lists: Mutex<Lists>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRow {
    pub key: String,
    pub name: String,
    pub exe: String,
    pub path: Option<String>,
    pub up: u64,
    pub down: u64,
    pub rate_up: f64,
    pub rate_down: f64,
    pub conns: u32,
    pub open: u32,
    pub blocked: u32,
    pub failed: u32,
    pub sites: u32,
    pub last_ms: u64,
    /// The websites with the most data, at most three.
    pub top: Vec<String>,
    /// The last minute, both ways together, oldest first.
    pub spark: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteRow {
    pub host: String,
    /// The whole website `host` is part of, when that is a wider name and the
    /// system knows it for certain (site.rs). Filled in on the way to the page.
    pub site: Option<String>,
    pub bytes: u64,
    pub conns: u32,
    pub blocked: u32,
    pub last_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRow {
    pub id: u64,
    pub app: String,
    pub host: String,
    pub port: u16,
    pub secure: bool,
    pub method: String,
    pub path: String,
    pub started_ms: u64,
    pub took_ms: u64,
    pub connect_ms: Option<u32>,
    pub up: u64,
    pub down: u64,
    pub outcome: Outcome,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDetail {
    pub app: AppRow,
    pub sites: Vec<SiteRow>,
    pub flows: Vec<FlowRow>,
    pub hist_up: Vec<f32>,
    pub hist_down: Vec<f32>,
}

/// The totals and the minute behind them, for the live chart.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
    pub rate_up: f64,
    pub rate_down: f64,
    pub hist_up: Vec<f32>,
    pub hist_down: Vec<f32>,
}

impl Watch {
    /// A connection starts: its app and website found or added.
    pub fn begin(&self, who: Identity, host: &str, port: u16, secure: bool, method: &str, path: &str) -> Arc<Flow> {
        let now = now_ms();
        let mut lists = self.lists.lock().unwrap();
        let app = lists
            .apps
            .entry(who.key.clone())
            .or_insert_with(|| {
                Arc::new(App {
                    who,
                    up: AtomicU64::new(0),
                    down: AtomicU64::new(0),
                    conns: AtomicU32::new(0),
                    open: AtomicU32::new(0),
                    blocked: AtomicU32::new(0),
                    failed: AtomicU32::new(0),
                    last_ms: AtomicU64::new(now),
                    sites: Mutex::new(HashMap::new()),
                    rates: Mutex::new(Rates::default()),
                })
            })
            .clone();
        app.conns.fetch_add(1, Ordering::Relaxed);
        app.open.fetch_add(1, Ordering::Relaxed);
        app.last_ms.store(now, Ordering::Relaxed);
        let site = {
            let mut sites = app.sites.lock().unwrap();
            sites
                .entry(host.to_ascii_lowercase())
                .or_insert_with(|| {
                    Arc::new(Site {
                        host: host.to_ascii_lowercase(),
                        bytes: AtomicU64::new(0),
                        conns: AtomicU32::new(0),
                        blocked: AtomicU32::new(0),
                        last_ms: AtomicU64::new(now),
                    })
                })
                .clone()
        };
        site.conns.fetch_add(1, Ordering::Relaxed);
        site.last_ms.store(now, Ordering::Relaxed);
        lists.next_id += 1;
        let flow = Arc::new(Flow {
            id: lists.next_id,
            app,
            site,
            port,
            secure,
            method: method.to_string(),
            path: redact_path(path),
            started_ms: now,
            ended_ms: AtomicU64::new(0),
            up: AtomicU64::new(0),
            down: AtomicU64::new(0),
            outcome: AtomicU8::new(Outcome::Open as u8),
            connect_ms: AtomicU32::new(0),
            reason: Mutex::new(None),
            sockets: Mutex::new(Vec::new()),
            gone: AtomicBool::new(false),
            watch: self.totals.clone(),
        });
        lists.flows.push_back(flow.clone());
        // The oldest that has ended makes room. One still open stays however old:
        // the list is how a block made later, and the session's end, find it to close it.
        while lists.flows.len() > MAX_FLOWS {
            match lists.flows.iter().position(|f| !f.is_open()) {
                Some(i) => {
                    lists.flows.remove(i);
                }
                None => break,
            }
        }
        flow
    }

    /// Once a second: every rate and the minute behind it.
    pub fn sample(&self) {
        let mut lists = self.lists.lock().unwrap();
        let now = Instant::now();
        let secs = lists.sampled.map(|t| now.duration_since(t).as_secs_f64()).unwrap_or(1.0).max(0.2);
        lists.sampled = Some(now);
        let (up, down) = (self.totals.up.load(Ordering::Relaxed), self.totals.down.load(Ordering::Relaxed));
        lists.rates.sample(up, down, secs);
        for app in lists.apps.values() {
            let (u, d) = (app.up.load(Ordering::Relaxed), app.down.load(Ordering::Relaxed));
            app.rates.lock().unwrap().sample(u, d, secs);
        }
    }

    pub fn traffic(&self) -> Traffic {
        let lists = self.lists.lock().unwrap();
        Traffic {
            up: self.totals.up.load(Ordering::Relaxed),
            down: self.totals.down.load(Ordering::Relaxed),
            rate_up: lists.rates.up,
            rate_down: lists.rates.down,
            hist_up: lists.rates.hist_up.iter().copied().collect(),
            hist_down: lists.rates.hist_down.iter().copied().collect(),
        }
    }

    /// Every app, the busiest first.
    pub fn apps(&self) -> Vec<AppRow> {
        let lists = self.lists.lock().unwrap();
        let mut rows: Vec<AppRow> = lists.apps.values().map(|a| app_row(a)).collect();
        rows.sort_by(|a, b| (b.up + b.down).cmp(&(a.up + a.down)).then(b.last_ms.cmp(&a.last_ms)));
        rows
    }

    pub fn open_count(&self) -> u32 {
        let lists = self.lists.lock().unwrap();
        lists.apps.values().map(|a| a.open.load(Ordering::Relaxed)).sum()
    }

    /// One app's websites and its last connections. None for an app not seen.
    pub fn detail(&self, key: &str) -> Option<AppDetail> {
        let lists = self.lists.lock().unwrap();
        let app = lists.apps.get(key)?.clone();
        let mut sites: Vec<SiteRow> = app
            .sites
            .lock()
            .unwrap()
            .values()
            .map(|s| SiteRow {
                host: s.host.clone(),
                site: None,
                bytes: s.bytes.load(Ordering::Relaxed),
                conns: s.conns.load(Ordering::Relaxed),
                blocked: s.blocked.load(Ordering::Relaxed),
                last_ms: s.last_ms.load(Ordering::Relaxed),
            })
            .collect();
        sites.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(b.last_ms.cmp(&a.last_ms)));
        let flows: Vec<FlowRow> = lists
            .flows
            .iter()
            .rev()
            .filter(|f| f.app.who.key == key)
            .take(120)
            .map(|f| f.row())
            .collect();
        // The row first: it takes the rates' lock itself.
        let row = app_row(&app);
        let rates = app.rates.lock().unwrap();
        Some(AppDetail {
            app: row,
            sites,
            flows,
            hist_up: rates.hist_up.iter().copied().collect(),
            hist_down: rates.hist_down.iter().copied().collect(),
        })
    }

    /// Every website across every app, the most data first.
    pub fn sites(&self) -> Vec<SiteRow> {
        let lists = self.lists.lock().unwrap();
        let mut by_host: HashMap<String, SiteRow> = HashMap::new();
        for app in lists.apps.values() {
            for s in app.sites.lock().unwrap().values() {
                let row = by_host.entry(s.host.clone()).or_insert_with(|| SiteRow {
                    host: s.host.clone(),
                    site: None,
                    bytes: 0,
                    conns: 0,
                    blocked: 0,
                    last_ms: 0,
                });
                row.bytes += s.bytes.load(Ordering::Relaxed);
                row.conns += s.conns.load(Ordering::Relaxed);
                row.blocked += s.blocked.load(Ordering::Relaxed);
                row.last_ms = row.last_ms.max(s.last_ms.load(Ordering::Relaxed));
            }
        }
        let mut rows: Vec<SiteRow> = by_host.into_values().collect();
        rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(b.last_ms.cmp(&a.last_ms)));
        rows
    }

    /// The connections open now that `covers` says to close. How many closed.
    pub fn cut(&self, covers: impl Fn(&Flow) -> bool, why: &str) -> usize {
        let open: Vec<Arc<Flow>> = {
            let lists = self.lists.lock().unwrap();
            lists.flows.iter().filter(|f| f.is_open() && covers(f)).cloned().collect()
        };
        open.iter().filter(|f| f.cut(why)).count()
    }

    /// Closes every connection still open: the session is ending.
    pub fn cut_all(&self) {
        // First, so a socket held from now on is closed by its own holder:
        // one held before this is on the list below.
        self.totals.ended.store(true, Ordering::SeqCst);
        let open: Vec<Arc<Flow>> = {
            let lists = self.lists.lock().unwrap();
            lists.flows.iter().filter(|f| f.is_open()).cloned().collect()
        };
        for f in open {
            let sockets: Vec<TcpStream> = {
                let mut held = f.sockets.lock().unwrap();
                f.let_go();
                std::mem::take(&mut *held)
            };
            for s in &sockets {
                close_now(s);
            }
        }
    }

    /// The session has ended: nothing moves any more. Without this the last
    /// second's speed would stay on every row, the sampler gone with the session.
    pub fn rest(&self) {
        let mut lists = self.lists.lock().unwrap();
        lists.rates.rest();
        for app in lists.apps.values() {
            app.rates.lock().unwrap().rest();
        }
    }

    /// The apps a search for `query` finds, by their keys: by name, by program
    /// file, or by any website the app reached, not only the biggest shown on its row.
    pub fn search(&self, query: &str) -> Vec<String> {
        let q = query.trim().to_lowercase();
        let lists = self.lists.lock().unwrap();
        lists
            .apps
            .values()
            .filter(|a| {
                q.is_empty()
                    || a.who.name.to_lowercase().contains(&q)
                    || a.who.exe.to_lowercase().contains(&q)
                    || a.sites.lock().unwrap().keys().any(|host| host.contains(&q))
            })
            .map(|a| a.who.key.clone())
            .collect()
    }

    /// Starts the lists afresh. An app with a connection still open stays, with
    /// what its open connections have moved so far and nothing older: they keep
    /// counting into the same app. The totals keep everything.
    pub fn clear(&self) {
        struct Kept {
            app: Arc<App>,
            up: u64,
            down: u64,
            conns: u32,
            sites: HashMap<String, (Arc<Site>, u64, u32)>,
        }
        let mut lists = self.lists.lock().unwrap();
        lists.flows.retain(|f| f.is_open());
        let mut kept: HashMap<String, Kept> = HashMap::new();
        for f in lists.flows.iter() {
            let (up, down) = (f.up.load(Ordering::Relaxed), f.down.load(Ordering::Relaxed));
            let k = kept.entry(f.app.who.key.clone()).or_insert_with(|| Kept {
                app: f.app.clone(),
                up: 0,
                down: 0,
                conns: 0,
                sites: HashMap::new(),
            });
            k.up += up;
            k.down += down;
            k.conns += 1;
            let site = k.sites.entry(f.site.host.clone()).or_insert_with(|| (f.site.clone(), 0, 0));
            site.1 += up + down;
            site.2 += 1;
        }
        lists.apps.clear();
        for (key, k) in kept {
            // A chunk on its way through the relay at this instant may be counted
            // once more or once less for the app: the totals are not touched.
            k.app.up.store(k.up, Ordering::Relaxed);
            k.app.down.store(k.down, Ordering::Relaxed);
            k.app.conns.store(k.conns, Ordering::Relaxed);
            k.app.blocked.store(0, Ordering::Relaxed);
            k.app.failed.store(0, Ordering::Relaxed);
            {
                let mut sites = k.app.sites.lock().unwrap();
                sites.clear();
                for (host, (site, bytes, conns)) in k.sites {
                    site.bytes.store(bytes, Ordering::Relaxed);
                    site.conns.store(conns, Ordering::Relaxed);
                    site.blocked.store(0, Ordering::Relaxed);
                    sites.insert(host, site);
                }
            }
            *k.app.rates.lock().unwrap() = Rates { last_up: k.up, last_down: k.down, ..Rates::default() };
            lists.apps.insert(key, k.app);
        }
    }
}

fn app_row(a: &Arc<App>) -> AppRow {
    let sites = a.sites.lock().unwrap();
    let mut top: Vec<(&String, u64)> = sites.iter().map(|(h, s)| (h, s.bytes.load(Ordering::Relaxed))).collect();
    top.sort_by(|x, y| y.1.cmp(&x.1));
    let rates = a.rates.lock().unwrap();
    let spark: Vec<f32> = rates
        .hist_up
        .iter()
        .zip(rates.hist_down.iter())
        .map(|(u, d)| u + d)
        .collect();
    AppRow {
        key: a.who.key.clone(),
        name: a.who.name.clone(),
        exe: a.who.exe.clone(),
        path: a.who.path.clone(),
        up: a.up.load(Ordering::Relaxed),
        down: a.down.load(Ordering::Relaxed),
        rate_up: rates.up,
        rate_down: rates.down,
        conns: a.conns.load(Ordering::Relaxed),
        open: a.open.load(Ordering::Relaxed),
        blocked: a.blocked.load(Ordering::Relaxed),
        failed: a.failed.load(Ordering::Relaxed),
        sites: sites.len() as u32,
        last_ms: a.last_ms.load(Ordering::Relaxed),
        top: top.into_iter().take(3).map(|(h, _)| h.clone()).collect(),
        spark,
    }
}

/// A plain web address's path, its query cut off: a query can carry a
/// password or a token, and the list is for seeing where an app goes.
fn redact_path(path: &str) -> String {
    let p = path.split(['?', '#']).next().unwrap_or("/");
    let mut s: String = p.chars().take(160).collect();
    if path.contains('?') {
        s.push_str("?…");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(key: &str) -> Identity {
        Identity { key: key.into(), name: key.into(), exe: format!("{key}.exe"), path: None }
    }

    #[test]
    fn counts_reach_the_app_the_site_and_the_totals() {
        let w = Watch::default();
        let f = w.begin(who("edge"), "Example.COM", 443, true, "CONNECT", "");
        f.add_up(100);
        f.add_down(900);
        f.done();
        let apps = w.apps();
        assert_eq!(apps.len(), 1);
        assert_eq!((apps[0].up, apps[0].down, apps[0].open, apps[0].sites), (100, 900, 0, 1));
        assert_eq!(w.traffic().down, 900);
        let d = w.detail("edge").unwrap();
        assert_eq!(d.sites[0].host, "example.com");
        assert_eq!(d.sites[0].bytes, 1000);
        assert_eq!(d.flows[0].outcome, Outcome::Done);
    }

    #[test]
    fn the_first_end_says_how_a_connection_ended() {
        let w = Watch::default();
        let f = w.begin(who("a"), "x.org", 80, false, "GET", "/");
        f.block("You blocked x.org");
        f.done();
        let d = w.detail("a").unwrap();
        assert_eq!(d.flows[0].outcome, Outcome::Blocked);
        assert_eq!(d.app.blocked, 1);
        assert_eq!(d.app.open, 0);
    }

    #[test]
    fn a_query_is_not_kept() {
        assert_eq!(redact_path("/login?user=a&pass=b"), "/login?…");
        assert_eq!(redact_path("/a/b"), "/a/b");
    }

    #[test]
    fn clearing_keeps_the_totals() {
        let w = Watch::default();
        let f = w.begin(who("a"), "x.org", 443, true, "CONNECT", "");
        f.add_down(5);
        f.done();
        w.clear();
        assert!(w.apps().is_empty());
        assert_eq!(w.traffic().down, 5);
    }

    /// A connection with real sockets: the flow holds the relay's end, and the
    /// app's end comes back to see whether the connection was closed.
    fn held(w: &Watch, key: &str, host: &str) -> (Arc<Flow>, TcpStream) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let app_end = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (relay_end, _) = l.accept().unwrap();
        let f = w.begin(who(key), host, 443, true, "CONNECT", "");
        f.hold(&relay_end);
        (f, app_end)
    }

    fn closed(app_end: &mut TcpStream) -> bool {
        use std::io::Read;
        app_end.set_read_timeout(Some(std::time::Duration::from_millis(500))).unwrap();
        match app_end.read(&mut [0u8; 1]) {
            Ok(0) => true,
            Ok(_) => false,
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
        }
    }

    #[test]
    fn a_block_closes_an_open_connection_however_many_came_after() {
        let w = Watch::default();
        let (stream, mut app_end) = held(&w, "music", "stream.example");
        for i in 0..MAX_FLOWS + 50 {
            w.begin(who("browser"), &format!("site{i}.example"), 443, true, "CONNECT", "").done();
        }
        assert!(stream.is_open());
        assert_eq!(w.cut(|f| f.app.who.key == "music", "You blocked music"), 1);
        assert!(closed(&mut app_end), "the app's end sees the connection close");
        assert_eq!(w.detail("music").unwrap().flows[0].outcome, Outcome::Blocked);
        // The connections that have ended still make room for new ones.
        assert!(w.lists.lock().unwrap().flows.len() <= MAX_FLOWS + 1);
    }

    /// The website's end of a connection, as the relay gets it once the
    /// connection to the website is there: the relay's end of it, and the
    /// website's own to see whether the relay closed it.
    fn a_websites_end() -> (TcpStream, TcpStream) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let website_end = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (relay_end, _) = l.accept().unwrap();
        (relay_end, website_end)
    }

    /// A block lands while a connection is still being opened: the app's end
    /// is with the connection, the website's end is not there yet. Handed
    /// over once the website has answered, the website's end is closed on the
    /// spot and not kept: nothing more goes through a connection that was cut.
    #[test]
    fn a_socket_handed_to_a_connection_already_cut_is_closed_at_once() {
        let w = Watch::default();
        let (flow, mut app_end) = held(&w, "browser", "blocked.example");
        assert_eq!(w.cut(|_| true, "You blocked blocked.example"), 1);
        assert!(closed(&mut app_end), "the app's end sees the connection close");
        // The website answers only now.
        let (relay_end, mut website_end) = a_websites_end();
        assert!(!flow.hold(&relay_end), "the connection was cut: the website's end is not to be carried");
        assert!(closed(&mut website_end), "the website's end sees the connection close");
        assert!(flow.sockets.lock().unwrap().is_empty(), "nothing of the connection is kept");
        let row = &w.detail("browser").unwrap().flows[0];
        assert_eq!((row.outcome, row.reason.as_deref()), (Outcome::Blocked, Some("You blocked blocked.example")));
        assert_eq!(w.detail("browser").unwrap().app.open, 0);
    }

    /// The same with the block and the website's answer at the same moment,
    /// many times over, whichever of the two is first: the website's end is
    /// closed either way, by the block or by the hand-over, and the connection
    /// counts as blocked, never as failed for another reason.
    #[test]
    fn a_block_and_the_websites_answer_at_the_same_moment_always_end_closed() {
        for round in 0..100 {
            let w = Arc::new(Watch::default());
            let (flow, mut app_end) = held(&w, "browser", "blocked.example");
            let (relay_end, mut website_end) = a_websites_end();
            let start = Arc::new(std::sync::Barrier::new(2));
            // One of the two a little late, the other way round every other round, by more each time.
            let late = std::time::Duration::from_micros(20 * (round / 2 % 10));
            let (block_late, answer_late) = if round % 2 == 0 { (late, Default::default()) } else { (Default::default(), late) };
            let block = {
                let (w, start) = (w.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    std::thread::sleep(block_late);
                    w.cut(|_| true, "You blocked blocked.example")
                })
            };
            let answer = {
                let (flow, start) = (flow.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    std::thread::sleep(answer_late);
                    // What the relay does with a hand-over that is refused (proxy.rs, `serve`).
                    if !flow.hold(&relay_end) {
                        flow.fail("The sharing had stopped");
                    }
                    // The relay's own handle goes with its thread.
                    drop(relay_end);
                })
            };
            assert_eq!(block.join().unwrap(), 1, "round {round}: the block finds the connection");
            answer.join().unwrap();
            assert!(closed(&mut app_end), "round {round}: the app's end sees the connection close");
            assert!(closed(&mut website_end), "round {round}: the website's end sees the connection close");
            assert!(flow.sockets.lock().unwrap().is_empty(), "round {round}: nothing of the connection is kept");
            let row = &w.detail("browser").unwrap().flows[0];
            assert_eq!(
                (row.outcome, row.reason.as_deref()),
                (Outcome::Blocked, Some("You blocked blocked.example")),
                "round {round}: the connection's record"
            );
        }
    }

    #[test]
    fn the_end_of_the_session_closes_an_open_connection_however_many_came_after() {
        let w = Watch::default();
        let (_stream, mut app_end) = held(&w, "music", "stream.example");
        for i in 0..MAX_FLOWS + 50 {
            w.begin(who("browser"), &format!("site{i}.example"), 443, true, "CONNECT", "").done();
        }
        w.cut_all();
        assert!(closed(&mut app_end), "the app's end sees the connection close");
    }

    #[test]
    fn the_live_speed_is_zero_once_the_session_has_ended() {
        let w = Watch::default();
        let f = w.begin(who("a"), "x.org", 443, true, "CONNECT", "");
        w.sample();
        f.add_down(50_000);
        f.add_up(20_000);
        std::thread::sleep(std::time::Duration::from_millis(250));
        w.sample();
        assert!(w.apps()[0].rate_down > 0.0 && w.traffic().rate_down > 0.0);
        w.rest();
        assert_eq!((w.apps()[0].rate_down, w.apps()[0].rate_up), (0.0, 0.0));
        assert_eq!((w.traffic().rate_down, w.traffic().rate_up), (0.0, 0.0));
        assert_eq!(w.detail("a").unwrap().app.rate_down, 0.0);
        assert_eq!(w.traffic().hist_down.last().copied(), Some(0.0), "the chart ends at rest");
        assert_eq!(w.apps()[0].spark.last().copied(), Some(0.0));
        assert_eq!(w.traffic().down, 50_000, "what moved stays counted");
    }

    #[test]
    fn clearing_the_list_keeps_an_open_connection_counting_for_its_app() {
        let w = Watch::default();
        let f = w.begin(who("a"), "x.org", 443, true, "CONNECT", "");
        f.add_down(5);
        w.begin(who("a"), "old.org", 443, true, "CONNECT", "").done();
        let other = w.begin(who("b"), "y.org", 443, true, "CONNECT", "");
        other.add_up(9);
        other.done();
        w.clear();
        // The app with a connection still open stays, with what that connection has moved.
        let apps = w.apps();
        assert_eq!(apps.len(), 1);
        assert_eq!((apps[0].key.as_str(), apps[0].down, apps[0].conns, apps[0].open, apps[0].sites), ("a", 5, 1, 1, 1));
        f.add_down(7);
        assert_eq!(w.apps()[0].down, 12);
        let d = w.detail("a").unwrap();
        assert_eq!((d.sites.len(), d.sites[0].host.as_str(), d.sites[0].bytes, d.flows.len()), (1, "x.org", 12, 1));
        // The app's next connection joins the same count.
        let next = w.begin(who("a"), "x.org", 443, true, "CONNECT", "");
        next.add_down(100);
        assert_eq!((w.apps().len(), w.apps()[0].down, w.apps()[0].conns), (1, 112, 2));
        f.done();
        next.done();
        assert_eq!(w.apps()[0].open, 0);
        assert_eq!((w.traffic().down, w.traffic().up), (112, 9), "the totals keep everything");
    }

    #[test]
    fn a_search_finds_any_website_an_app_reached() {
        let w = Watch::default();
        for (host, bytes) in [("big.example", 1000), ("bigger.example", 2000), ("biggest.example", 3000), ("small.example", 1)] {
            let f = w.begin(who("browser"), host, 443, true, "CONNECT", "");
            f.add_down(bytes);
            f.done();
        }
        w.begin(who("mail"), "imap.example", 993, true, "CONNECT", "").done();
        assert_eq!(w.search("SMALL.ex"), ["browser"], "not one of the three biggest websites");
        assert_eq!(w.search("mail"), ["mail"]);
        let mut both = w.search("example");
        both.sort();
        assert_eq!(both, ["browser", "mail"]);
        assert!(w.search("nothing-here").is_empty());
        assert_eq!(w.search("  ").len(), 2, "no words to look for finds every app");
    }
}
