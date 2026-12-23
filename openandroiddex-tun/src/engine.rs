//! The adapter's packets, made into connections again and handed to the relay.
//!
//! Windows sends every program's packets into the adapter, which is the
//! phone's USB tethering, and the phone passes them here (link.rs). A TCP/IP
//! stack in this process (smoltcp) answers them as the far end would, so each
//! program's connection ends here, and for each one a connection is opened to
//! the Internet tab's relay on this computer with the same request a browser
//! makes to a proxy: `CONNECT name:port`. From there on the connection is one
//! of the relay's own: the phone makes it again, the app list shows it, the
//! blocks apply to it.
//!
//! A connection the relay does not take (a blocked website, one the phone
//! could not reach, the relay gone) is closed towards the program at once:
//! the program reads "the other side has closed", not silence.
//!
//! - **A name** asked through the adapter is answered here (dns.rs), and a
//!   connection to the address the name was given goes to the relay under the
//!   name. A connection to any other address goes to the relay under the
//!   address itself
//! - **Which program** a connection belongs to is told to the relay in a line
//!   of the request (`X-Oadx-From`), since the relay sees every one of them
//!   arrive from this process
//! - **UDP** that is not a name question is dropped: the relay carries
//!   connections, not single packets. A program that tries UDP first (QUIC)
//!   goes on with a connection

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures::{Sink, SinkExt, Stream, StreamExt};
use netstack_smoltcp::StackBuilder;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::dns::{self, Names};

/// The line of the request that names the program: its process id.
pub const FROM_HEADER: &str = "X-Oadx-From";

/// The relay is on this computer: a connection to it that takes this long is not coming.
const RELAY_CONNECT: Duration = Duration::from_secs(5);
/// The relay's answer: the phone's own budget for reaching a website, and the way there.
const RELAY_ANSWER: Duration = Duration::from_secs(40);
const MAX_ANSWER_HEAD: usize = 16 * 1024;
/// A name question over a connection is waited for this long, and so is the next one.
const NAME_WAIT: Duration = Duration::from_secs(10);
/// A connection is made, as far as the program is concerned, well within
/// this: the stack answers the program's first packet in a few thousandths
/// of a second ([`end`]).
const MADE: Duration = Duration::from_millis(500);
/// How much of one connection the stack holds each way. A connection has
/// four buffers of this size, so this is a quarter of what one costs.
const WINDOW: u32 = 64 * 1024;

/// What the engine has done so far.
#[derive(Default)]
pub struct Counts {
    /// Connections handed to the relay and carried.
    pub carried: AtomicU64,
    /// Connections the relay did not take (blocked, the website not reached, the relay gone).
    pub refused: AtomicU64,
    /// Name questions answered.
    pub names: AtomicU64,
    /// Packets that are neither a connection nor a name question.
    pub dropped: AtomicU64,
}

pub struct Settings {
    /// The Internet tab's relay on this computer.
    pub relay: SocketAddr,
    /// The largest packet the adapter passes.
    pub mtu: u16,
    pub names: Arc<Names>,
    /// The process a connection belongs to, where the system says: asked with
    /// the address the connection came from, as the engine sees it, and the
    /// address it goes to.
    pub owner: Box<dyn Fn(SocketAddr, SocketAddr) -> Option<u32> + Send + Sync>,
    pub counts: Counts,
}

/// Where the relay is asked to go for a connection to `to`: the name the
/// address was given to, the address itself, or nowhere for an address of
/// the adapter's range that no name has.
fn target(to: SocketAddr, names: &Names) -> Option<String> {
    match to.ip() {
        IpAddr::V4(ip) if dns::in_range(ip) => names.name_at(ip).map(|name| format!("{name}:{}", to.port())),
        IpAddr::V4(ip) => Some(format!("{ip}:{}", to.port())),
        IpAddr::V6(ip) => Some(format!("[{ip}]:{}", to.port())),
    }
}

/// The request the relay is sent for one connection.
pub fn request(target: &str, pid: Option<u32>) -> String {
    let mut head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(pid) = pid {
        head.push_str(&format!("{FROM_HEADER}: {pid}\r\n"));
    }
    head.push_str("\r\n");
    head
}

