//! The phone's half of the Internet tab: `NetRelay`, in the window daemon's
//! dex, run by `app_process` as the shell (openandroiddex-wmd/…/NetRelay.java).
//!
//! A connection the relay opens is the phone's own: it leaves over the phone's
//! mobile data or Wi-Fi, through the phone's VPN when one is on, and to the
//! carrier it is the phone's traffic. The computer reaches the relay through
//! the adb server's own protocol (apps/adbsock.rs), so nothing listens on the
//! phone's network, and nothing new on this computer's but the proxy port the
//! system is pointed at (proxy.rs).
//!
//! One relay per sharing session. It ends with the adb shell that started it:
//! [`Relay::stop`] closes that shell's stdin, the cable going ends it too, and
//! nothing is left running on the phone either way.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::adb;
use crate::apps::adbsock;

/// Where the dex runs from on the phone: a name of its own, never the window
/// daemon's or the app windows' (each a running process may hold), replaced by
/// a rename so a relay still running keeps the copy it started with.
pub(super) const PHONE_DEX: &str = "/data/local/tmp/oadx-net.dex";
const MAIN_CLASS: &str = "com.ccrstech.openandroiddex.wmd.NetRelay";
/// Its JVM, cold, on a slow phone: over a second on a Galaxy A13.
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a website gets to answer the phone, the phone's own budget plus the way there.
const OPEN_TIMEOUT: Duration = Duration::from_secs(16);

/// How the phone is online, as the relay reads it with the phone's own APIs.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneNet {
    /// "wifi", "cellular", "ethernet", "bluetooth", "usb", "other" or "none".
    pub transport: String,
    pub vpn: bool,
    /// The phone has checked its connection reaches the internet.
    pub validated: bool,
    pub metered: bool,
    pub carrier: Option<String>,
    /// "5G", "4G", "3G" or "2G", on mobile data.
    pub gen: Option<String>,
    /// 0 to 4 bars, or -1 when the phone did not say.
    pub signal: i32,
    pub battery: Option<u32>,
    pub charging: bool,
    /// Connections the relay has open right now.
    pub open: u32,
}

pub struct Relay {
    pub serial: String,
    socket: String,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    alive: Arc<AtomicBool>,
}

