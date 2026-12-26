//! The relay on this computer: an HTTP proxy on loopback that the system's
//! proxy setting points at (sysproxy.rs), so apps that follow the setting (the
//! browsers, most apps) send their connections here.
//!
//! Each connection's first request says where it goes: `CONNECT host:port`
//! for a secure website, an absolute `http://` address for a plain one. The
//! relay finds the app that opened the connection (owner.rs), checks the block
//! list (rules.rs), and opens the same connection the way the session goes
//! (`Route`): made again by the phone (phone.rs), or straight out of this
//! computer's tethering adapter with the phone's TTL (USB tethering, hotspot).
//! Then it passes the bytes both ways, counting them (watch.rs).
//!
//! A plain http request is passed on with `Connection: close`: a proxy client
//! may send its next request on the same connection to another website, and
//! this connection is tied to the website it opened.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};

use super::every;
use super::owner::{self, Identity};
use super::phone::Relay;
use super::rules::Rules;
use super::watch::{close_now, Flow, Watch};

/// The line of a request in which the "Every program" engine names the program
/// a connection belongs to, by its process (openandroiddex-tun, engine.rs,
/// `FROM_HEADER`). The engine runs in this app's own process (every.rs), so a
/// request of the engine's reaches the relay from this app's own pid.
const FROM_HEADER: &str = "X-Oadx-From";

/// A connection that has said nothing in this long is not going to.
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_HEAD: usize = 64 * 1024;
/// More open at once than any browser keeps: past it, a quick refusal.
const MAX_CONNECTIONS: usize = 1500;
const STACK: usize = 256 * 1024;
/// Once the website has finished, how long the app gets to let go.
const LINGER: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(10) };
const DIRECT_CONNECT: Duration = Duration::from_secs(10);
/// How long a wait for bytes goes on before it looks up to see whether its
/// connection is to end, or the sharing has stopped.
const LOOK: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(1) };
/// Why a connection that came in as the sharing stopped was not carried.
const STOPPED: &str = "The sharing had stopped";

/// How a connection leaves this computer.
#[derive(Clone)]
pub enum Route {
    /// Nowhere for now: the phone is away. The words are what the app is told.
    Down(String),
    /// Made again by the phone.
    Phone(Arc<Relay>),
    /// Out of this computer, from `bind` (the tethering adapter's address) and with `ttl`.
    Direct { bind: Option<Ipv4Addr>, ttl: Option<u32> },
}

pub struct Shared {
    pub route: Mutex<Route>,
    pub watch: Arc<Watch>,
    pub rules: Arc<Rules>,
    pub port: u16,
    open: AtomicUsize,
    /// Recent times to a first byte of a new connection, for the details.
    connects: Mutex<VecDeque<u32>>,
    /// The sharing is stopping: nothing new is carried, and nothing waits on.
    stopped: AtomicBool,
    /// The connections whose first request is still waited for, each under a
    /// number of its own. They belong to no app and no website yet, so the
    /// lists (watch.rs) do not have them: the stop closes them from here.
    waiting: Mutex<HashMap<u64, TcpStream>>,
    next_waiting: AtomicU64,
    /// How many connections the relay has begun to open a way out for, so
    /// far: what a test waits for to act in the very moment a connection is
    /// being opened, past the block list's check and before the website has
    /// answered.
    #[cfg(test)]
    pub opening: AtomicUsize,
}

impl Shared {
    pub fn route(&self) -> Route {
        self.route.lock().unwrap().clone()
    }

    pub fn set_route(&self, route: Route) {
        *self.route.lock().unwrap() = route;
    }

    /// The middle of the recent connect times, in ms.
    pub fn connect_ms(&self) -> Option<u32> {
        let c = self.connects.lock().unwrap();
        if c.is_empty() {
            return None;
        }
        let mut v: Vec<u32> = c.iter().copied().collect();
        v.sort_unstable();
        Some(v[v.len() / 2])
    }
}