/// The status of an answer's first line ("HTTP/1.1 200 Connection established" is 200).
fn status(head: &[u8]) -> Option<u16> {
    let line = head.split(|b| *b == b'\r' || *b == b'\n').next()?;
    let text = std::str::from_utf8(line).ok()?;
    let mut parts = text.split(' ');
    if !parts.next()?.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}

/// The relay's answer: its status, and what came behind the blank line already.
async fn answer_head<S: AsyncRead + Unpin>(relay: &mut S) -> std::io::Result<(u16, Vec<u8>)> {
    let mut got = Vec::with_capacity(256);
    let mut buf = [0u8; 1024];
    loop {
        let n = relay.read(&mut buf).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        got.extend_from_slice(&buf[..n]);
        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = got.split_off(end + 4);
            return status(&got).map(|s| (s, rest)).ok_or_else(|| std::io::ErrorKind::InvalidData.into());
        }
        if got.len() > MAX_ANSWER_HEAD {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
    }
}

/// Ends a program's connection that is not carried, so the program reads
/// "the other side has closed".
///
/// Not by letting go of the connection at once. The stack hands a connection
/// over on the program's very first packet and answers that packet a moment
/// later, and a connection closed in between is left open for the program
/// with nobody at the other end: seen for real against a Linux kernel, 72 of
/// 80 such connections stayed open until the program's own time ran out. So
/// the end waits until the program has sent something, which a program does
/// only on a connection that is made, or for a moment, in which the stack has
/// long answered. Then the close is one the stack carries out in full.
async fn end<A>(mut app: A)
where
    A: AsyncRead + AsyncWrite + Unpin,
{
    let mut first = [0u8; 1];
    let _ = tokio::time::timeout(MADE, app.read(&mut first)).await;
    let _ = tokio::time::timeout(MADE, app.shutdown()).await;
}

/// One program's connection, carried through the relay until either end is done.
async fn carry<A>(mut app: A, from: SocketAddr, to: SocketAddr, s: Arc<Settings>)
where
    A: AsyncRead + AsyncWrite + Unpin,
{
    let Some(target) = target(to, &s.names) else {
        s.counts.dropped.fetch_add(1, Ordering::Relaxed);
        log::debug!("adapter: {from} to {to}: no name has this address");
        return end(app).await;
    };
    let pid = (s.owner)(from, to);
    let opened = async {
        let mut relay = tokio::time::timeout(RELAY_CONNECT, TcpStream::connect(s.relay)).await??;
        relay.set_nodelay(true)?;
        relay.write_all(request(&target, pid).as_bytes()).await?;
        let (status, rest) = tokio::time::timeout(RELAY_ANSWER, answer_head(&mut relay)).await??;
        Ok::<_, std::io::Error>((relay, status, rest))
    };
    let (mut relay, rest) = match opened.await {
        Ok((relay, 200, rest)) => (relay, rest),
        Ok((_, status, _)) => {
            s.counts.refused.fetch_add(1, Ordering::Relaxed);
            log::debug!("adapter: {target} for process {pid:?}: the relay answered {status}");
            return end(app).await;
        }
        Err(e) => {
            s.counts.refused.fetch_add(1, Ordering::Relaxed);
            log::debug!("adapter: {target} for process {pid:?}: the relay did not take the connection: {e}");
            return end(app).await;
        }
    };
    s.counts.carried.fetch_add(1, Ordering::Relaxed);
    if !rest.is_empty() && app.write_all(&rest).await.is_err() {
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut app, &mut relay).await;
    let _ = relay.shutdown().await;
    let _ = app.shutdown().await;
}

/// What goes back for one UDP packet from `from` to `to`: the answer to a
/// name question, whatever name server the program sent it to, and nothing
/// for anything else.
fn udp_answer(data: &[u8], from: SocketAddr, to: SocketAddr, s: &Settings) -> Option<Vec<u8>> {
    if to.port() != 53 {
        s.counts.dropped.fetch_add(1, Ordering::Relaxed);
        log::debug!("adapter: UDP from {from} to {to} is not carried");
        return None;
    }
    let answer = dns::answer(data, &s.names)?;
    s.counts.names.fetch_add(1, Ordering::Relaxed);
    Some(answer)
}

