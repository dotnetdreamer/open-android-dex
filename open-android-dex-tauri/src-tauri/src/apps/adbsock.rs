//! The adb server, asked in its own words.
//!
//! The app server on the phone listens on an abstract socket only adbd may
//! connect to (doc/apps-on-pc.md, "Who gets in"). The way there is the adb
//! server's own protocol — `host:transport:<serial>`, then
//! `localabstract:<name>` — on the connection this process opens to it, so
//! nothing listens on this computer: an `adb forward` would be a loopback port
//! any program here, or any page in any browser, could reach and type into the
//! phone with. Every window opens one; adb carries them side by side over the
//! one USB or Wi-Fi link, so one app's key frame never waits behind another's.
//!
//! The same words bring the phone's half there and start it (host.rs): adb.exe
//! once for each of those steps took longer than the steps.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
#[cfg(windows)]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the server has for an ordinary answer.
const ANSWER: Duration = Duration::from_secs(5);

/// The adb server's port: 5037, unless the environment moved it — the bundled
/// adb honours the same variable.
fn adb_port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(5037)
}

/// Whether an adb server is running at all.
pub fn is_up() -> bool {
    server().is_ok()
}

fn server() -> Result<TcpStream, String> {
    let at = SocketAddr::from(([127, 0, 0, 1], adb_port()));
    // Windows tries a refused port again and again, for two seconds in all. A
    // server on this very computer answers in under a millisecond.
    let s = TcpStream::connect_timeout(&at, Duration::from_secs(1)).map_err(|e| format!("the adb server: {e}"))?;
    let _ = s.set_nodelay(true);
    let _ = s.set_read_timeout(Some(ANSWER));
    Ok(s)
}

/// Puts the adb server before the other programs of a busy computer.
///
/// Each press and each picture goes through it. Our own threads ask to be
/// served first (`urgent` in win/mod.rs); the server ran like any other
/// program, and with every processor busy a word to the phone and back took 2
/// to 130 ms, now and then 470. One priority class higher it takes 1.6 ms, 11
/// at the most, as on an idle computer (doc/phone-screen.md, "A computer at
/// its limit").
///
/// Once for each server, whoever started it. It stays so until it ends: it
/// waits much and does little, so the others lose nothing by it. One that
/// belongs to another user cannot be changed, and all is as it was. A Mac
/// lets only an administrator do this.
#[cfg(windows)]
pub fn serve_first() {
    static DONE: AtomicU32 = AtomicU32::new(0);
    let Ok(s) = server() else { return };
    // The process at the other end of this very connection.
    let pid = s.local_addr().ok().and_then(|us| crate::tether::client_pid(adb_port(), us.port()));
    if let Some(pid) = pid.filter(|&pid| DONE.swap(pid, Ordering::Relaxed) != pid) {
        if raise(pid) {
            log::info!("apps: Windows serves adb before other programs now");
        }
    }
}

#[cfg(not(windows))]
pub fn serve_first() {}

/// The process `pid` one priority class above the usual. Whether that was news to it.
#[cfg(windows)]
fn raise(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetPriorityClass, OpenProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, REALTIME_PRIORITY_CLASS,
    };
    // SAFETY: a handle of our own, closed below.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        // Somebody may have put it higher still.
        let high = [ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS].contains(&GetPriorityClass(process));
        let raised = !high && SetPriorityClass(process, ABOVE_NORMAL_PRIORITY_CLASS) != 0;
        CloseHandle(process);
        raised
    }
}

/// Whether adb has the phone by this serial, ready to be asked something.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn is_there(serial: &str) -> bool {
    server().and_then(|mut s| request(&mut s, &format!("host:transport:{serial}"))).is_ok()
}

/// A service on the phone `serial`: `exec:<command>`, `localabstract:<name>`, `sync:`.
pub fn open(serial: &str, service: &str) -> Result<TcpStream, String> {
    let mut s = server()?;
    request(&mut s, &format!("host:transport:{serial}"))?;
    request(&mut s, service)?;
    let _ = s.set_read_timeout(None);
    Ok(s)
}

/// A stream to `localabstract:<socket>` on `serial` — once there is one, if it is on its way ([`expect`]).
pub fn connect(serial: &str, socket: &str) -> Result<TcpStream, String> {
    wait_for(socket)?;
    open(serial, &format!("localabstract:{socket}"))
}