impl Relay {
    /// Puts the relay on `serial` and waits for it to listen.
    pub fn start(app: &tauri::AppHandle, serial: &str) -> Result<Arc<Relay>, String> {
        let t0 = Instant::now();
        push_dex(app, serial)?;
        let socket = format!("openandroiddex-net-{}", random_name());
        let mut cmd = adb::adb_command(app);
        cmd.args([
            "-s",
            serial,
            "shell",
            &format!("CLASSPATH={PHONE_DEX} exec app_process / {MAIN_CLASS} {socket}"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("failed to run adb: {e}"))?;
        adb::end_with_this_app(&child);
        let stdin = child.stdin.take();
        let alive = Arc::new(AtomicBool::new(true));

        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        if let Some(out) = child.stdout.take() {
            let (serial, alive) = (serial.to_string(), alive.clone());
            thread::Builder::new()
                .name("net-relay-out".into())
                .spawn(move || {
                    let mut ready = Some(ready_tx);
                    for line in BufReader::new(out).lines() {
                        let Ok(line) = line else { break };
                        let line = line.trim_end();
                        if line.is_empty() {
                            continue;
                        }
                        log::info!("internet [{serial}] {line}");
                        if line.contains("net ready on") {
                            if let Some(tx) = ready.take() {
                                let _ = tx.send(Ok(()));
                            }
                        } else if line.starts_with("ERROR") {
                            if let Some(tx) = ready.take() {
                                let _ = tx.send(Err(line.trim_start_matches("ERROR:").trim().to_string()));
                            }
                        }
                    }
                    alive.store(false, Ordering::SeqCst);
                    log::info!("internet [{serial}] the phone's relay has ended");
                    if let Some(tx) = ready.take() {
                        let _ = tx.send(Err("the phone's relay ended before the relay was ready".into()));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        if let Some(err) = child.stderr.take() {
            let serial = serial.to_string();
            thread::spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        log::warn!("internet [{serial}] {}", line.trim_end());
                    }
                }
            });
        }
        let started = match ready_rx.recv_timeout(READY_TIMEOUT) {
            Ok(r) => r,
            Err(_) => Err(format!("the phone's relay did not start in {}s", READY_TIMEOUT.as_secs())),
        };
        if let Err(e) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        log::info!("internet: relay up on {serial} in {} ms", t0.elapsed().as_millis());
        Ok(Arc::new(Relay {
            serial: serial.to_string(),
            socket,
            child: Mutex::new(Some(child)),
            stdin: Mutex::new(stdin),
            alive,
        }))
    }

    /// Whether the adb shell the relay runs in is still there.
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    fn connect(&self) -> Result<TcpStream, String> {
        if !self.alive() {
            return Err("the phone's relay has stopped".into());
        }
        adbsock::connect(&self.serial, &self.socket)
    }

    /// A connection to `host:port`, made by the phone: the stream carries the
    /// bytes both ways from here. Also how long the phone took to connect, in ms.
    pub fn open(&self, host: &str, port: u16) -> Result<(TcpStream, u32), String> {
        let mut s = self.connect()?;
        let _ = s.set_read_timeout(Some(OPEN_TIMEOUT));
        s.write_all(format!("C {host} {port}\n").as_bytes())
            .map_err(|e| format!("the phone's relay: {e}"))?;
        let line = read_line(&mut s)?;
        let _ = s.set_read_timeout(None);
        if let Some(ms) = line.strip_prefix("OK") {
            return Ok((s, ms.trim().parse().unwrap_or(0)));
        }
        Err(line.strip_prefix("ER ").unwrap_or(&line).to_string())
    }

    /// How the phone is online right now.
    pub fn status(&self) -> Result<PhoneNet, String> {
        let mut s = self.connect()?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(8)));
        s.write_all(b"S\n").map_err(|e| format!("the phone's relay: {e}"))?;
        let line = read_line(&mut s)?;
        let v: serde_json::Value = serde_json::from_str(&line).map_err(|e| format!("the phone's status: {e}"))?;
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        // What the phone could not read, once a run each: for the log, not the page.
        static SAID: AtomicBool = AtomicBool::new(false);
        let errors: Vec<String> = ["connectivityError", "telephonyError", "batteryError"]
            .iter()
            .filter_map(|k| text(k).map(|e| format!("{k}: {e}")))
            .collect();
        if !errors.is_empty() && !SAID.swap(true, Ordering::SeqCst) {
            log::warn!("internet [{}] the phone's status is partial: {}", self.serial, errors.join("; "));
        }
        Ok(PhoneNet {
            transport: text("transport").unwrap_or_else(|| "other".into()),
            vpn: v["vpn"].as_bool().unwrap_or(false),
            validated: v["validated"].as_bool().unwrap_or(false),
            metered: v["metered"].as_bool().unwrap_or(false),
            carrier: text("carrier"),
            gen: text("gen"),
            signal: v["signal"].as_i64().unwrap_or(-1) as i32,
            battery: v["battery"].as_u64().map(|b| b as u32),
            charging: v["charging"].as_bool().unwrap_or(false),
            open: v["open"].as_u64().unwrap_or(0) as u32,
        })
    }

    /// The speed test's download: the stream carries `bytes` from the test
    /// site, through the phone, once this returns.
    pub fn speed_down(&self, bytes: u64) -> Result<TcpStream, String> {
        let mut s = self.connect()?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
        s.write_all(format!("D {bytes}\n").as_bytes())
            .map_err(|e| format!("the phone's relay: {e}"))?;
        let line = read_line(&mut s)?;
        if line == "OK" {
            return Ok(s);
        }
        Err(line.strip_prefix("ER ").unwrap_or(&line).to_string())
    }