pub struct Proxy {
    pub shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

impl Proxy {
    /// Listens on 127.0.0.1, on `port` or, when another program has it, the
    /// first free one after it.
    pub fn start(port: u16, route: Route, watch: Arc<Watch>, rules: Arc<Rules>) -> Result<Proxy, String> {
        #[cfg(target_os = "macos")]
        more_open_files();
        let mut last = String::new();
        let mut bound = None;
        for p in port..port.saturating_add(40) {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, p)) {
                Ok(l) => {
                    bound = Some((l, p));
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        let Some((listener, port)) = bound else {
            return Err(format!("No port near {port} is free on this computer ({last})"));
        };
        let shared = Arc::new(Shared {
            route: Mutex::new(route),
            watch,
            rules,
            port,
            open: AtomicUsize::new(0),
            connects: Mutex::new(VecDeque::new()),
            stopped: AtomicBool::new(false),
            waiting: Mutex::new(HashMap::new()),
            next_waiting: AtomicU64::new(0),
            #[cfg(test)]
            opening: AtomicUsize::new(0),
        });
        let accept = {
            let shared = shared.clone();
            thread::Builder::new()
                .name("net-accept".into())
                .spawn(move || accept_loop(listener, shared))
                .map_err(|e| e.to_string())?
        };
        log::info!("internet: relay listening on 127.0.0.1:{port}");
        Ok(Proxy { shared, accept: Some(accept) })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    /// Stops listening and closes every connection still open: the ones
    /// carried, and the ones that have not said yet where they want to go.
    pub fn stop(&mut self) {
        if self.shared.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        // The accept is blocking: one connection wakes it to see the flag.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.shared.port)),
            Duration::from_millis(500),
        );
        if let Some(t) = self.accept.take() {
            let _ = t.join();
        }
        // After the flag: a connection noted from here on sees the flag itself (`first_request`).
        let waiting: Vec<TcpStream> = self.shared.waiting.lock().unwrap().drain().map(|(_, s)| s).collect();
        for s in &waiting {
            close_now(s);
        }
        self.shared.watch.cut_all();
        log::info!("internet: relay on 127.0.0.1:{} stopped", self.shared.port);
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A Mac lets a program that is opened from the Dock have 256 files open,
/// sockets among them, and a connection carried here takes eight. One busy
/// browser uses that up. After that connections end with nothing in them, and
/// nothing else in the app can open anything either. A program may ask for
/// more by itself, and 10240 is the most that every macOS gives. Windows has
/// no such limit, and Linux begins at four times as many.
#[cfg(target_os = "macos")]
fn more_open_files() {
    const WANTED: libc::rlim_t = 10_240;
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is alive for both calls, which read and write nothing else.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 || limit.rlim_cur >= WANTED {
            return;
        }
        limit.rlim_cur = WANTED.min(limit.rlim_max);
        if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
            log::warn!("internet: no more open files than before: {}", std::io::Error::last_os_error());
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        match listener.accept() {
            Ok((client, peer)) => {
                if shared.stopped.load(Ordering::SeqCst) {
                    return;
                }
                if shared.open.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    let mut client = client;
                    let _ = client.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                shared.open.fetch_add(1, Ordering::Relaxed);
                let shared = shared.clone();
                let spawned = thread::Builder::new().name("net-conn".into()).stack_size(STACK).spawn(move || {
                    serve(client, peer.port(), &shared);
                    shared.open.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_err() {
                    log::warn!("internet: no thread for a new connection");
                }
            }
            Err(e) => {
                if shared.stopped.load(Ordering::SeqCst) {
                    return;
                }
                log::warn!("internet: accept failed: {e}");
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// What a connection's first request asks for.
#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    version: String,
    host: String,
    port: u16,
    /// The path and query, for a plain http request.
    path: String,
    /// CONNECT: a tunnel whose bytes are the app's own business.
    tunnel: bool,
}

#[derive(Debug, PartialEq)]
enum Parsed {
    Proxy(Request),
    /// A request for this address itself, as a browser opening it would make.
    Here,
    Bad,
}

/// The connection's first request, waited for until the app sends it, the
/// half minute runs out, or the sharing stops. Until the request is here the
/// connection is in no list, so it is noted with the relay itself for the
/// stop to close: a browser opens connections ahead of use and says nothing
/// on them, and before this a stop left each of them, and its thread, for the
/// rest of the half minute.
fn first_request(client: &mut TcpStream, shared: &Shared) -> Option<(Vec<u8>, Vec<u8>)> {
    let key = shared.next_waiting.fetch_add(1, Ordering::Relaxed);
    if let Ok(held) = client.try_clone() {
        shared.waiting.lock().unwrap().insert(key, held);
    }
    // Looked at after the note above: a stop that went through the notes before this one was there is seen here.
    let stopped = || shared.stopped.load(Ordering::SeqCst);
    let request = if stopped() { None } else { read_head(client, stopped) };
    shared.waiting.lock().unwrap().remove(&key);
    request
}

fn serve(mut client: TcpStream, peer_port: u16, shared: &Arc<Shared>) {
    let _ = client.set_nodelay(true);
    let Some((head, rest)) = first_request(&mut client, shared) else { return };
    let req = match parse(&head) {
        Parsed::Proxy(r) => r,
        Parsed::Here => {
            reply_page(&mut client, "200 OK", "Open Android DeX", &[
                "This address shares a phone's internet with this computer.",
                "Apps on this computer use the address while the sharing is on. There is nothing to do on this page.",
            ]);
            return;
        }
        Parsed::Bad => {
            let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    };

    let who = whose(&head, owner::client_pid(peer_port, shared.port), every::trusted_pid());
    let flow = shared.watch.begin(who.clone(), &req.host, req.port, req.tunnel, &req.method, &req.path);
    if !flow.hold(&client) {
        flow.fail(STOPPED);
        return;
    }
    if let Some(rule) = shared.rules.check(&who.exe, &req.host) {
        flow.block(&rule.reason());
        reply_blocked(&mut client, &req);
        return;
    }

    #[cfg(test)]
    shared.opening.fetch_add(1, Ordering::SeqCst);
    let t0 = Instant::now();
    let mut upstream = match open(&shared.route(), &req.host, req.port) {
        Ok(s) => s,
        Err(why) => {
            flow.fail(&why);
            reply_failed(&mut client, &req, &why);
            return;
        }
    };
    let ms = t0.elapsed().as_millis().min(u32::MAX as u128) as u32;
    flow.connected(ms);
    {
        let mut c = shared.connects.lock().unwrap();
        c.push_back(ms);
        while c.len() > 24 {
            c.pop_front();
        }
    }
    // The website has answered. A block made while it was being reached, or the sharing's stop,
    // has closed the app's end already: the website's end is closed here too, and nothing of the
    // app's request goes out to it.
    if !flow.hold(&upstream) {
        // A block has said how the connection ended; with none, the stop is why.
        flow.fail(STOPPED);
        return;
    }

    let sent = if req.tunnel {
        if client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").is_err() {
            flow.done();
            return;
        }
        upstream.write_all(&rest).map(|_| rest.len())
    } else {
        let out = rewrite_head(&head, &req);
        upstream.write_all(&out).and_then(|_| upstream.write_all(&rest)).map(|_| out.len() + rest.len())
    };
    match sent {
        Ok(n) => flow.add_up(n as u64),
        Err(e) => {
            flow.fail(&format!("The connection broke: {e}"));
            return;
        }
    }
    relay(client, upstream, &flow);
    flow.done();
}

/// The process a request says the connection is from (`X-Oadx-From: 1234`).
fn named_program(head: &[u8]) -> Option<u32> {
    latin1(head).split("\r\n").skip(1).find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.trim().eq_ignore_ascii_case(FROM_HEADER) {
            return None;
        }
        value.trim().parse().ok().filter(|pid| *pid != 0)
    })
}

/// Who a connection belongs to: the program at its other end (`client`, the
/// process that has the connection's far end, where the system says).
///
/// A connection that came in through "Every program" was opened by the engine
/// in this app's own process (`trusted`), whatever program's traffic it
/// carries, and the engine's request names that program in a line of its own.
/// The line is taken from the engine's process and from no other: a program
/// that writes the line into a request of its own is still listed, and
/// blocked, as itself. A request of the engine's with no such line is of a
/// program the system did not name: an unknown app, not the engine.
fn whose(head: &[u8], client: Option<u32>, trusted: Option<u32>) -> Identity {
    match client {
        Some(pid) if Some(pid) == trusted => named_program(head).map(owner::identity_of).unwrap_or_else(Identity::unknown),
        Some(pid) => owner::identity_of(pid),
        None => Identity::unknown(),
    }
}

/// A connection out the way `route` says.
pub fn open(route: &Route, host: &str, port: u16) -> Result<TcpStream, String> {
    match route {
        Route::Down(why) => Err(why.clone()),
        Route::Phone(relay) => relay.open(host, port).map(|(s, _)| s),
        Route::Direct { bind, ttl } => direct(host, port, *bind, *ttl),
    }
}

/// Out of this computer: from the tethering adapter's address when there is
/// one, so the connection takes the phone's way even with other networks up,
/// and with the TTL the phone's own traffic has, so the phone passes it on
/// looking like its own.
fn direct(host: &str, port: u16, bind: Option<Ipv4Addr>, ttl: Option<u32>) -> Result<TcpStream, String> {
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|_| format!("This computer could not find {host}"))?
        .collect();
    // A bound IPv4 address or an IPv4 TTL: the IPv4 addresses only.
    let v4_only = bind.is_some() || ttl.is_some();
    let mut last = format!("This computer could not reach {host}");
    for addr in addrs.into_iter().filter(|a| !v4_only || a.is_ipv4()) {
        let sock = match Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP)) {
            Ok(s) => s,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        if let Some(t) = ttl {
            let _ = sock.set_ttl_v4(t);
        }
        if let Some(b) = bind {
            if let Err(e) = sock.bind(&SocketAddr::from((b, 0)).into()) {
                last = format!("The phone's network on this computer is gone ({e})");
                continue;
            }
        }
        match sock.connect_timeout(&addr.into(), DIRECT_CONNECT) {
            Ok(()) => {}
            // A website that takes the connection, answers and ends it at once: the wait for the
            // connection can find the website's goodbye already there, and calls that a failure, with
            // no error of the system's behind it. The socket has its other end all the same, and the
            // answer waits on it: connected.
            Err(e) if e.raw_os_error().is_none() && sock.peer_addr().is_ok() => {}
            Err(e) => {
                last = format!("{host} did not answer ({e})");
                continue;
            }
        }
        let _ = sock.set_tcp_nodelay(true);
        return Ok(sock.into());
    }
    Err(last)
}

/// Both ways at once until both have ended, every byte counted.
fn relay(client: TcpStream, upstream: TcpStream, flow: &Arc<Flow>) {
    let (Ok(client_read), Ok(upstream_write)) = (client.try_clone(), upstream.try_clone()) else {
        return;
    };
    let f = flow.clone();
    let up = thread::Builder::new()
        .name("net-up".into())
        .stack_size(STACK)
        .spawn(move || pump(client_read, upstream_write, &f, |n| f.add_up(n)));
    let (Ok(upstream_read), Ok(client_write)) = (upstream.try_clone(), client.try_clone()) else {
        return;
    };
    pump(upstream_read, client_write, flow, |n| flow.add_down(n));
    // The website is done: the app has had everything, and a little while to
    // let go. Then the connection ends from here: an app that keeps its end
    // open (a browser does, with a connection it has put aside) would
    // otherwise keep the connection, and its thread, for as long as it likes.
    if let Ok(t) = up {
        let until = Instant::now() + LINGER;
        while !t.is_finished() && !flow.is_gone() && Instant::now() < until {
            thread::sleep(Duration::from_millis(25));
        }
        // The app's way may be waiting in a write to a website that reads no more: ended with the rest.
        flow.let_go();
        close_now(&client);
        close_now(&upstream);
        let _ = t.join();
    }
    let _ = upstream.shutdown(Shutdown::Both);
    let _ = client.shutdown(Shutdown::Both);
}

/// Whether `s` has something to read, waiting up to `wait` for it: bytes, the
/// other end's goodbye, or an error, each of which a read then answers at once.
///
/// A wait, and not a read with a time limit: Windows says of a read that ran
/// into its time limit that the socket is in no known state after and may
/// have lost data, since the read may have been given up in the very moment
/// the bytes came. A wait takes nothing off the socket, so giving a wait up
/// loses nothing.
#[cfg(windows)]
fn wait_readable(s: &TcpStream, wait: Duration) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, SOCKET_ERROR, WSAPOLLFD};

    let mut fd = WSAPOLLFD { fd: s.as_raw_socket() as usize, events: POLLRDNORM, revents: 0 };
    // SAFETY: one entry, alive for the call.
    match unsafe { WSAPoll(&mut fd, 1, wait.as_millis().min(i32::MAX as u128) as i32) } {
        0 => Ok(false),
        SOCKET_ERROR => Err(std::io::Error::last_os_error()),
        _ => Ok(true),
    }
}

/// On a Mac the same wait (`poll`). The look below is not for there: it sets
/// a time limit first, and macOS sets nothing any more on a connection whose
/// two ways have both ended, though bytes may still lie on it unread. An app
/// that had closed its own way first lost the end of the answer to that.
#[cfg(target_os = "macos")]
fn wait_readable(s: &TcpStream, wait: Duration) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one entry, alive for the call.
    match unsafe { libc::poll(&mut fd, 1, wait.as_millis().min(i32::MAX as u128) as i32) } {
        0 => Ok(false),
        -1 => match std::io::Error::last_os_error() {
            e if e.kind() == std::io::ErrorKind::Interrupted => Ok(false),
            e => Err(e),
        },
        _ => Ok(true),
    }
}

/// Elsewhere a look at the socket with a time limit does the same: a look
/// takes nothing off the socket either, and its time limit is the system's own.
#[cfg(not(any(windows, target_os = "macos")))]
fn wait_readable(s: &TcpStream, wait: Duration) -> std::io::Result<bool> {
    s.set_read_timeout(Some(wait))?;
    match s.peek(&mut [0u8; 1]) {
        Ok(_) => Ok(true),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// One way of a connection, until its source ends or the connection is let go.
/// It waits for bytes a little at a time ([`LOOK`]) and looks up in between:
/// closing the socket from another thread does not end a wait already begun.
fn pump(mut from: TcpStream, mut to: TcpStream, flow: &Flow, count: impl Fn(u64)) {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        if flow.is_gone() {
            break;
        }
        match wait_readable(&from, LOOK) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => break,
        }
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                // A write that waits (the other end reads no more) is ended from outside when the connection is let go.
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
                count(n as u64);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = to.shutdown(Shutdown::Write);
}

/// The request's head and whatever came after it in the same reads. None when
/// the connection ends first, the half minute runs out, or `given_up` says so.
fn read_head(s: &mut TcpStream, given_up: impl Fn() -> bool) -> Option<(Vec<u8>, Vec<u8>)> {
    let until = Instant::now() + HEAD_TIMEOUT;
    let mut acc: Vec<u8> = Vec::with_capacity(2048);
    let mut buf = [0u8; 8192];
    loop {
        loop {
            if given_up() || Instant::now() >= until {
                return None;
            }
            match wait_readable(s, LOOK) {
                Ok(true) => break,
                Ok(false) => {}
                Err(_) => return None,
            }
        }
        let n = match s.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        let from = acc.len().saturating_sub(3);
        acc.extend_from_slice(&buf[..n]);
        if let Some(i) = acc[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + i + 4;
            let rest = acc.split_off(end);
            return Some((acc, rest));
        }
        if acc.len() > MAX_HEAD {
            return None;
        }
    }
}

/// Bytes as Latin-1 text: one char per byte, so a head passed on unchanged stays byte for byte.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn to_latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

fn parse(head: &[u8]) -> Parsed {
    let text = latin1(head);
    let first = text.split("\r\n").next().unwrap_or("");
    // A request line is the method, the target and the version, one space between.
    let parts: Vec<&str> = first.split(' ').collect();
    let [method, target, version] = parts[..] else { return Parsed::Bad };
    if method.is_empty() || target.is_empty() || !version.starts_with("HTTP/") {
        return Parsed::Bad;
    }
    let version = version.to_string();
    if method.eq_ignore_ascii_case("CONNECT") {
        return match split_host_port(target, 443) {
            Some((host, port)) => Parsed::Proxy(Request {
                method: "CONNECT".into(),
                version,
                host,
                port,
                path: String::new(),
                tunnel: true,
            }),
            None => Parsed::Bad,
        };
    }
    if target.starts_with('/') {
        return Parsed::Here;
    }
    let lower = target.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("http://").map(|_| &target[7..]) else { return Parsed::Bad };
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..cut];
    let mut path = rest[cut..].to_string();
    if path.is_empty() || path.starts_with('?') {
        path.insert(0, '/');
    }
    if let Some(hash) = path.find('#') {
        path.truncate(hash);
    }
    // Credentials in the address are not the website's name.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    match split_host_port(authority, 80) {
        Some((host, port)) => Parsed::Proxy(Request { method: method.to_string(), version, host, port, path, tunnel: false }),
        None => Parsed::Bad,
    }
}