/// What `command` prints on the phone.
pub fn run(serial: &str, command: &str, limit: Duration) -> Result<String, String> {
    let s = open(serial, &format!("exec:{command}"))?;
    let _ = s.set_read_timeout(Some(limit));
    let mut out = Vec::new();
    s.take(256 * 1024).read_to_end(&mut out).map_err(|e| format!("adb: {e}"))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// `data` as the file `path` on the phone: adb's own sync service.
pub fn push(serial: &str, path: &str, data: &[u8]) -> Result<(), String> {
    let mut s = open(serial, "sync:")?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let mut send = |tag: &[u8; 4], n: u32, rest: &[u8]| -> Result<(), String> {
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
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    send(b"DONE", now, &[])?;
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

fn request(s: &mut TcpStream, what: &str) -> Result<(), String> {
    s.write_all(format!("{:04x}{what}", what.len()).as_bytes())
        .map_err(|e| format!("adb: {e}"))?;
    let mut status = [0u8; 4];
    s.read_exact(&mut status).map_err(|e| format!("adb: {e}"))?;
    if &status == b"OKAY" {
        return Ok(());
    }
    // FAIL, then a hex length and the reason
    let mut len = [0u8; 4];
    let reason = if s.read_exact(&mut len).is_ok() {
        let n = std::str::from_utf8(&len).ok().and_then(|h| usize::from_str_radix(h, 16).ok()).unwrap_or(0);
        let mut msg = vec![0u8; n.min(4096)];
        let _ = s.read_exact(&mut msg);
        String::from_utf8_lossy(&msg).into_owned()
    } else {
        String::from_utf8_lossy(&status).into_owned()
    };
    Err(format!("adb refused {what}: {reason}"))
}

// ── a server on its way ──

/// Sockets nobody listens on yet, and how it went once that is known.
type Coming = (Mutex<HashMap<String, Option<Result<(), String>>>>, Condvar);

fn coming() -> &'static Coming {
    static C: OnceLock<Coming> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// A server for `socket` is being started: from now on [`connect`] waits there
/// until [`arrived`] says how that went. So a window can be made while the
/// phone's half still starts, and the two take as long as the longer of them.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn expect(socket: &str) {
    coming().0.lock().unwrap().insert(socket.to_string(), None);
}

/// The server for `socket` listens now, or never will, and why.
pub fn arrived(socket: &str, how: Result<(), String>) {
    let (all, bell) = coming();
    if let Some(waited) = all.lock().unwrap().get_mut(socket) {
        *waited = Some(how);
        bell.notify_all();
    }
}

/// Longer than any server takes that comes at all (host.rs says so sooner).
const COMES_IN: Duration = Duration::from_secs(20);

fn wait_for(socket: &str) -> Result<(), String> {
    let (all, bell) = coming();
    let until = Instant::now() + COMES_IN;
    let mut all = all.lock().unwrap();
    loop {
        match all.get(socket) {
            // One nobody is starting, or that listens.
            None | Some(Some(Ok(()))) => return Ok(()),
            Some(Some(Err(e))) => return Err(e.clone()),
            Some(None) => {}
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("the phone's app server did not come up".into());
        }
        all = bell.wait_timeout(all, left).unwrap().0;
    }
}

#[cfg(test)]
mod adbsock_tests {
    use super::*;

    #[test]
    fn a_window_waits_for_a_server_on_its_way() {
        assert_eq!(wait_for("nobody-starts-this"), Ok(()), "one that is there is not waited for");
        expect("comes-up");
        let waits = std::thread::spawn(|| {
            let t = Instant::now();
            (wait_for("comes-up"), t.elapsed())
        });
        std::thread::sleep(Duration::from_millis(60));
        arrived("comes-up", Ok(()));
        let (how, after) = waits.join().unwrap();
        assert!(how.is_ok() && after >= Duration::from_millis(40), "{after:?}");
        assert_eq!(wait_for("comes-up"), Ok(()), "and not again");

        expect("never-comes");
        arrived("never-comes", Err("no room on the phone".into()));
        assert_eq!(wait_for("never-comes"), Err("no room on the phone".to_string()));
    }

    #[cfg(windows)]
    #[test]
    fn a_program_goes_up_one_class_and_not_down() {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, HIGH_PRIORITY_CLASS};
        let how = [0, HIGH_PRIORITY_CLASS].map(|class| {
            let mut other = std::process::Command::new("cmd.exe")
                .args(["/c", "pause"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | class)
                .spawn()
                .unwrap();
            let how = (raise(other.id()), raise(other.id()));
            let _ = other.kill();
            let _ = other.wait();
            how
        });
        assert_eq!(how, [(true, false), (false, false)]);
    }
}