/// Name questions over a connection (each with its length in front), for the
/// address programs are told to ask at. A question sent to another name
/// server over a connection goes to that server, through the relay.
async fn names_asked_over_tcp<A>(mut app: A, s: Arc<Settings>)
where
    A: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        let mut len = [0u8; 2];
        match tokio::time::timeout(NAME_WAIT, app.read_exact(&mut len)).await {
            Ok(Ok(_)) => {}
            _ => break,
        }
        let mut message = vec![0u8; u16::from_be_bytes(len) as usize];
        if !matches!(tokio::time::timeout(NAME_WAIT, app.read_exact(&mut message)).await, Ok(Ok(_))) {
            break;
        }
        let Some(answer) = dns::answer(&message, &s.names) else { break };
        s.counts.names.fetch_add(1, Ordering::Relaxed);
        let mut out = (answer.len() as u16).to_be_bytes().to_vec();
        out.extend_from_slice(&answer);
        if app.write_all(&out).await.is_err() {
            break;
        }
    }
    let _ = app.shutdown().await;
}

/// True for a packet that is a connection's or a UDP packet's: the two kinds
/// the engine does something with.
fn is_tcp_or_udp(packet: &[u8]) -> bool {
    const TCP: u8 = 6;
    const UDP: u8 = 17;
    let protocol = match packet.first().map(|b| b >> 4) {
        Some(4) => packet.get(9),
        // IPv6 with nothing between its own header and the TCP or UDP one, as programs send it.
        Some(6) => packet.get(6),
        _ => None,
    };
    matches!(protocol, Some(&TCP) | Some(&UDP))
}

fn gone(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, what.to_string())
}

/// Runs until `stop` says so or the adapter is gone. `device` gives and
/// takes the adapter's packets, one whole packet at a time.
pub async fn run<D>(device: D, settings: Arc<Settings>, mut stop: watch::Receiver<bool>) -> std::io::Result<()>
where
    D: Stream<Item = std::io::Result<Vec<u8>>> + Sink<Vec<u8>, Error = std::io::Error> + Send + Unpin + 'static,
{
    // No answers to a ping: an address that "answers" from this computer says nothing true of the internet.
    let (stack, runner, udp, connections) = StackBuilder::default()
        .enable_tcp(true)
        .enable_udp(true)
        .enable_icmp(false)
        .mtu(settings.mtu as usize)
        .tcp_recv_buffer_size(WINDOW)
        .tcp_send_buffer_size(WINDOW)
        .build()?;
    let (Some(runner), Some(udp), Some(mut connections)) = (runner, udp, connections) else {
        return Err(std::io::Error::other("the network stack came up with parts missing"));
    };
    let (mut to_adapter, mut from_adapter) = device.split();
    let (mut to_stack, mut from_stack) = stack.split();

    let mut work: JoinSet<std::io::Result<()>> = JoinSet::new();
    work.spawn(runner);
    work.spawn(async move {
        while let Some(packet) = from_stack.next().await {
            if let Ok(packet) = packet {
                to_adapter.send(packet).await?;
            }
        }
        Err(gone("the stack has stopped"))
    });
    {
        let s = settings.clone();
        work.spawn(async move {
            while let Some(packet) = from_adapter.next().await {
                let packet = packet?;
                if !is_tcp_or_udp(&packet) {
                    s.counts.dropped.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                // A packet the stack cannot read is the stack's to drop; the stack gone is the end.
                if let Err(e) = to_stack.send(packet).await {
                    if e.kind() == std::io::ErrorKind::BrokenPipe {
                        return Err(e);
                    }
                }
            }
            Err(gone("the adapter is gone"))
        });
    }
    {
        let s = settings.clone();
        work.spawn(async move {
            while let Some((app, from, to)) = connections.next().await {
                let s = s.clone();
                tokio::spawn(async move {
                    if to == SocketAddr::from((dns::NAME_SERVER, 53)) {
                        names_asked_over_tcp(app, s).await;
                    } else {
                        carry(app, from, to, s).await;
                    }
                });
            }
            Err(gone("the stack takes no more connections"))
        });
    }
    {
        let s = settings.clone();
        work.spawn(async move {
            let (mut asked, mut answers) = udp.split();
            while let Some((data, from, to)) = asked.next().await {
                if let Some(answer) = udp_answer(&data, from, to, &s) {
                    // The answer comes from the address the program asked.
                    let _ = answers.send((answer, to, from)).await;
                }
            }
            Err(gone("the stack takes no more packets"))
        });
    }

    loop {
        tokio::select! {
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    return Ok(());
                }
            }
            ended = work.join_next() => {
                return match ended {
                    Some(Ok(Err(e))) => Err(e),
                    Some(Err(e)) => Err(std::io::Error::other(e)),
                    Some(Ok(Ok(()))) | None => Err(gone("the adapter's work has ended")),
                };
            }
        }
    }
}