/// "example.com:443", "[2001:db8::1]:443" or a bare name with the default port.
fn split_host_port(target: &str, default: u16) -> Option<(String, u16)> {
    let (host, port) = if let Some(v6) = target.strip_prefix('[') {
        let end = v6.find(']')?;
        let port = v6[end + 1..].strip_prefix(':').map(|p| p.parse().ok()).unwrap_or(Some(default))?;
        (v6[..end].to_string(), port)
    } else if let Some((h, p)) = target.rsplit_once(':') {
        if h.contains(':') {
            // a bare IPv6 address with no brackets and no port
            (target.to_string(), default)
        } else {
            (h.to_string(), p.parse().ok()?)
        }
    } else {
        (target.to_string(), default)
    };
    let valid = !host.is_empty()
        && host.len() <= 255
        && port != 0
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    valid.then_some((host, port))
}

/// The request as the website wants it: the path, not the whole address, and
/// none of the proxy's own headers.
fn rewrite_head(head: &[u8], req: &Request) -> Vec<u8> {
    let text = latin1(head);
    let mut out = format!("{} {} {}\r\n", req.method, req.path, req.version);
    for line in text.split("\r\n").skip(1) {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        // The adapter's own line too: a website is never told which process a request is from.
        if matches!(name.as_str(), "proxy-connection" | "proxy-authorization" | "connection" | "keep-alive") || name.eq_ignore_ascii_case(FROM_HEADER) {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    to_latin1(&out)
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&#39;".to_string(),
            c => c.to_string(),
        })
        .collect()
}

