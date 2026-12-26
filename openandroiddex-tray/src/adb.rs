//! The adb server, asked in its own words.
//!
//! The app starts adb for each thing it asks; this program asks the server
//! that is already running, over the loopback socket adb itself uses. A
//! question is then one small write and one small read, and no program starts:
//! most of what keeps this one light.
//!
//! The words are adb's own (SERVICES.TXT in its sources): a request is four
//! hex digits of length and the text, the answer `OKAY` or `FAIL` with a
//! reason.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub type Res<T> = Result<T, String>;

/// How long the server has for an ordinary answer.
const ANSWER: Duration = Duration::from_secs(10);

/// The adb server's port: 5037, unless the environment moved it, as for adb itself.
pub fn port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5037)
}

/// A connection to the server; an error when none is running.
pub fn connect() -> Res<TcpStream> {
    // Windows tries a refused port three times, for two seconds in all. A
    // server on this very computer answers in under a millisecond.
    connect_in(Duration::from_millis(400))
}

/// The same, with so long for a server that is known to run.
pub fn connect_in(limit: Duration) -> Res<TcpStream> {
    let at = SocketAddr::from(([127, 0, 0, 1], port()));
    let s = TcpStream::connect_timeout(&at, limit).map_err(|e| format!("no adb server: {e}"))?;
    let _ = s.set_nodelay(true);
    let _ = s.set_read_timeout(Some(ANSWER));
    let _ = s.set_write_timeout(Some(ANSWER));
    Ok(s)
}

fn ask(s: &mut TcpStream, what: &str) -> Res<()> {
    s.write_all(format!("{:04x}{what}", what.len()).as_bytes()).map_err(|e| format!("adb: {e}"))?;
    let mut status = [0u8; 4];
    s.read_exact(&mut status).map_err(|e| format!("adb: {e}"))?;
    match &status {
        b"OKAY" => Ok(()),
        b"FAIL" => Err(counted(s).unwrap_or_else(|e| e)),
        other => Err(format!("adb said {}", String::from_utf8_lossy(other))),
    }
}

/// Text after its own length in four hex digits.
fn counted(s: &mut TcpStream) -> Res<String> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len).map_err(|e| format!("adb: {e}"))?;
    let n = std::str::from_utf8(&len).ok().and_then(|h| usize::from_str_radix(h, 16).ok()).ok_or("adb: no length")?;
    let mut text = vec![0u8; n];
    s.read_exact(&mut text).map_err(|e| format!("adb: {e}"))?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// A service on a phone: `exec:…`, `localabstract:…`, `sync:`.
pub fn open(serial: &str, service: &str) -> Res<TcpStream> {
    let mut s = connect()?;
    go_on(&mut s, serial, service)?;
    Ok(s)
}

/// The same with a connection that is there already.
pub fn go_on(s: &mut TcpStream, serial: &str, service: &str) -> Res<()> {
    ask(s, &format!("host:transport:{serial}"))?;
    ask(s, service)
}