    /// The speed test's upload: write `bytes` to the stream, then read the
    /// phone's answer once the test site has them all ([`finish_upload`]).
    pub fn speed_up(&self, bytes: u64) -> Result<TcpStream, String> {
        let mut s = self.connect()?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
        s.write_all(format!("U {bytes}\n").as_bytes())
            .map_err(|e| format!("the phone's relay: {e}"))?;
        let line = read_line(&mut s)?;
        if line == "GO" {
            let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
            return Ok(s);
        }
        Err(line.strip_prefix("ER ").unwrap_or(&line).to_string())
    }

    /// Ends the relay: its adb shell's stdin closed is its cue, the kill the backstop.
    pub fn stop(&self) {
        self.stdin.lock().unwrap().take();
        if let Some(mut child) = self.child.lock().unwrap().take() {
            // A moment to go by itself, so the phone logs a clean stop.
            let until = Instant::now() + Duration::from_millis(600);
            while Instant::now() < until {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(30));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        self.alive.store(false, Ordering::SeqCst);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The phone's answer to the upload, once the test site has every byte: the time it took.
pub fn finish_upload(s: &mut TcpStream) -> Result<u32, String> {
    let line = read_line(s)?;
    match line.strip_prefix("OK") {
        Some(ms) => Ok(ms.trim().parse().unwrap_or(0)),
        None => Err(line.strip_prefix("ER ").unwrap_or(&line).to_string()),
    }
}

/// One line from the relay, a byte at a time: whatever follows it is the
/// connection's own and must stay in the stream.
fn read_line(s: &mut TcpStream) -> Result<String, String> {
    let mut line = Vec::with_capacity(64);
    let mut b = [0u8; 1];
    loop {
        match s.read(&mut b) {
            Ok(0) => {
                return Err(if line.is_empty() {
                    "the phone's relay closed the connection".into()
                } else {
                    String::from_utf8_lossy(&line).into_owned()
                })
            }
            Ok(_) => {
                if b[0] == b'\n' {
                    break;
                }
                if b[0] != b'\r' {
                    line.push(b[0]);
                }
                if line.len() > 8192 {
                    return Err("the phone's relay sent a line too long".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                return Err("the phone took too long to answer".into())
            }
            Err(e) => return Err(format!("the phone's relay: {e}")),
        }
    }
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// The bundled dex's hash, worked out once a run.
fn bundled_hash(path: &std::path::Path) -> Option<String> {
    static HASH: OnceLock<Option<String>> = OnceLock::new();
    HASH.get_or_init(|| {
        let bytes = std::fs::read(path).ok()?;
        let digest = Sha256::digest(&bytes);
        Some(digest.iter().map(|b| format!("{b:02x}")).collect())
    })
    .clone()
}

/// The dex onto the phone, unless the phone has this very build already.
pub(super) fn push_dex(app: &tauri::AppHandle, serial: &str) -> Result<(), String> {
    let dex = adb::bin_dir(app)?.join("openandroiddex-wmd.dex");
    if !dex.exists() {
        return Err("This build is missing the part of the app that runs on the phone (openandroiddex-wmd.dex).".into());
    }
    if let Some(want) = bundled_hash(&dex) {
        let have = adb::run_adb_quiet(app, &["-s", serial, "shell", &format!("sha256sum {PHONE_DEX} 2>/dev/null")])
            .unwrap_or_default();
        if have.split_whitespace().next() == Some(want.as_str()) {
            return Ok(());
        }
    }
    let tmp = format!("{PHONE_DEX}.new");
    adb::run_adb(app, &["-s", serial, "push", &dex.to_string_lossy(), &tmp])?;
    adb::run_adb(app, &["-s", serial, "shell", &format!("mv -f {tmp} {PHONE_DEX}")])?;
    Ok(())
}

fn random_name() -> String {
    let mut b = [0u8; 8];
    crate::wireless::fill_random(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}