/// A small page a browser shows for a plain web address.
fn reply_page(s: &mut TcpStream, status: &str, title: &str, lines: &[&str]) {
    let mut body = String::from(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">\
         <style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:#090b10;color:#f3f5f9;\
         font:15px/1.55 'Segoe UI',system-ui,sans-serif}main{max-width:480px;padding:28px;text-align:center}\
         h1{font-size:21px;margin:0 0 10px}p{color:#a9b2c1;margin:6px 0}</style>",
    );
    body.push_str(&format!("<title>{}</title></head><body><main><h1>{}</h1>", escape(title), escape(title)));
    for l in lines {
        body.push_str(&format!("<p>{}</p>", escape(l)));
    }
    body.push_str("</main></body></html>");
    let _ = s.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    );
    let _ = s.write_all(body.as_bytes());
}

fn reply_blocked(s: &mut TcpStream, req: &Request) {
    if req.tunnel {
        let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let blocked = format!("{} is blocked on this computer.", req.host);
    let again = format!(
        "To allow {} again, open Open Android DeX, then the Internet tab, then Blocked.",
        req.host
    );
    reply_page(s, "403 Forbidden", "Blocked by Open Android DeX", &[&blocked, &again]);
}

fn reply_failed(s: &mut TcpStream, req: &Request, why: &str) {
    if req.tunnel {
        let _ = s.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let title = format!("The phone could not open {}", req.host);
    reply_page(s, "502 Bad Gateway", &title, &[why]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxied(head: &str) -> Request {
        match parse(head.as_bytes()) {
            Parsed::Proxy(r) => r,
            other => panic!("not a proxy request: {other:?}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_adapters_line_is_the_one_the_adapter_writes() {
        assert_eq!(FROM_HEADER, openandroiddex_tun::engine::FROM_HEADER);
        let head = openandroiddex_tun::engine::request("example.com:443", Some(4242));
        assert_eq!(named_program(head.as_bytes()), Some(4242));
        assert_eq!(named_program(openandroiddex_tun::engine::request("example.com:443", None).as_bytes()), None);
    }

    #[test]
    fn the_program_a_request_names_is_read_from_its_own_line_only() {
        let named = |head: &str| named_program(head.as_bytes());
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nHost: a.example:443\r\nX-Oadx-From: 77\r\n\r\n"), Some(77));
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nx-oadx-from:  77 \r\n\r\n"), Some(77), "any case, spaces around");
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nHost: a.example:443\r\n\r\n"), None);
        // Not a number, nothing, process 0, and the words in another line's value or in the address.
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nX-Oadx-From: chrome\r\n\r\n"), None);
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nX-Oadx-From:\r\n\r\n"), None);
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nX-Oadx-From: 0\r\n\r\n"), None);
        assert_eq!(named("CONNECT a.example:443 HTTP/1.1\r\nCookie: X-Oadx-From: 5\r\n\r\n"), None);
        assert_eq!(named("GET http://a.example/?X-Oadx-From:%205 HTTP/1.1\r\nHost: a.example\r\n\r\n"), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_adapters_line_is_taken_from_the_adapters_helper_and_from_no_other_program() {
        let me = std::process::id();
        let head = format!("CONNECT a.example:443 HTTP/1.1\r\nHost: a.example:443\r\n{FROM_HEADER}: {me}\r\n\r\n");
        let own = Identity::own();
        // From the helper (process 4 stands for it): the program named in the line.
        assert_eq!(whose(head.as_bytes(), Some(4), Some(4)), own);
        // From any other program, with or without a helper running: that program itself, whatever the line says.
        let system = owner::identity_of(4);
        assert_ne!(system, own);
        assert_eq!(whose(head.as_bytes(), Some(4), Some(999_999)), system);
        assert_eq!(whose(head.as_bytes(), Some(4), None), system);
        // From the helper with no line: an unknown app, not the helper's own file.
        assert_eq!(whose(b"CONNECT a.example:443 HTTP/1.1\r\n\r\n", Some(me), Some(me)), Identity::unknown());
        // From nobody the system names: unknown, line or no line.
        assert_eq!(whose(head.as_bytes(), None, Some(4)), Identity::unknown());
    }

    #[test]
    fn a_plain_request_is_passed_on_without_the_adapters_line() {
        let head = b"GET http://example.com/a HTTP/1.1\r\nHost: example.com\r\nX-Oadx-From: 77\r\nAccept: */*\r\n\r\n";
        let Parsed::Proxy(req) = parse(head) else { panic!("not read") };
        let out = latin1(&rewrite_head(head, &req));
        assert!(!out.to_ascii_lowercase().contains("x-oadx-from"), "{out}");
        assert!(out.contains("Accept: */*\r\n"));
    }

    #[test]
    fn reads_a_tunnel() {
        let r = proxied("CONNECT www.example.com:443 HTTP/1.1\r\nHost: www.example.com:443\r\n\r\n");
        assert!(r.tunnel);
        assert_eq!((r.host.as_str(), r.port), ("www.example.com", 443));
        let v6 = proxied("CONNECT [2606:4700::1111]:8443 HTTP/1.1\r\n\r\n");
        assert_eq!((v6.host.as_str(), v6.port), ("2606:4700::1111", 8443));
    }

    #[test]
    fn reads_a_plain_request() {
        let r = proxied("GET http://user:pw@Example.com:8080/a/b?c=d#frag HTTP/1.1\r\nHost: example.com\r\n\r\n");
        assert!(!r.tunnel);
        assert_eq!((r.host.as_str(), r.port, r.path.as_str()), ("Example.com", 8080, "/a/b?c=d"));
        let bare = proxied("GET http://example.com HTTP/1.0\r\n\r\n");
        assert_eq!((bare.port, bare.path.as_str()), (80, "/"));
        let query = proxied("GET http://example.com?x=1 HTTP/1.1\r\n\r\n");
        assert_eq!(query.path, "/?x=1");
    }

    #[test]
    fn a_request_for_this_address_or_nonsense_is_not_proxied() {
        assert_eq!(parse(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"), Parsed::Here);
        assert_eq!(parse(b"GET ftp://example.com/ HTTP/1.1\r\n\r\n"), Parsed::Bad);
        assert_eq!(parse(b"CONNECT bad host:443 HTTP/1.1\r\n\r\n"), Parsed::Bad);
        assert_eq!(parse(b"CONNECT example.com:0 HTTP/1.1\r\n\r\n"), Parsed::Bad);
    }

    #[test]
    fn a_plain_request_is_passed_on_with_its_path_and_closes() {
        let head = b"GET http://example.com/x HTTP/1.1\r\nHost: example.com\r\nProxy-Connection: keep-alive\r\nConnection: keep-alive\r\nAccept: */*\r\n\r\n";
        let r = proxied(std::str::from_utf8(head).unwrap());
        let out = String::from_utf8(rewrite_head(head, &r)).unwrap();
        assert_eq!(out, "GET /x HTTP/1.1\r\nHost: example.com\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    }

    #[test]
    fn the_head_ends_at_the_blank_line_and_the_rest_is_kept() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (mut s, _) = l.accept().unwrap();
        c.write_all(b"CONNECT a.example:443 HTTP/1.1\r\nHost: a\r\n\r\n\x16\x03\x01hello").unwrap();
        let (head, rest) = read_head(&mut s, || false).unwrap();
        assert!(head.ends_with(b"\r\n\r\n"));
        assert_eq!(rest, b"\x16\x03\x01hello");
    }

    /// The whole relay, on this computer: a website, a client through the
    /// relay to it, the bytes and the counts. Direct route, no phone.
    #[test]
    fn a_tunnel_carries_bytes_both_ways_and_counts_them() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut s, _) = site.accept().unwrap();
            let mut buf = [0u8; 5];
            s.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, b"hello");
            s.write_all(b"world!").unwrap();
        });
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(47900, Route::Direct { bind: None, ttl: None }, watch.clone(), rules).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut reply = [0u8; 39];
        c.read_exact(&mut reply).unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 200"));
        c.write_all(b"hello").unwrap();
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        assert_eq!(got, b"world!");
        drop(c);
        let t0 = Instant::now();
        while watch.open_count() > 0 && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
        }
        let t = watch.traffic();
        assert_eq!((t.up, t.down), (5, 6));
        proxy.stop();
    }

    /// The address the connection leaves from and its TTL are set for real:
    /// what USB tethering and the hotspot rest on, here on this computer's own address.
    #[test]
    fn a_direct_connection_leaves_from_the_given_address_with_the_given_ttl() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = site.local_addr().unwrap().port();
        let s = direct("127.0.0.1", port, Some(Ipv4Addr::LOCALHOST), Some(65)).unwrap();
        assert_eq!(s.ttl().unwrap(), 65);
        assert_eq!(s.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        let plain = direct("127.0.0.1", port, None, None).unwrap();
        assert_ne!(plain.ttl().unwrap(), 65, "this computer's own TTL when the phone's is not asked for");
        // An address this computer does not have: said, not hung on.
        let gone = direct("127.0.0.1", port, Some(Ipv4Addr::new(203, 0, 113, 7)), Some(65)).unwrap_err();
        assert!(gone.contains("The phone's network on this computer is gone"), "{gone}");
    }

    /// A website that takes a connection, answers and ends it at once: its
    /// goodbye can be there before the relay has finished connecting. The
    /// relay is connected all the same, and the answer comes through.
    #[test]
    fn a_website_that_answers_and_ends_at_once_is_still_reached() {
        const APPS: usize = 4;
        const EACH: usize = 100;
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..APPS * EACH {
                let Ok((mut s, _)) = site.accept() else { return };
                let _ = s.write_all(b"bye");
            }
        });
        let apps: Vec<_> = (0..APPS)
            .map(|_| {
                thread::spawn(move || -> Result<(), String> {
                    for i in 0..EACH {
                        let mut s = direct("127.0.0.1", port, None, None).map_err(|e| format!("connection {i}: {e}"))?;
                        let mut got = Vec::new();
                        s.read_to_end(&mut got).map_err(|e| format!("connection {i}: {e}"))?;
                        if got != b"bye" {
                            return Err(format!("connection {i}: {:?} came through", String::from_utf8_lossy(&got)));
                        }
                    }
                    Ok(())
                })
            })
            .collect();
        for app in apps {
            app.join().unwrap().unwrap();
        }
    }

    /// The website ends the connection and the app never lets go of its end:
    /// the relay closes the connection after a little while, not never.
    #[test]
    fn a_connection_the_app_never_lets_go_of_is_closed_once_the_website_is_done() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut s, _) = site.accept().unwrap();
            s.write_all(b"bye").unwrap();
        });
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(47920, Route::Direct { bind: None, ttl: None }, watch.clone(), rules).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut got = Vec::new();
        c.read_to_end(&mut got).unwrap();
        assert!(got.ends_with(b"bye"), "{:?} ({:?})", String::from_utf8_lossy(&got), why_it_failed(&watch));
        // The app keeps its end open and says nothing more.
        let t0 = Instant::now();
        while watch.open_count() > 0 && t0.elapsed() < Duration::from_secs(4) {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(watch.open_count(), 0, "closed by the relay, the app's end still open");
        drop(c);
        proxy.stop();
    }

    /// A block made while a connection is open, with neither the app nor the
    /// website letting go of its end: the relay's own threads for the
    /// connection end all the same, and so does the sharing's stop.
    #[test]
    fn a_block_frees_the_connection_even_when_neither_end_lets_go() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        let (kept_tx, kept_rx) = std::sync::mpsc::channel::<TcpStream>();
        thread::spawn(move || {
            let (mut s, _) = site.accept().unwrap();
            s.write_all(b"hi").unwrap();
            // The website keeps its end open too.
            let _ = kept_tx.send(s);
        });
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(47940, Route::Direct { bind: None, ttl: None }, watch.clone(), rules).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut reply = [0u8; 41];
        c.read_exact(&mut reply).unwrap();
        assert!(reply.ends_with(b"hi"), "{:?}", String::from_utf8_lossy(&reply));
        let _site_end = kept_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(proxy.shared.open.load(Ordering::Relaxed), 1);
        assert_eq!(watch.cut(|_| true, "You blocked the test"), 1);
        let t0 = Instant::now();
        while proxy.shared.open.load(Ordering::Relaxed) > 0 && t0.elapsed() < Duration::from_secs(4) {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(proxy.shared.open.load(Ordering::Relaxed), 0, "the relay's threads for the connection have ended");
        drop(c);
        proxy.stop();
    }

    /// A connection that reached the relay just before the sharing stopped,
    /// its request not read yet: not carried, and not left open.
    #[test]
    fn a_connection_that_arrives_as_the_sharing_stops_is_not_carried() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        site.set_nonblocking(true).unwrap();
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(47930, Route::Direct { bind: None, ttl: None }, watch.clone(), rules).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        // Set now: macOS sets nothing any more on a connection that has ended.
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        // Accepted, its thread waiting for the request.
        thread::sleep(Duration::from_millis(150));
        proxy.stop();
        c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut got = Vec::new();
        let _ = c.read_to_end(&mut got);
        assert!(!got.starts_with(b"HTTP/1.1 200"), "no tunnel after the stop: {:?}", String::from_utf8_lossy(&got));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(watch.open_count(), 0, "nothing is left open");
        assert!(
            matches!(site.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
            "the website was never reached"
        );
    }

    /// A connection that reached the relay and has said nothing yet, as a
    /// browser opens ahead of use, and one with half a request: both closed
    /// when the sharing stops, with their threads, not kept for the half
    /// minute a first request is waited for.
    #[test]
    fn a_connection_that_has_said_nothing_is_closed_when_the_sharing_stops() {
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(47960, Route::Direct { bind: None, ttl: None }, watch, rules).unwrap();
        let mut silent = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        let mut half = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        half.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: exa").unwrap();
        let shared = proxy.shared.clone();
        let t0 = Instant::now();
        while shared.open.load(Ordering::Relaxed) < 2 && t0.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shared.open.load(Ordering::Relaxed), 2, "both are with the relay, their requests waited for");
        thread::sleep(Duration::from_millis(150));
        proxy.stop();
        let t0 = Instant::now();
        while shared.open.load(Ordering::Relaxed) > 0 && t0.elapsed() < Duration::from_secs(4) {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(shared.open.load(Ordering::Relaxed), 0, "the relay's threads for the two connections have ended");
        for (name, c) in [("the silent one", &mut silent), ("the one with half a request", &mut half)] {
            c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let closed = match c.read(&mut [0u8; 1]) {
                Ok(0) => true,
                Ok(_) => false,
                Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
            };
            assert!(closed, "{name}: the app's end sees the connection close");
        }
    }

    /// Why the relay says the last connection failed, for a test's own words when it did.
    fn why_it_failed(watch: &Watch) -> Option<String> {
        let app = watch.apps().into_iter().next()?;
        watch.detail(&app.key)?.flows.into_iter().next()?.reason
    }

    /// A website that sends without end, for a write to the app that waits.
    fn a_site_that_sends_for_ever() -> u16 {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            let Ok((mut s, _)) = site.accept() else { return };
            let chunk = [0x55u8; 64 * 1024];
            while s.write_all(&chunk).is_ok() {}
        });
        port
    }

    /// Waits until a count stands still: what is sent piles up before an end
    /// that reads no more, and the relay's write to that end waits.
    fn until_it_stands_still(count: impl Fn() -> u64) -> u64 {
        let (mut last, mut since, t0) = (0, Instant::now(), Instant::now());
        loop {
            let now = count();
            if now != last {
                last = now;
                since = Instant::now();
            }
            if now > 0 && since.elapsed() > Duration::from_millis(600) {
                return now;
            }
            assert!(t0.elapsed() < Duration::from_secs(20), "the count never stood still");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// A tunnel through `proxy` to 127.0.0.1:`site_port`, its "200" read.
    fn a_tunnel(proxy: &Proxy, site_port: u16) -> TcpStream {
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
        let mut reply = [0u8; 39];
        c.read_exact(&mut reply).unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 200"), "{:?}", String::from_utf8_lossy(&reply));
        c
    }

    fn until_none_are_open(shared: &Shared) -> usize {
        let t0 = Instant::now();
        while shared.open.load(Ordering::Relaxed) > 0 && t0.elapsed() < Duration::from_secs(4) {
            thread::sleep(Duration::from_millis(20));
        }
        shared.open.load(Ordering::Relaxed)
    }

    /// An app that has stopped reading what a website keeps sending: the
    /// relay's write to the app waits, for as long as the app likes. A block
    /// ends that wait too.
    #[test]
    fn a_block_frees_a_connection_whose_app_has_stopped_reading() {
        let site_port = a_site_that_sends_for_ever();
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47970, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let c = a_tunnel(&proxy, site_port);
        let piled = until_it_stands_still(|| watch.traffic().down);
        assert_eq!(proxy.shared.open.load(Ordering::Relaxed), 1);
        assert_eq!(watch.cut(|_| true, "You blocked the test"), 1);
        assert_eq!(
            until_none_are_open(&proxy.shared),
            0,
            "the relay's threads for the connection have ended ({piled} bytes had piled up before the app)"
        );
        drop(c);
        proxy.stop();
    }

    /// The same when the sharing stops.
    #[test]
    fn the_stop_frees_a_connection_whose_app_has_stopped_reading() {
        let site_port = a_site_that_sends_for_ever();
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47975, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let c = a_tunnel(&proxy, site_port);
        let piled = until_it_stands_still(|| watch.traffic().down);
        let shared = proxy.shared.clone();
        proxy.stop();
        assert_eq!(
            until_none_are_open(&shared),
            0,
            "the relay's threads for the connection have ended ({piled} bytes had piled up before the app)"
        );
        drop(c);
    }

    /// The other way round: an app that keeps sending to a website that has
    /// stopped reading. The relay's write to the website waits, and a block
    /// ends that wait.
    #[test]
    fn a_block_frees_a_connection_whose_website_has_stopped_reading() {
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        let (kept_tx, kept_rx) = std::sync::mpsc::channel::<TcpStream>();
        thread::spawn(move || {
            // Takes the connection and reads nothing.
            if let Ok((s, _)) = site.accept() {
                let _ = kept_tx.send(s);
            }
        });
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47985, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let c = a_tunnel(&proxy, site_port);
        let _site_end = kept_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let mut sender = c.try_clone().unwrap();
        thread::spawn(move || {
            let chunk = [0x33u8; 64 * 1024];
            while sender.write_all(&chunk).is_ok() {}
        });
        let piled = until_it_stands_still(|| watch.traffic().up);
        assert_eq!(proxy.shared.open.load(Ordering::Relaxed), 1);
        assert_eq!(watch.cut(|_| true, "You blocked the test"), 1);
        assert_eq!(
            until_none_are_open(&proxy.shared),
            0,
            "the relay's threads for the connection have ended ({piled} bytes had piled up before the website)"
        );
        drop(c);
        proxy.stop();
    }

    /// A port on this computer where nobody listens, for a "website" that comes up later.
    fn a_port_nobody_listens_on() -> u16 {
        TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    /// Waits until the relay has begun to open a way out for a connection:
    /// past the block list's check, the website not reached yet.
    fn until_a_connection_is_being_opened(shared: &Shared) {
        let t0 = Instant::now();
        while shared.opening.load(Ordering::SeqCst) == 0 {
            assert!(t0.elapsed() < Duration::from_secs(5), "the relay did not begin to open the connection");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// What a "website" that starts listening on `port` only now gets from
    /// the relay's connection: the bytes, once the relay has closed. Panics
    /// when the relay's connection never comes: the test showed nothing then.
    ///
    /// Nobody listened on the port when the relay began to open its
    /// connection, and Windows tries a refused connection again after half a
    /// second and after a second: so the relay's connection succeeds on one of
    /// those tries, or at once if the relay's thread had not got to its first
    /// try yet. Either way after whatever the test did before calling this.
    fn what_a_late_website_receives(port: u16) -> Vec<u8> {
        let t0 = Instant::now();
        let site = TcpListener::bind(("127.0.0.1", port)).unwrap();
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
        got
    }

    /// A block made while the relay is still opening the connection to the
    /// website (the second audit's finding): the app's end is closed by the
    /// block, and when the website then answers, nothing of the app's request
    /// goes out to it. With real sockets and a real connection that succeeds
    /// only after the block: the website starts listening after it.
    #[cfg(windows)]
    #[test]
    fn a_block_made_while_a_connection_is_being_opened_lets_nothing_through() {
        let site_port = a_port_nobody_listens_on();
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47995, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let mut app = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        app.write_all(
            format!("GET http://127.0.0.1:{site_port}/account?secret=1234 HTTP/1.1\r\nHost: 127.0.0.1:{site_port}\r\n\r\nthe body")
                .as_bytes(),
        )
        .unwrap();
        until_a_connection_is_being_opened(&proxy.shared);
        assert_eq!(watch.cut(|_| true, "You blocked the test"), 1, "the block finds the connection");
        // The website comes up after the block.
        let got = what_a_late_website_receives(site_port);
        assert!(
            got.is_empty(),
            "the website received {} bytes after the block: {:?}",
            got.len(),
            String::from_utf8_lossy(&got)
        );
        assert_eq!(until_none_are_open(&proxy.shared), 0, "the relay's thread for the connection has ended");
        let mut left = Vec::new();
        app.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(matches!(app.read_to_end(&mut left), Ok(0) | Err(_)) && left.is_empty(), "the app got no answer: {:?}", String::from_utf8_lossy(&left));
        let detail = watch.detail(&watch.apps()[0].key).unwrap();
        assert_eq!(detail.flows[0].outcome, super::super::watch::Outcome::Blocked);
        assert_eq!(detail.flows[0].up, 0, "nothing counted as sent");
        proxy.stop();
    }

    /// The same moment for a secure website: the tunnel is never said to be
    /// open, and nothing the app sent ahead of the answer goes out.
    #[cfg(windows)]
    #[test]
    fn a_block_made_while_a_tunnel_is_being_opened_lets_nothing_through() {
        let site_port = a_port_nobody_listens_on();
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47998, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let mut app = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        // The app sends the start of its conversation right behind the request, as some do.
        app.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n\x16\x03\x01hello").as_bytes()).unwrap();
        until_a_connection_is_being_opened(&proxy.shared);
        assert_eq!(watch.cut(|_| true, "You blocked the test"), 1);
        let got = what_a_late_website_receives(site_port);
        assert!(got.is_empty(), "the website received {:?} after the block", String::from_utf8_lossy(&got));
        assert_eq!(until_none_are_open(&proxy.shared), 0);
        let mut left = Vec::new();
        app.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let _ = app.read_to_end(&mut left);
        assert!(!left.starts_with(b"HTTP/1.1 200"), "no tunnel after the block: {:?}", String::from_utf8_lossy(&left));
        proxy.stop();
    }

    /// And the stop of the sharing in that moment: the connection that
    /// succeeds after the stop carries nothing either.
    #[cfg(windows)]
    #[test]
    fn a_stop_while_a_connection_is_being_opened_lets_nothing_through() {
        let site_port = a_port_nobody_listens_on();
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(48001, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let shared = proxy.shared.clone();
        let mut app = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        app.write_all(format!("GET http://127.0.0.1:{site_port}/account?secret=1234 HTTP/1.1\r\nHost: 127.0.0.1:{site_port}\r\n\r\n").as_bytes())
            .unwrap();
        until_a_connection_is_being_opened(&shared);
        proxy.stop();
        let got = what_a_late_website_receives(site_port);
        assert!(got.is_empty(), "the website received {:?} after the stop", String::from_utf8_lossy(&got));
        assert_eq!(until_none_are_open(&shared), 0);
        drop(app);
    }

    /// An app that has said all it had closes its own way, as `nc` does, and
    /// the website answers after that and ends. The answer arrives whole, also
    /// where much of it lies unread as the website's end comes.
    #[test]
    fn an_answer_after_the_app_has_closed_its_own_way_arrives_whole() {
        const ANSWER: usize = 3_000_000;
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            while let Ok((mut s, _)) = site.accept() {
                let _ = s.read_to_end(&mut Vec::new());
                let _ = s.write_all(&vec![7u8; ANSWER]);
            }
        });
        let rules = Arc::new(Rules::load(None));
        let mut proxy = Proxy::start(48050, Route::Direct { bind: None, ttl: None }, Arc::new(Watch::default()), rules).unwrap();
        for _ in 0..10 {
            let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\na question").as_bytes()).unwrap();
            c.shutdown(Shutdown::Write).unwrap();
            let mut got = Vec::new();
            c.read_to_end(&mut got).unwrap();
            assert_eq!(got.len(), "HTTP/1.1 200 Connection established\r\n\r\n".len() + ANSWER);
        }
        proxy.stop();
    }

    /// Bytes that reach the relay at the very moment one of its waits ends
    /// are passed on like any others, whole and in order. The website sends
    /// numbered pieces with pauses around the length of the relay's wait, a
    /// little under to a little over, on many connections at once.
    #[test]
    fn bytes_that_arrive_as_a_wait_ends_are_passed_on_whole() {
        const CONNECTIONS: u32 = 40;
        const PIECES: u32 = 25;
        fn piece(who: u32, i: u32) -> [u8; 16] {
            let mut p = [0u8; 16];
            p[..4].copy_from_slice(&who.to_le_bytes());
            p[4..8].copy_from_slice(&i.to_le_bytes());
            p[8..].copy_from_slice(&((u64::from(who) << 32) | u64::from(i)).wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes());
            p
        }
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let site_port = site.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..CONNECTIONS {
                let Ok((mut s, _)) = site.accept() else { return };
                thread::spawn(move || {
                    // The app says which connection this is.
                    let mut who = [0u8; 4];
                    if s.read_exact(&mut who).is_err() {
                        return;
                    }
                    let who = u32::from_le_bytes(who);
                    for i in 0..PIECES {
                        // From 8 ms under the wait's length to 8 ms over, in steps of a fifth of a millisecond.
                        let around = LOOK.as_micros() as i64 + i64::from((who * 31 + i * 17) % 81) * 200 - 8_000;
                        thread::sleep(Duration::from_micros(around as u64));
                        if s.write_all(&piece(who, i)).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let watch = Arc::new(Watch::default());
        let mut proxy = Proxy::start(47990, Route::Direct { bind: None, ttl: None }, watch.clone(), Arc::new(Rules::load(None))).unwrap();
        let port = proxy.port();
        let apps: Vec<_> = (0..CONNECTIONS)
            .map(|who| {
                thread::spawn(move || -> Result<(), String> {
                    let mut c = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
                    c.write_all(format!("CONNECT 127.0.0.1:{site_port} HTTP/1.1\r\n\r\n").as_bytes()).map_err(|e| e.to_string())?;
                    let mut reply = [0u8; 39];
                    c.read_exact(&mut reply).map_err(|e| e.to_string())?;
                    c.write_all(&who.to_le_bytes()).map_err(|e| e.to_string())?;
                    let mut got = Vec::new();
                    c.read_to_end(&mut got).map_err(|e| e.to_string())?;
                    let want: Vec<u8> = (0..PIECES).flat_map(|i| piece(who, i)).collect();
                    if got == want {
                        return Ok(());
                    }
                    let at = got.iter().zip(&want).position(|(a, b)| a != b).unwrap_or(got.len().min(want.len()));
                    Err(format!("{} bytes came through of {}, the first difference at byte {at} (piece {})", got.len(), want.len(), at / 16))
                })
            })
            .collect();
        for (who, app) in apps.into_iter().enumerate() {
            app.join().unwrap().unwrap_or_else(|why| panic!("connection {who}: {why}"));
        }
        assert_eq!(watch.traffic().down, u64::from(CONNECTIONS * PIECES * 16), "every byte counted once");
        proxy.stop();
    }

    #[test]
    fn a_blocked_website_gets_a_refusal() {
        let watch = Arc::new(Watch::default());
        let rules = Arc::new(Rules::load(None));
        rules
            .add(super::super::rules::NewRule {
                kind: super::super::rules::Kind::Site,
                exe: None,
                app_name: None,
                site: Some("blocked.example".into()),
                subdomains: true,
            })
            .unwrap();
        let mut proxy = Proxy::start(47950, Route::Down("away".into()), watch.clone(), rules).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(b"CONNECT www.blocked.example:443 HTTP/1.1\r\n\r\n").unwrap();
        let mut got = String::new();
        c.read_to_string(&mut got).unwrap();
        assert!(got.starts_with("HTTP/1.1 403"), "{got}");
        let mut c = TcpStream::connect(("127.0.0.1", proxy.port())).unwrap();
        c.write_all(b"CONNECT open.example:443 HTTP/1.1\r\n\r\n").unwrap();
        let mut got = String::new();
        c.read_to_string(&mut got).unwrap();
        assert!(got.starts_with("HTTP/1.1 502"), "the phone is away: {got}");
        proxy.stop();
    }
}