/// What a command on the phone prints.
pub fn run(serial: &str, command: &str, limit: Duration) -> Res<String> {
    let s = open(serial, &format!("exec:{command}"))?;
    let _ = s.set_read_timeout(Some(limit));
    let mut out = Vec::new();
    s.take(256 * 1024).read_to_end(&mut out).map_err(|e| format!("adb: {e}"))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// `data` as a file on the phone, its time `time` (seconds): adb's own sync service.
pub fn push(serial: &str, path: &str, data: &[u8], time: u32) -> Res<()> {
    let mut s = open(serial, "sync:")?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let mut send = |tag: &[u8; 4], n: u32, rest: &[u8]| -> Res<()> {
        let mut m = Vec::with_capacity(8 + rest.len());
        m.extend_from_slice(tag);
        m.extend_from_slice(&n.to_le_bytes());
        m.extend_from_slice(rest);
        s.write_all(&m).map_err(|e| format!("adb: {e}"))
    };
    let to = format!("{path},{}", 0o644);
    send(b"SEND", to.len() as u32, to.as_bytes())?;
    for part in data.chunks(64 * 1024) {
        send(b"DATA", part.len() as u32, part)?;
    }
    send(b"DONE", time, &[])?;
    let mut answer = [0u8; 8];
    s.read_exact(&mut answer).map_err(|e| format!("adb: {e}"))?;
    if &answer[..4] == b"OKAY" {
        return Ok(());
    }
    let n = u32::from_le_bytes([answer[4], answer[5], answer[6], answer[7]]).min(4096);
    let mut why = vec![0u8; n as usize];
    let _ = s.read_exact(&mut why);
    Err(format!("the phone did not take {path}: {}", String::from_utf8_lossy(&why)))
}

/// A question whose answer is one text.
fn said(what: &str, limit: Duration) -> Res<String> {
    let mut s = connect()?;
    let _ = s.set_read_timeout(Some(limit));
    ask(&mut s, what)?;
    counted(&mut s)
}

/// Reaches for a phone over Wi-Fi: `192.168.1.20:5555`. The server says "OKAY"
/// also when it could not; the text is the answer (the app has the same trap, wireless.rs).
pub fn connect_wifi(address: &str) -> Res<()> {
    let text = said(&format!("host:connect:{address}"), Duration::from_secs(8))?;
    let low = text.to_lowercase();
    if low.contains("connected to") && !low.contains("cannot") { Ok(()) } else { Err(text) }
}

/// adb takes a phone over Wi-Fi out of its list.
pub fn let_go(address: &str) -> Res<()> {
    said(&format!("host:disconnect:{address}"), Duration::from_secs(3)).map(|_| ())
}

/// Phones that say on the Wi-Fi where they are now: their name there, and their address. The encrypted way comes first.
pub fn announced() -> Vec<(String, String)> {
    announcements(&said("host:mdns:services", Duration::from_secs(3)).unwrap_or_default())
}

/// `adb-R5CT-xyz\t_adb-tls-connect._tcp\t192.168.1.20:37015`. One that waits
/// for a pairing code is of no use here.
fn announcements(text: &str) -> Vec<(String, String)> {
    let mut all: Vec<(bool, String, String)> = text
        .lines()
        .filter_map(|l| {
            let mut c = l.split('\t').map(str::trim).filter(|c| !c.is_empty());
            let (name, service, at) = (c.next()?, c.next()?, c.next()?);
            let connect = service.contains("_adb._tcp") || service.contains("_adb-tls-connect");
            (connect && at.contains(':')).then(|| (service.contains("_adb._tcp"), name.to_string(), at.to_string()))
        })
        .collect();
    all.sort_by_key(|a| a.0);
    all.into_iter().map(|(_, name, at)| (name, at)).collect()
}

// ── the phones ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Waiting for "Allow USB debugging" on its screen.
    Unauthorized,
    /// adb has it in its list, and gets no answer from it any more.
    Offline,
    /// Listed and of no use now: starting up, in recovery.
    Away,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: State,
    /// The phone's model as adb lists it, "SM A135F": a name until its own is known.
    pub model: String,
}

impl Device {
    pub fn by_wifi(&self) -> bool {
        by_wifi(&self.serial)
    }
}

/// By its address or its service name, as the app tells the two apart (adb.rs).
pub fn by_wifi(serial: &str) -> bool {
    serial.contains(':') || serial.contains("adb-tls-connect")
}

/// What adb can say a device is, as one word after its serial.
const STATES: [&str; 13] = [
    "device", "offline", "unauthorized", "authorizing", "connecting", "recovery", "rescue", "sideload", "bootloader", "host", "detached",
    "unknown", "no",
];

/// adb's list (`devices-l`): a serial, a state, then `key:value` words. A
/// phone found over Wi-Fi may have a space in its serial, so the state is the
/// first word that is one.
pub fn devices(text: &str) -> Vec<Device> {
    text.lines()
        .filter_map(|line| {
            let mut at = 0;
            let (serial, state, rest) = line.split(' ').find_map(|word| {
                let start = at;
                at += word.len() + 1;
                let is_state = start > 0 && STATES.contains(&word);
                is_state.then(|| (line[..start].trim(), word, line.get(at..).unwrap_or("")))
            })?;
            if serial.is_empty() {
                return None;
            }
            let model = rest.split(' ').find_map(|w| w.strip_prefix("model:")).unwrap_or("").replace('_', " ");
            let state = match state {
                "device" => State::Ready,
                "unauthorized" | "authorizing" => State::Unauthorized,
                "offline" => State::Offline,
                _ => State::Away,
            };
            Some(Device { serial: serial.to_string(), state, model })
        })
        .collect()
}

/// The server's list of phones, and then the list again each time it changes:
/// a read that waits, so watching the cable costs nothing.
pub struct Track(TcpStream);