/// The engine at work on a thread of its own, on the packets of one link to
/// the phone: for a caller with no runtime at hand (the app's Internet tab).
pub struct Carrying {
    stop: watch::Sender<bool>,
    ended: Arc<std::sync::atomic::AtomicBool>,
    settings: Arc<Settings>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Carrying {
    /// Starts carrying. `link` is the connection to the phone's tap, already
    /// past its first line: from here it carries packets ([`crate::link`]).
    pub fn start(link: std::net::TcpStream, settings: Settings) -> std::io::Result<Carrying> {
        link.set_nonblocking(true)?;
        let _ = link.set_nodelay(true);
        let settings = Arc::new(settings);
        let (stop, stopped) = watch::channel(false);
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("net-every").enable_all().build()?;
        let (s, e) = (settings.clone(), ended.clone());
        let thread = std::thread::Builder::new().name("net-every-engine".into()).spawn(move || {
            let result = runtime.block_on(async move {
                let link = TcpStream::from_std(link)?;
                run(crate::link::packets(link), s, stopped).await
            });
            match result {
                Ok(()) => log::info!("adapter: the engine was stopped"),
                Err(why) => log::info!("adapter: the engine has ended: {why}"),
            }
            e.store(true, Ordering::SeqCst);
            // The connections still open go with the runtime, here.
            runtime.shutdown_timeout(Duration::from_millis(300));
        })?;
        Ok(Carrying { stop, ended, settings, thread: Some(thread) })
    }

    /// The engine has ended by itself: the link to the phone is gone.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// Connections carried through the relay so far, and the ones the relay did not take.
    pub fn counts(&self) -> (u64, u64) {
        (self.settings.counts.carried.load(Ordering::Relaxed), self.settings.counts.refused.load(Ordering::Relaxed))
    }

    /// Name questions answered so far.
    pub fn names(&self) -> u64 {
        self.settings.counts.names.load(Ordering::Relaxed)
    }

    /// Stops the engine and waits for its thread, which is a moment's work.
    pub fn stop(&mut self) {
        let _ = self.stop.send(true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Carrying {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use tokio::net::TcpListener;

    fn settings(relay: SocketAddr, pid: Option<u32>) -> Arc<Settings> {
        Arc::new(Settings { relay, mtu: 1500, names: Arc::new(Names::new()), owner: Box::new(move |_, _| pid), counts: Counts::default() })
    }

    /// A relay that answers every request with `answer`, then sends back what the app sends.
    async fn a_relay(answer: &'static str) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        let (heads, seen) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = listener.accept().await {
                let heads = heads.clone();
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let mut buf = [0u8; 512];
                    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                        match c.read(&mut buf).await {
                            Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                            _ => return,
                        }
                    }
                    let _ = heads.send(String::from_utf8_lossy(&got).into_owned());
                    if c.write_all(answer.as_bytes()).await.is_err() {
                        return;
                    }
                    let (mut r, mut w) = c.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        (at, seen)
    }

    const TAKEN: &str = "HTTP/1.1 200 Connection established\r\n\r\n";
    const FROM: SocketAddr = SocketAddr::new(IpAddr::V4(dns::ADAPTER), 50000);

    #[test]
    fn the_request_names_the_website_and_the_program() {
        assert_eq!(request("example.com:443", Some(4242)), "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nX-Oadx-From: 4242\r\n\r\n");
        assert_eq!(request("[2001:db8::1]:80", None), "CONNECT [2001:db8::1]:80 HTTP/1.1\r\nHost: [2001:db8::1]:80\r\n\r\n");
    }

    #[test]
    fn a_connection_goes_to_the_name_its_address_was_given_to_or_to_the_address() {
        let names = Names::new();
        let given = names.address_of("Example.com.");
        assert_eq!(target(SocketAddr::from((given, 443)), &names).as_deref(), Some("example.com:443"));
        assert_eq!(target("93.184.216.34:80".parse().unwrap(), &names).as_deref(), Some("93.184.216.34:80"));
        assert_eq!(target(SocketAddr::from((Ipv6Addr::LOCALHOST, 8080)), &names).as_deref(), Some("[::1]:8080"));
        // An address of the adapter's range that no name was given: nowhere.
        assert_eq!(target(SocketAddr::from((Ipv4Addr::new(198, 19, 7, 7), 443)), &names), None);
    }

    #[test]
    fn the_status_is_read_from_the_first_line() {
        assert_eq!(status(b"HTTP/1.1 200 Connection established\r\n"), Some(200));
        assert_eq!(status(b"HTTP/1.0 403 Forbidden\r\nContent-Type: text/html\r\n"), Some(403));
        assert_eq!(status(b"SSH-2.0-OpenSSH\r\n"), None);
        assert_eq!(status(b"HTTP/1.1\r\n"), None);
        assert_eq!(status(b""), None);
    }

    #[tokio::test]
    async fn a_connection_is_carried_through_the_relay_both_ways() {
        let (relay, mut seen) = a_relay(TAKEN).await;
        let s = settings(relay, Some(77));
        let to = SocketAddr::from((s.names.address_of("example.com"), 443));
        let (mut program, app) = tokio::io::duplex(4096);
        let carrying = tokio::spawn(carry(app, FROM, to, s.clone()));

        program.write_all(b"hello through the phone").await.unwrap();
        let mut back = [0u8; 23];
        program.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"hello through the phone");
        assert_eq!(seen.recv().await.unwrap(), "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nX-Oadx-From: 77\r\n\r\n");

        drop(program);
        carrying.await.unwrap();
        assert_eq!(s.counts.carried.load(Ordering::Relaxed), 1);
        assert_eq!(s.counts.refused.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn what_the_relay_sends_right_behind_its_answer_reaches_the_program() {
        let (relay, _seen) = a_relay("HTTP/1.1 200 Connection established\r\n\r\nSSH-2.0-first-words\r\n").await;
        let s = settings(relay, None);
        let (mut program, app) = tokio::io::duplex(4096);
        tokio::spawn(carry(app, FROM, "192.0.2.7:22".parse().unwrap(), s));
        let mut first = [0u8; 21];
        program.read_exact(&mut first).await.unwrap();
        assert_eq!(&first, b"SSH-2.0-first-words\r\n");
    }

    #[tokio::test]
    async fn a_connection_the_relay_refuses_is_closed_and_counted() {
        let (relay, mut seen) = a_relay("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await;
        let s = settings(relay, Some(5));
        let (mut program, app) = tokio::io::duplex(4096);
        carry(app, FROM, "192.0.2.7:443".parse().unwrap(), s.clone()).await;
        assert!(seen.recv().await.unwrap().starts_with("CONNECT 192.0.2.7:443 "));
        // The program's end sees the connection end, with nothing of the refusal in it.
        let mut rest = Vec::new();
        program.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty(), "{rest:?}");
        assert_eq!((s.counts.carried.load(Ordering::Relaxed), s.counts.refused.load(Ordering::Relaxed)), (0, 1));
    }

    #[tokio::test]
    async fn a_connection_is_closed_when_no_relay_is_there() {
        // A port nobody listens on.
        let gone = { TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap().local_addr().unwrap() };
        let s = settings(gone, None);
        let (mut program, app) = tokio::io::duplex(4096);
        carry(app, FROM, "192.0.2.7:443".parse().unwrap(), s.clone()).await;
        let mut rest = Vec::new();
        program.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
        assert_eq!(s.counts.refused.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn a_connection_to_an_address_no_name_has_goes_nowhere() {
        let (relay, mut seen) = a_relay(TAKEN).await;
        let s = settings(relay, None);
        let (_program, app) = tokio::io::duplex(4096);
        carry(app, FROM, SocketAddr::from((Ipv4Addr::new(198, 19, 9, 9), 443)), s.clone()).await;
        assert!(seen.try_recv().is_err(), "the relay is not asked");
        assert_eq!(s.counts.dropped.load(Ordering::Relaxed), 1);
    }

    fn a_question(name: &str) -> Vec<u8> {
        let mut m = vec![0xab, 0xcd, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.') {
            m.push(label.len() as u8);
            m.extend_from_slice(label.as_bytes());
        }
        m.extend_from_slice(&[0, 0, 1, 0, 1]);
        m
    }

    #[test]
    fn a_name_question_is_answered_whatever_name_server_it_was_sent_to_and_other_udp_is_not() {
        let s = settings("127.0.0.1:9".parse().unwrap(), None);
        let from: SocketAddr = "198.18.0.1:5000".parse().unwrap();
        for (name, to) in [("one.example", "198.18.0.2:53"), ("two.example", "8.8.8.8:53")] {
            let answer = udp_answer(&a_question(name), from, to.parse().unwrap(), &s).unwrap();
            let n = answer.len();
            let given = Ipv4Addr::new(answer[n - 4], answer[n - 3], answer[n - 2], answer[n - 1]);
            assert_eq!(s.names.name_at(given).as_deref(), Some(name));
        }
        assert_eq!(s.counts.names.load(Ordering::Relaxed), 2);
        // Anything else over UDP: nothing back, and counted as dropped.
        assert_eq!(udp_answer(b"a first packet of QUIC, say", from, "8.8.8.8:443".parse().unwrap(), &s), None);
        assert_eq!(s.counts.dropped.load(Ordering::Relaxed), 1);
        // Not a question at all, to a name server's port: nothing back, and no name counted.
        assert_eq!(udp_answer(b"x", from, "8.8.8.8:53".parse().unwrap(), &s), None);
        assert_eq!(s.counts.names.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_packet_is_told_by_its_kind() {
        let mut v4 = [0u8; 20];
        v4[0] = 0x45;
        for (protocol, ours) in [(6u8, true), (17, true), (1, false), (47, false)] {
            v4[9] = protocol;
            assert_eq!(is_tcp_or_udp(&v4), ours, "IPv4 protocol {protocol}");
        }
        let mut v6 = [0u8; 40];
        v6[0] = 0x60;
        for (next, ours) in [(6u8, true), (17, true), (58, false), (0, false)] {
            v6[6] = next;
            assert_eq!(is_tcp_or_udp(&v6), ours, "IPv6 next header {next}");
        }
        assert!(!is_tcp_or_udp(&[]));
        assert!(!is_tcp_or_udp(&[0x45, 0, 0]), "cut short");
        assert!(!is_tcp_or_udp(&[0x15; 20]), "not an IP packet");
    }

    #[tokio::test]
    async fn a_name_question_over_a_connection_is_answered_with_its_length_in_front() {
        let s = settings("127.0.0.1:9".parse().unwrap(), None);
        let (mut program, app) = tokio::io::duplex(4096);
        tokio::spawn(names_asked_over_tcp(app, s.clone()));
        let q = a_question("tcp.example");
        program.write_all(&(q.len() as u16).to_be_bytes()).await.unwrap();
        program.write_all(&q).await.unwrap();
        let mut len = [0u8; 2];
        program.read_exact(&mut len).await.unwrap();
        let mut answer = vec![0u8; u16::from_be_bytes(len) as usize];
        program.read_exact(&mut answer).await.unwrap();
        let n = answer.len();
        let given = Ipv4Addr::new(answer[n - 4], answer[n - 3], answer[n - 2], answer[n - 1]);
        assert_eq!(s.names.name_at(given).as_deref(), Some("tcp.example"));
    }
}