impl Track {
    pub fn start() -> Res<Track> {
        let mut s = connect()?;
        ask(&mut s, "host:track-devices-l")?;
        let _ = s.set_read_timeout(None);
        Ok(Track(s))
    }

    /// The next list. An error is the server ending, or [`Track::stopper`].
    pub fn next(&mut self) -> Res<Vec<Device>> {
        Ok(only_wanted(devices(&counted(&mut self.0)?)))
    }

    /// Shutting this down ends a [`Track::next`] that waits.
    pub fn stopper(&self) -> Option<TcpStream> {
        self.0.try_clone().ok()
    }
}

/// `OADX_ONLY_PHONES`, for running beside other people's phones: the serials
/// that exist for this run. The app has the same rule (adb.rs, `serial_listed`).
fn only_wanted(mut all: Vec<Device>) -> Vec<Device> {
    if let Ok(only) = std::env::var("OADX_ONLY_PHONES") {
        let only: Vec<&str> = only.split([',', ' ', ';']).filter(|s| !s.is_empty()).collect();
        if !only.is_empty() {
            all.retain(|d| listed(&only, &d.serial));
        }
    }
    all
}

/// Whether this run may reach for a phone that is not in adb's list yet.
pub fn allowed(serial: &str) -> bool {
    match std::env::var("OADX_ONLY_PHONES") {
        Ok(only) if !only.trim().is_empty() => listed(&only.split([',', ' ', ';']).filter(|s| !s.is_empty()).collect::<Vec<_>>(), serial),
        _ => true,
    }
}

/// By its serial, or by the serial inside a wireless name: `adb-<serial>-<id>`.
fn listed(only: &[&str], serial: &str) -> bool {
    only.iter().any(|p| {
        serial == *p || serial.strip_prefix("adb-").and_then(|r| r.strip_prefix(p)).is_some_and(|r| r.starts_with('-'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_as_adb_prints_it() {
        let text = "R5CT10TRY01            device usb:1-2 product:a13nsxx model:SM_A135F device:a13 transport_id:3\n\
                    192.168.1.22:5555      offline transport_id:9\n\
                    adb-R5CT-ab12 (2)._adb-tls-connect._tcp device product:e3q model:SM_S938B device:e3q transport_id:4\n\
                    0123456789ABCDEF       unauthorized usb:1-4 transport_id:5\n";
        let d = devices(text);
        assert_eq!(d.len(), 4);
        assert_eq!((d[0].serial.as_str(), d[0].state, d[0].model.as_str()), ("R5CT10TRY01", State::Ready, "SM A135F"));
        assert!(!d[0].by_wifi());
        assert_eq!((d[1].serial.as_str(), d[1].state), ("192.168.1.22:5555", State::Offline));
        assert!(d[1].by_wifi());
        assert_eq!(d[2].serial, "adb-R5CT-ab12 (2)._adb-tls-connect._tcp", "a serial with a space in it is whole");
        assert_eq!((d[2].state, d[2].by_wifi()), (State::Ready, true));
        assert_eq!((d[3].state, d[3].model.as_str()), (State::Unauthorized, ""));
        assert!(devices("").is_empty());
        assert!(devices("nonsense\n\n").is_empty());
    }

    #[test]
    fn who_is_on_the_wifi() {
        let text = "adb-R5CT10TRY01-ab12\t_adb-tls-connect._tcp\t192.168.1.20:37015\n\
                    adb-R5CT10TRY01-ab12\t_adb-tls-pairing._tcp\t192.168.1.20:41001\n\
                    adb-0123 (2)\t_adb._tcp.\t192.168.1.21:5555\nnonsense\n";
        assert_eq!(
            announcements(text),
            [("adb-R5CT10TRY01-ab12".into(), "192.168.1.20:37015".into()), ("adb-0123 (2)".into(), "192.168.1.21:5555".into())]
        );
    }

    #[test]
    fn only_the_phones_named() {
        assert!(listed(&["R5CT"], "R5CT"));
        assert!(listed(&["R5CT"], "adb-R5CT-xyz._adb-tls-connect._tcp"));
        assert!(!listed(&["R5CT"], "R5CT10"));
        assert!(!listed(&["R5CT"], "adb-R5CT10-xyz._adb-tls-connect._tcp"));
        assert!(!listed(&[], "R5CT"));
    }
}
