use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

/// Root of our bundled `resources/` tree.
/// Configured in tauri.conf.json under bundle.resources, so the relative
/// paths below are preserved inside the resource dir in both dev and
/// bundled builds.
pub fn resources_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .resource_dir()
        .map_err(|e| format!("cannot resolve resource dir: {e}"))?;
    // Tests run from a folder inside the one the app is built into.
    #[cfg(test)]
    let dir = dir.parent().map_or_else(|| dir.clone(), std::path::Path::to_path_buf);
    Ok(plain_path(dir).join("resources"))
}

/// Directory holding the bundled adb / scrcpy binaries.
pub fn bin_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(resources_dir(app)?.join("bin"))
}

/// Whoever runs the adb that came with it: the app, and the small program that
/// shows a phone's own screen (apps/screen), which has no `AppHandle`.
pub trait HasAdb: Clone + Send + 'static {
    /// The folder adb lies in, and the phone's half of the app beside it.
    fn adb_folder(&self) -> Result<PathBuf, String>;
}

impl HasAdb for tauri::AppHandle {
    fn adb_folder(&self) -> Result<PathBuf, String> {
        bin_dir(self)
    }
}

/// Drop Windows' `\\?\` verbatim prefix.
///
/// `resource_dir()` canonicalises, which on Windows hands back a verbatim
/// path. We can spawn those ourselves — Rust names the executable explicitly —
/// but we also hand these paths to *other* programs, and a verbatim path is
/// not universally accepted: `CreateProcess` in particular does not apply its
/// usual path resolution to one. Keeping the prefix only bought MAX_PATH
/// headroom that a `resources\bin` directory never needs.
fn plain_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(rest) = path.to_string_lossy().strip_prefix(r"\\?\") {
            // \\?\UNC\server\share is a different beast — leave it alone
            if !rest.starts_with("UNC\\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

/// The bundled name of a helper executable on this platform.
///
/// `EXE_SUFFIX` is `.exe` on Windows and empty everywhere else, which is
/// exactly the difference between the two scrcpy releases we bundle: the
/// Windows zip ships `adb.exe`/`scrcpy.exe`, the macOS tarball ships plain
/// `adb`/`scrcpy`.
pub fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}

/// Keep a spawned console program from flashing a window.
///
/// Windows-only in effect: `adb` and `scrcpy` are console subsystem programs,
/// so without this every invocation blinks a black box on screen — and the
/// device poll runs one every 2.5 seconds forever. There is no equivalent to
/// suppress on macOS, where a spawned process gets no terminal of its own.
pub fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Tie a long-lived child — a session's scrcpy, its device-log `adb logcat` —
/// to this app, so it ends when the app ends however it ends: a crash, Task
/// Manager, Stop-Process, `tauri dev` rebuilding, and not only through the
/// Exit path. Left untied, a killed app's desktop stayed up with nothing behind
/// it — no window management, nothing to put the phone back — and its logcat
/// ran on for good (seen on the Galaxy A13).
///
/// Windows: one job for all of them, killed as its last handle closes, which
/// is this process ending. Breakaway is silent, so it holds only what is put in
/// it and none of what those start: one of those can be the adb SERVER, the
/// user's other tools' as much as ours. The phone keeps its desktop set up for
/// the next start to resume, as after any restart of this app. macOS and Linux
/// have no such tie between processes; there, the next start's sweep of the
/// phone ends an orphaned desktop (scrcpy's sweep_orphan_servers).
pub fn end_with_this_app(child: &std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        };
        // The handle as a number: a raw pointer cannot live in a static. Never
        // closed — the system closes it as this process ends, and that is the
        // moment the job exists for.
        static JOB: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
        let job = *JOB.get_or_init(|| {
            // SAFETY: no attributes and no name; the limits struct is ours and
            // its size is passed with it.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    log::warn!("no job to tie children to: {}", std::io::Error::last_os_error());
                    return 0;
                }
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags =
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
                if SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &limits as *const _ as *const std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    log::warn!("no job to tie children to: {}", std::io::Error::last_os_error());
                    CloseHandle(job);
                    return 0;
                }
                job as isize
            }
        });
        if job == 0 {
            return;
        }
        // SAFETY: the job above, and the handle of a child we own and that is
        // still running or waiting to be reaped.
        if unsafe { AssignProcessToJobObject(job as HANDLE, child.as_raw_handle() as HANDLE) } == 0 {
            log::warn!(
                "pid {} will outlive this app if it is killed: {}",
                child.id(),
                std::io::Error::last_os_error()
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = child;
    }
}

/// Say so, loudly, if a binary we are about to spawn has lost its executable
/// bit. Only macOS/Linux have one to lose.
///
/// **Reports, never repairs.** The obvious version of this function called
/// `chmod` — and on macOS that hung the app on launch, every time. The binaries
/// live inside the `.app`, and a process that modifies its own bundle while
/// Gatekeeper is still assessing that bundle blocks in `chmod(2)` and does not
/// come back; because this runs from `setup()`, the window never appeared at
/// all. A repair that can deadlock the app is worse than the problem it fixes.
///
/// It does not need to repair anything either. The bit is set in CI right after
/// the scrcpy tarball is unpacked, asserted there by the "Verify bundled
/// binaries" step, preserved by the Tauri bundler's copy and by the `.dmg`
/// (a filesystem image). What actually strips it is `actions/upload-artifact`,
/// which is exactly why the workflow never routes these two through one.
///
/// So this exists for the case none of that covers — someone unpacking a build
/// by hand — where a line in the log naming the file is the whole point:
/// otherwise the first adb call fails with a permission error that names no
/// cause.
#[cfg(unix)]
pub fn warn_if_not_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return; // absent is a different report — see `log_startup`
    };
    // Owner execute is the only bit that decides whether WE can spawn it.
    if meta.permissions().mode() & 0o100 != 0 {
        return;
    }
    log::error!(
        "{} is not executable ({:o}) — nothing can spawn it. Restore it with: chmod +x '{}'",
        path.display(),
        meta.permissions().mode() & 0o777,
        path.display()
    );
}

#[cfg(not(unix))]
pub fn warn_if_not_executable(_path: &std::path::Path) {}

/// A `Command` for the bundled adb (PATH fallback on dev machines), with
/// the console window suppressed.
pub fn adb_command(app: &impl HasAdb) -> Command {
    let bundled = app.adb_folder().map(|d| d.join(exe_name("adb")));
    let mut cmd = match bundled {
        Ok(p) if p.exists() => Command::new(p),
        _ => Command::new(exe_name("adb")),
    };
    // Drop the caller's mDNS overrides. `ADB_MDNS_OPENSCREEN=0` forces the old
    // Bonjour backend, which on a Windows box without Apple's Bonjour installed
    // means no discovery at all — and the variable is left set on developer
    // machines from years ago, when it was the flag that turned the *modern*
    // backend on. Wireless pairing depends on discovery working, so the
    // environment we inherited does not get a say in it.
    cmd.env_remove("ADB_MDNS_OPENSCREEN");
    cmd.env_remove("ADB_MDNS");
    hide_console(&mut cmd);
    cmd
}

/// Ceiling for an ordinary adb call. Nothing here is meant to take seconds:
/// a `settings put` is milliseconds once the phone answers. The timeout exists
/// for the case where the phone stops answering at all — an adb that hangs
/// used to hang the launch with it, silently and forever.
/// How many times a SYSTEM_ALERT_WINDOW grant is re-applied before giving up.
///
/// One is enough on a stock phone. The rest are for skins that undo it behind us.
const OVERLAY_GRANT_TRIES: u32 = 4;

const ADB_TIMEOUT: Duration = Duration::from_secs(25);
/// `adb install` really can take a minute on a slow phone.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(240);
/// Longer than this and the log says so, even for calls that succeed.
const SLOW_CALL: Duration = Duration::from_millis(1500);

pub fn run_adb(app: &impl HasAdb, args: &[&str]) -> Result<String, String> {
    run_adb_full(app, args, ADB_TIMEOUT, true)
}

/// Like [`run_adb`], but only writes to the log when the call fails or drags.
/// For the device poll, which runs every 2.5s forever and would otherwise be
/// the only thing in the file.
pub fn run_adb_quiet(app: &impl HasAdb, args: &[&str]) -> Result<String, String> {
    run_adb_full(app, args, ADB_TIMEOUT, false)
}

pub fn run_adb_timeout(
    app: &impl HasAdb,
    args: &[&str],
    timeout: Duration,
) -> Result<String, String> {
    run_adb_full(app, args, timeout, true)
}

/// Both at once: for a question asked of the phone every few seconds, which
/// must neither fill the log nor wait long for a phone that does not answer.
pub fn run_adb_quiet_timeout(app: &impl HasAdb, args: &[&str], timeout: Duration) -> Result<String, String> {
    run_adb_full(app, args, timeout, false)
}

fn read_pipe<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    })
}

/// Long outputs (a dumpsys, a package list) belong in the log, but not at
/// full length on every line.
fn trunc(text: &str) -> String {
    const MAX: usize = 1200;
    let text = text.trim();
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX).collect();
    format!("{head}… (+{} chars)", text.chars().count() - MAX)
}

/// One adb invocation, traced and bounded.
///
/// The pipes are drained on their own threads rather than by `output()`,
/// because the process has to stay killable: `output()` waits forever, and a
/// phone that has stopped talking to adb is exactly when we most need to give
/// up and say so.
fn run_adb_full(
    app: &impl HasAdb,
    args: &[&str],
    timeout: Duration,
    verbose: bool,
) -> Result<String, String> {
    let mut cmd = adb_command(app);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let label = format!("adb {}", args.join(" "));
    if verbose {
        log::debug!("→ {}", trunc(&label));
    }
    let started = Instant::now();
    let mut child = cmd.spawn().map_err(|e| {
        log::error!("cannot spawn adb ({}): {e}", trunc(&label));
        format!("failed to run adb: {e}")
    })?;
    let out_reader = read_pipe(child.stdout.take());
    let err_reader = read_pipe(child.stderr.take());

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(e) => {
                log::error!("adb wait failed ({}): {e}", trunc(&label));
                break None;
            }
        }
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(10));
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    let stdout = stdout.trim().to_string();
    let stderr = stderr.trim().to_string();
    let ms = started.elapsed().as_millis();

    let Some(status) = status else {
        log::error!(
            "✗ {} — no answer after {}s, adb killed",
            trunc(&label),
            timeout.as_secs()
        );
        return Err(format!(
            "adb stopped responding after {}s: {label}",
            timeout.as_secs()
        ));
    };

    if status.success() {
        let text = if stdout.is_empty() { stderr } else { stdout };
        if verbose {
            log::debug!("← {ms}ms {}", one_line(&label, &text));
        } else if started.elapsed() > SLOW_CALL {
            log::debug!("← {ms}ms (slow) {}", one_line(&label, &text));
        }
        Ok(text)
    } else {
        let err = if stderr.is_empty() { stdout } else { stderr };
        log::warn!("✗ {} — {status} after {ms}ms: {}", trunc(&label), trunc(&err));
        Err(err)
    }
}

/// `adb …` plus its output, folded onto one log line when it is short enough
/// to fit and indented under it when it is not.
fn one_line(label: &str, text: &str) -> String {
    let label = trunc(label);
    if text.is_empty() {
        label
    } else if !text.contains('\n') {
        format!("{label} → {}", trunc(text))
    } else {
        format!("{label} →\n{}", trunc(text))
    }
}

// Every command below is `(async)`: Tauri runs a plain `fn` command on the
// main thread, so a single slow adb call — an install, a phone that stopped
// answering — froze the whole app, including the launch it was in the middle
// of. Off the main thread they merely take as long as they take.

#[tauri::command(async)]
pub fn adb_version(app: tauri::AppHandle) -> Result<String, String> {
    run_adb(&app, &["version"])
}

#[tauri::command(async)]
pub fn adb_devices(app: tauri::AppHandle) -> Result<String, String> {
    run_adb(&app, &["devices", "-l"])
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub serial: String,
    /// "device" | "unauthorized" | "offline" | ...
    pub state: String,
    pub model: String,
    pub product: String,
    /// "usb" | "wifi"
    pub connection: String,
    pub brand: Option<String>,
    pub android_version: Option<String>,
    /// `ro.serialno` — stable across USB and Wi-Fi, unlike [`Self::serial`].
    pub hardware_serial: Option<String>,
    /// What the phone's owner calls it: "Galaxy S25 Ultra" where the model is
    /// "SM-S938B". See [`device_name`].
    pub name: Option<String>,
}

/// The phone's Device name, from its About screen: "Galaxy S25 Ultra", or
/// whatever its owner renamed it to. The model string adb reports is a part
/// number on most phones ("SM-S938B"), and the app's first words to someone
/// who has just plugged in should be the name they know the phone by.
///
/// It lives in `settings`, not in a property, and `settings` starts a process
/// on the phone — so it is read once per phone per run, not on every 2.5s
/// poll. `key` is the phone's `ro.serialno` and model, so the phone keeps its
/// name moving between the cable and Wi-Fi, and two cheap phones that share a
/// placeholder serial ("0123456789ABCDEF") do not share a name unless they are
/// also the same model. A phone with no name says "null", which is remembered;
/// a read that fails is tried again, but not before a minute has passed — a
/// phone whose `settings` keeps failing would otherwise cost every poll up to
/// three seconds and a line in the log.
fn device_name(app: &tauri::AppHandle, serial: &str, key: &str) -> Option<String> {
    static KNOWN: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Option<String>>>> = std::sync::OnceLock::new();
    static FAILED: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Instant>>> = std::sync::OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    let failed = FAILED.get_or_init(Default::default);
    if let Some(name) = known.lock().unwrap().get(key) {
        return name.clone();
    }
    if failed.lock().unwrap().get(key).is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    let Ok(out) = run_adb_full(
        app,
        &["-s", serial, "shell", "settings get global device_name"],
        Duration::from_secs(3),
        false,
    ) else {
        failed.lock().unwrap().insert(key.to_string(), Instant::now());
        return None;
    };
    let name = clean_device_name(&out);
    known.lock().unwrap().insert(key.to_string(), name.clone());
    name
}

/// What a phone tells the device poll about itself.
#[derive(Clone)]
struct PhoneProps {
    brand: Option<String>,
    android_version: Option<String>,
    /// ro.serialno rather than the adb serial: it is the same string whichever
    /// way the phone is attached, so it is what tells the UI that the device on
    /// the cable and the device on Wi-Fi are one phone.
    hardware_serial: Option<String>,
}

/// Each phone's [`PhoneProps`], by adb serial, for as long as adb keeps the
/// phone: none of it changes while it stays connected. Asked on every 2.5s
/// poll, one phone after another, a single phone slow to answer stalled the
/// list for all of them — a Redmi 9A on Wi-Fi made polls of up to 21s, with
/// the phone on the cable waiting behind it.
fn props_cache() -> &'static std::sync::Mutex<HashMap<String, PhoneProps>> {
    static PROPS: std::sync::OnceLock<std::sync::Mutex<HashMap<String, PhoneProps>>> = std::sync::OnceLock::new();
    PROPS.get_or_init(Default::default)
}

/// How long the poll waits for one phone's properties. A phone slower than
/// this is listed without them and asked again on the next poll — not after
/// adb's own 25s, which is what a phone that had stopped answering cost.
const PROPS_TIMEOUT: Duration = Duration::from_secs(4);

fn phone_props(app: &tauri::AppHandle, serial: &str) -> Option<PhoneProps> {
    if let Some(p) = props_cache().lock().unwrap().get(serial) {
        return Some(p.clone());
    }
    let out = run_adb_full(
        app,
        &[
            "-s",
            serial,
            "shell",
            "getprop ro.product.brand; getprop ro.build.version.release; getprop ro.serialno",
        ],
        PROPS_TIMEOUT,
        false,
    )
    .ok()?;
    let mut lines = out.lines().map(|l| l.trim().to_string());
    let props = PhoneProps {
        brand: lines.next().filter(|s| !s.is_empty()),
        android_version: lines.next().filter(|s| !s.is_empty()),
        hardware_serial: lines.next().filter(|s| !s.is_empty()),
    };
    // Every phone has a version: without one, the answer was not the phone's
    // properties, and the next poll asks again.
    if props.android_version.is_some() {
        props_cache().lock().unwrap().insert(serial.to_string(), props.clone());
    }
    Some(props)
}

/// `settings get` prints "null" for a name that was never set.
pub(crate) fn clean_device_name(out: &str) -> Option<String> {
    let name = out.trim();
    (!name.is_empty() && name != "null" && name.chars().count() <= 64 && !name.contains('\n')).then(|| name.to_string())
}

/// What the last poll saw, so the log records phones appearing, going
/// unauthorized and disappearing — and nothing in between. The poll itself
/// runs every 2.5s for as long as the app is open.
static LAST_SEEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Every state `adb devices` reports, and the first word of "no permissions".
const ADB_STATES: [&str; 13] = [
    "device", "offline", "unauthorized", "authorizing", "connecting", "recovery", "rescue",
    "sideload", "bootloader", "host", "detached", "unknown", "no",
];

/// One line of `adb devices -l`, split into the serial and the rest — state
/// first.
///
/// The serial is not one token. A phone on wireless debugging is named after
/// its mDNS service, and mDNS hands a name that is already taken back with a
/// " (2)" on the end — Android announcing the service again after wireless
/// debugging restarts is enough — so adb lists
/// `adb-R5CT30…-vWgJpq (2)._adb-tls-connect._tcp device product:…`, with a
/// space inside the serial and a single one after it. Cut at the first space,
/// the phone became `adb-R5CT30…-vWgJpq` in the state "(2)._adb-tls-connect._tcp",
/// never "device", and the app sat at "No device detected" with it attached.
/// So the serial runs up to the first word that is a state.
fn split_device_line(line: &str) -> (&str, &str) {
    let mut from = 0;
    let mut first = true;
    for token in line.split_whitespace() {
        let Some(at) = line[from..].find(token).map(|i| from + i) else { break };
        if !first && ADB_STATES.contains(&token) {
            return (line[..at].trim_end(), &line[at..]);
        }
        first = false;
        from = at + token.len();
    }
    // Nothing that reads as a state: what this parser always did.
    let serial = line.split_whitespace().next().unwrap_or("");
    (serial, line[serial.len()..].trim_start())
}

// ── The phones this run may use ───────────────────────────────────────────

/// `OADX_ONLY_PHONES`: the phones a test run may use, and no others.
///
/// Starting this app does things to every phone adb has. It switches the
/// child-process limit off, pushes the apps' helper and starts its server,
/// listens for notifications, can open a desktop on the first ready phone, and
/// calls remembered Wi-Fi phones back. On a computer where other people's test
/// phones are plugged in too, a test of one phone did all of that to theirs
/// (2026-11-19).
///
/// With this set, every other phone is left out of the device list, where all
/// of that starts, and is not called back over Wi-Fi. A postmarketOS phone is
/// left alone unless `pmos` is in the list. Each entry is a phone as
/// `adb devices` names it (a USB serial, an `address:port`) or its
/// `ro.serialno`, which is also how its wireless debugging name begins
/// (`adb-<ro.serialno>-…`). Commas or spaces between them. Unset or blank,
/// every phone is used, as always.
fn only_phones() -> Option<&'static [String]> {
    static ONLY: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    ONLY.get_or_init(|| {
        let list = parse_only_phones(&std::env::var("OADX_ONLY_PHONES").unwrap_or_default());
        if !list.is_empty() {
            log::info!("phones: only {} this run (OADX_ONLY_PHONES), every other phone is left alone", list.join(", "));
        }
        (!list.is_empty()).then_some(list)
    })
    .as_deref()
}

fn parse_only_phones(value: &str) -> Vec<String> {
    value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether the phone adb lists as `serial` is one of `only`: named as adb
/// names it, or by the `ro.serialno` its wireless debugging name starts with
/// (`adb-<ro.serialno>-<suffix>._adb-tls-connect._tcp`, " (2)" and all).
fn serial_listed(only: &[String], serial: &str) -> bool {
    only.iter().any(|p| {
        serial == p
            || serial
                .strip_prefix("adb-")
                .and_then(|rest| rest.strip_prefix(p.as_str()))
                .is_some_and(|rest| rest.starts_with('-'))
    })
}

/// Whether a remembered Wi-Fi phone is one of `only`: by its `ro.serialno`, or
/// by the address it was saved under.
fn remembered_listed(only: &[String], hardware_serial: Option<&str>, address: &str) -> bool {
    only.iter().any(|p| hardware_serial == Some(p.as_str()) || p == address)
}

/// Whether this run may use the phone adb lists as `serial` ([`only_phones`]).
pub fn phone_allowed(serial: &str) -> bool {
    only_phones().is_none_or(|only| serial_listed(only, serial))
}

/// Whether this run may call a remembered Wi-Fi phone back ([`only_phones`]).
pub fn remembered_phone_allowed(hardware_serial: Option<&str>, address: &str) -> bool {
    only_phones().is_none_or(|only| remembered_listed(only, hardware_serial, address))
}

/// Whether this run may look for a postmarketOS phone ([`only_phones`]).
pub fn pmos_allowed() -> bool {
    only_phones().is_none_or(|only| only.iter().any(|p| p.eq_ignore_ascii_case("pmos")))
}

/// `devices` down to the phones in `only`; the serials of the rest.
fn leave_out_unlisted(devices: &mut Vec<DeviceInfo>, only: &[String]) -> Vec<String> {
    let left = devices.iter().filter(|d| !serial_listed(only, &d.serial)).map(|d| d.serial.clone()).collect();
    devices.retain(|d| serial_listed(only, &d.serial));
    left
}

/// The phones the last poll left out, so the log says so when that changes
/// and not every 2.5 s.
static LEFT_ALONE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Parse `adb devices -l` into structured entries, enriched with
/// brand / Android version for devices that are actually online.
#[tauri::command(async)]
pub fn adb_list_devices(app: tauri::AppHandle) -> Result<Vec<DeviceInfo>, String> {
    let raw = run_adb_quiet(&app, &["devices", "-l"])?;
    let mut devices = Vec::new();
    // What adb's server numbers each connection with, by serial.
    let mut numbers = HashMap::new();
    for line in raw.lines().skip_while(|l| !l.starts_with("List of")).skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let (serial, rest) = split_device_line(line);
        let mut parts = rest.split_whitespace();
        // `adb devices -l` writes the state as one token for every state but
        // one. A phone this machine is not allowed to open prints
        //
        //     <serial>\tno permissions; see [http://developer.android.com/…]
        //
        // — a sentence, not a token — so splitting on whitespace makes the
        // state the bare word "no", and that is what the UI then shows as the
        // whole explanation. It is also the most common first-run failure on
        // Linux, where a phone with no matching udev rule lands here on every
        // poll, so it is named rather than passed through. The remedy is in
        // `NO_PERMISSIONS_HINT` (host.ts), next to the text that shows it.
        let state = if rest.starts_with("no permissions") {
            "no-permissions".to_string()
        } else {
            parts.next().unwrap_or("unknown").to_string()
        };
        let mut model = String::new();
        let mut product = String::new();
        for kv in parts {
            if let Some((key, value)) = kv.split_once(':') {
                match key {
                    "model" => model = value.replace('_', " "),
                    "product" => product = value.to_string(),
                    "transport_id" => {
                        numbers.insert(serial.to_string(), value.to_string());
                    }
                    _ => {}
                }
            }
        }
        // A phone reached over TCP usually carries its address as the serial,
        // so a colon is the obvious tell — but a phone adb auto-connected to
        // after pairing is named after its mDNS service instead
        // ("adb-R5CT30…-vWgJpq._adb-tls-connect._tcp"), which has no colon at
        // all and was being reported as a device on the end of a cable.
        let connection = if serial.contains(':') || serial.contains("adb-tls-connect") {
            "wifi"
        } else {
            "usb"
        };

        devices.push(DeviceInfo {
            serial: serial.to_string(),
            state,
            model,
            product,
            connection: connection.to_string(),
            brand: None,
            android_version: None,
            hardware_serial: None,
            name: None,
        });
    }

    // A test run's phones only (OADX_ONLY_PHONES): the rest are never asked
    // anything, here or by anything that reads this list.
    if let Some(only) = only_phones() {
        let left = leave_out_unlisted(&mut devices, only);
        let mut last = LEFT_ALONE.lock().unwrap();
        if *last != left {
            if !left.is_empty() {
                log::info!("phones: leaving {} alone (not in OADX_ONLY_PHONES)", left.join(", "));
            }
            *last = left;
        }
    }

    // What each phone says about itself, every phone at once: one that is slow
    // to answer costs the poll its own wait, not everyone's in turn.
    props_cache()
        .lock()
        .unwrap()
        .retain(|serial, _| devices.iter().any(|d| d.serial == *serial && d.state == "device"));
    std::thread::scope(|scope| {
        let app = &app;
        for d in devices.iter_mut().filter(|d| d.state == "device") {
            scope.spawn(move || {
                if let Some(p) = phone_props(app, &d.serial) {
                    d.brand = p.brand;
                    d.android_version = p.android_version;
                    d.hardware_serial = p.hardware_serial;
                }
                let key = format!("{}|{}", d.hardware_serial.as_deref().unwrap_or(&d.serial), d.model);
                d.name = device_name(app, &d.serial, &key);
            });
        }
    });

    let summary = if devices.is_empty() {
        "none".to_string()
    } else {
        devices
            .iter()
            .map(|d| {
                format!(
                    "{} [{}] {} {}",
                    d.serial,
                    d.state,
                    d.connection,
                    d.model.trim()
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut last = LAST_SEEN.lock().unwrap();
    if last.as_deref() != Some(summary.as_str()) {
        log::info!("devices: {summary}");
        *last = Some(summary);
    }
    note_attached(&devices, &numbers);
    // "Every time the app runs": each phone, once per plug-in.
    see_to_child_process_limits(&app, &devices);
    // A phone an earlier run of the app left in airplane mode (tether/every.rs): once per plug-in too.
    let ready: Vec<(String, String)> = devices
        .iter()
        .filter(|d| d.state == "device")
        .map(|d| (d.serial.clone(), d.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| d.model.clone())))
        .collect();
    crate::tether::recover_airplane(&ready);
    *LAST_LIST.lock().unwrap() = Some((Instant::now(), devices.clone()));
    Ok(devices)
}

/// The last list, and when it was made: what a window opening reads, rather
/// than wait on `adb devices` again (the UI asks every 2.5 s).
static LAST_LIST: std::sync::Mutex<Option<(Instant, Vec<DeviceInfo>)>> = std::sync::Mutex::new(None);

/// The device list, at most `fresh` old.
pub fn recent_devices(app: &tauri::AppHandle, fresh: Duration) -> Vec<DeviceInfo> {
    if let Some((at, list)) = LAST_LIST.lock().unwrap().as_ref() {
        if at.elapsed() <= fresh {
            return list.clone();
        }
    }
    adb_list_devices(app.clone()).unwrap_or_default()
}

/// Since when each serial has been ready ("device") without a break: how long
/// a cable has been in. One already there when this app first looked counts as
/// in for long — nothing says otherwise. Beside the time is adb's number for
/// that connection. Each time a cable goes in it is another one, so a phone
/// that was out and in again between two looks at the list was out all the same.
type Attached = HashMap<String, (String, Instant)>;

fn attached_since() -> &'static std::sync::Mutex<Attached> {
    static SINCE: std::sync::OnceLock<std::sync::Mutex<Attached>> = std::sync::OnceLock::new();
    SINCE.get_or_init(Default::default)
}

fn note_attached(devices: &[DeviceInfo], numbers: &HashMap<String, String>) {
    static LOOKED: AtomicBool = AtomicBool::new(false);
    let first = !LOOKED.swap(true, Ordering::SeqCst);
    let now = Instant::now();
    let long_ago = now.checked_sub(Duration::from_secs(3600)).unwrap_or(now);
    let ready = devices.iter().filter(|d| d.state == "device");
    let ready = ready.map(|d| (d.serial.as_str(), numbers.get(&d.serial).map_or("", String::as_str))).collect();
    keep_attached(&mut attached_since().lock().unwrap(), &ready, if first { long_ago } else { now });
}

/// `ready`: the serials that are ready now, each with adb's number for it.
fn keep_attached(since: &mut Attached, ready: &HashMap<&str, &str>, now: Instant) {
    since.retain(|serial, (number, _)| ready.get(serial.as_str()) == Some(&number.as_str()));
    for (serial, number) in ready {
        since.entry(serial.to_string()).or_insert_with(|| (number.to_string(), now));
    }
}

/// Since when `serial` has been ready without a break, if it is.
pub fn attached_at(serial: &str) -> Option<Instant> {
    attached_since().lock().unwrap().get(serial).map(|(_, at)| *at)
}

/// How long that is.
pub fn attached_for(serial: &str) -> Option<Duration> {
    attached_at(serial).map(|at| at.elapsed())
}

// ── Android's child-process limit ─────────────────────────────────────────

/// Where a phone on adb stands with its child-process limit, this run.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LimitCheck {
    /// Check number `attempt` is running, on a thread of its own.
    Running { attempt: u32 },
    /// Read back off (or there is no such limit): not looked at again until
    /// the phone comes back onto adb.
    Off,
    /// Check number `attempt` did not leave it off (adb failed, or the phone
    /// dropped the write): the poll tries again from `at`.
    Retry { attempt: u32, at: Instant },
}

struct LimitChecks {
    map: std::sync::Mutex<HashMap<String, LimitCheck>>,
    /// Told whenever a check finishes, for [`child_limit_ready`].
    done: std::sync::Condvar,
}

fn limit_checks() -> &'static LimitChecks {
    static CHECKS: std::sync::OnceLock<LimitChecks> = std::sync::OnceLock::new();
    CHECKS.get_or_init(|| LimitChecks { map: Default::default(), done: Default::default() })
}

/// The wait before the poll tries a phone again after its `attempt`th check
/// failed: 30 s, doubling, never more than 10 minutes. A phone that drops the
/// write every time is asked a few times an hour, not every 2.5 s.
fn limit_retry_after(attempt: u32) -> Duration {
    let doublings = attempt.saturating_sub(1).min(5);
    Duration::from_secs((30u64 << doublings).min(600))
}

/// Which check, if any, the poll starts for a phone in `state` at `now`.
fn limit_check_due(state: Option<&LimitCheck>, now: Instant) -> Option<u32> {
    match state {
        None => Some(1),
        Some(LimitCheck::Retry { attempt, at }) if now >= *at => Some(attempt + 1),
        _ => None,
    }
}

/// Start check number `attempt` on its own thread; `map` is the caller's, locked.
fn start_limit_check(app: &tauri::AppHandle, serial: &str, attempt: u32, map: &mut HashMap<String, LimitCheck>) {
    map.insert(serial.to_string(), LimitCheck::Running { attempt });
    let (app, serial) = (app.clone(), serial.to_string());
    thread::spawn(move || {
        let off = ensure_child_process_limit_off(&app, &serial);
        let next = if off {
            LimitCheck::Off
        } else {
            let wait = limit_retry_after(attempt);
            log::info!("child-process limit on {serial}: trying again in {}s (attempt {attempt} failed)", wait.as_secs());
            LimitCheck::Retry { attempt, at: Instant::now() + wait }
        };
        let checks = limit_checks();
        checks.map.lock().unwrap().insert(serial, next);
        checks.done.notify_all();
    });
}

/// From the device poll: every ready phone is seen to as it comes onto adb,
/// and again, backing off, until its limit reads back off. Never waits.
fn see_to_child_process_limits(app: &tauri::AppHandle, devices: &[DeviceInfo]) {
    let checks = limit_checks();
    let mut map = checks.map.lock().unwrap();
    // A phone gone from adb is forgotten, so it is checked afresh when it
    // comes back. Not while its check runs: that thread writes its result here.
    map.retain(|serial, state| {
        matches!(state, LimitCheck::Running { .. })
            || devices.iter().any(|d| d.serial == *serial && d.state == "device")
    });
    let now = Instant::now();
    for d in devices.iter().filter(|d| d.state == "device") {
        if let Some(attempt) = limit_check_due(map.get(&d.serial), now) {
            start_limit_check(app, &d.serial, attempt, &mut map);
        }
    }
}

/// Before a Linux desktop starts on `serial` over adb: its limit off, as far as
/// `wait` allows. Waits for a check that is running, and starts one at once if
/// there was none or the last one failed, without waiting out the poll's
/// back-off. True only when the limit has read back off. Blocking.
pub fn child_limit_ready(app: &tauri::AppHandle, serial: &str, wait: Duration) -> bool {
    let checks = limit_checks();
    let deadline = Instant::now() + wait;
    let mut map = checks.map.lock().unwrap();
    match map.get(serial).copied() {
        Some(LimitCheck::Off) => return true,
        Some(LimitCheck::Running { .. }) => {}
        None => start_limit_check(app, serial, 1, &mut map),
        Some(LimitCheck::Retry { attempt, .. }) => start_limit_check(app, serial, attempt + 1, &mut map),
    }
    loop {
        match map.get(serial) {
            Some(LimitCheck::Off) => return true,
            Some(LimitCheck::Running { .. }) => {}
            _ => return false,
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        map = checks.done.wait_timeout(map, deadline - now).unwrap().0;
    }
}

/// Switch off Android's limit on child processes, if it is on, and say whether
/// it now reads back off.
///
/// From Android 12, Android counts the processes apps have started besides
/// their own ("phantom processes"), all apps together, and once there are more
/// than 32 on the phone it kills the surplus: the children of the least
/// important app first and, among one app's, the oldest first. For the
/// launcher's Linux, the oldest are the session's own: sshd, linux-rt.sh,
/// proot, then Xvnc and XFCE. So a browser in the guest, about fifteen
/// processes for one busy tab, took the whole desktop down. Seen on the S25
/// Ultra on 2026-11-11 as `Killing PhantomProcessRecord {… libproot.so…}:
/// Trimming phantom processes`, with 38 of them, all the launcher's, six over
/// and the six oldest killed, while the desktop window said it had been "shut
/// down, or logged out of, on the phone". The launcher cannot switch it off
/// for itself (ChildProcessLimit.java). The shell can, and this is the shell.
///
/// Both of its knobs, off by default, on every phone it sees:
///
/// - The `settings_enable_monitor_phantom_procs` feature flag, from Android
///   12L. Off, the trim does nothing at all: the first thing it tests is this
///   flag, as read from the S25's own services.jar (Android 17). Developer
///   options' "Disable child process restrictions" (Android 14 and later)
///   keeps it in a property the shell is not allowed to set (system_prop,
///   refused on the S25 and the AVD), so this writes the Settings.Global
///   value, which FeatureFlagUtils reads FIRST. While it is there, that switch
///   cannot turn the limit back on; `settings delete global` does.
/// - The `max_phantom_processes` device config, raised out of reach, from
///   Android 12. It is Android 12's only knob, and from 12L the second line
///   behind the flag, should that ever be deleted. Google's config sync may
///   put it back later, and the next check raises it again. Sync is NOT
///   disabled for it, as some guides do: that stops every remote config
///   update on the phone, not just this one.
///
/// Never undone, unlike the session's other settings. Put back with a guest
/// running, the trim would kill it on the spot, and Linux goes on running on
/// the phone after the cable is pulled.
pub fn ensure_child_process_limit_off(app: &tauri::AppHandle, serial: &str) -> bool {
    let out = match run_adb_full(app, &["-s", serial, "shell", &child_limit_script()], Duration::from_secs(15), false) {
        Ok(out) => out,
        Err(e) => {
            log::warn!("child-process limit on {serial}: could not look ({e})");
            return false;
        }
    };
    let (answer, sdk) = read_child_limit_answer(&out);
    let knobs = match answer {
        ChildLimit::NoLimit => {
            log::info!("child-process limit on {serial}: none (sdk {sdk}, before Android 12)");
            return true;
        }
        ChildLimit::NoAnswer => {
            log::warn!("child-process limit on {serial}: no answer ({})", trunc(&out));
            return false;
        }
        ChildLimit::Knobs(knobs) => knobs,
    };
    let switched: Vec<String> = knobs
        .iter()
        .filter_map(|k| match k {
            Knob::SwitchedOff { knob, value } => Some(format!("{knob}={value}")),
            _ => None,
        })
        .collect();
    if knobs.iter().all(|k| matches!(k, Knob::AlreadyOff(_))) {
        log::info!("child-process limit on {serial}: already off (sdk {sdk})");
    } else if !switched.is_empty() {
        log::info!(
            "child-process limit on {serial}: was on, switched off ({}, sdk {sdk}). Past 32 child \
             processes on the phone Android kills some, an app's oldest first, and for Linux those \
             are proot and the desktop",
            switched.join(", ")
        );
    }
    let mut off = true;
    for k in &knobs {
        if let Knob::Refused { knob, want, now } = k {
            off = false;
            log::warn!(
                "child-process limit on {serial}: could not switch it off ({knob} reads {now:?} \
                 after writing {want}, sdk {sdk}). Android may close Linux there once the phone runs \
                 more than 32 child processes, unless Developer options' \"Disable child process \
                 restrictions\" is on"
            );
        }
    }
    off
}

/// The feature flag that turns the limit off, from Android 12L.
const CHILD_LIMIT_FLAG: &str = "settings_enable_monitor_phantom_procs";
/// The limit itself, and the value that puts it out of reach: Android 12's
/// only knob, and a second line behind the flag from 12L, in case the flag is
/// ever deleted (by hand, or by an update).
const CHILD_LIMIT_MAX: (&str, &str) = ("max_phantom_processes", "2147483647");

/// The one round trip [`ensure_child_process_limit_off`] makes. It reads
/// before it writes, so a phone where both are already off is not written to
/// at all. It prints a verdict line per knob (`none` before Android 12), then
/// `sdk <n>`.
fn child_limit_script() -> String {
    let (max_knob, max) = CHILD_LIMIT_MAX;
    format!(
        "s=$(getprop ro.build.version.sdk); \
         if [ \"$s\" -ge 31 ] 2>/dev/null; then \
           if [ \"$s\" -ge 32 ]; then \
             v=$(settings get global {CHILD_LIMIT_FLAG}); p=$(getprop persist.sys.fflag.override.{CHILD_LIMIT_FLAG}); \
             off=0; [ \"$v\" = false ] && off=1; [ \"$v\" = null ] && [ \"$p\" = false ] && off=1; \
             if [ $off = 1 ]; then echo flag off; \
             else settings put global {CHILD_LIMIT_FLAG} false; echo flag on $(settings get global {CHILD_LIMIT_FLAG}); fi; \
           fi; \
           m=$(device_config get activity_manager {max_knob}); \
           if [ \"$m\" = {max} ]; then echo max off; \
           else device_config put activity_manager {max_knob} {max}; \
           echo max on $(device_config get activity_manager {max_knob}); fi; \
         else echo none; fi; \
         echo sdk $s"
    )
}

/// What [`child_limit_script`] found.
#[derive(Debug, PartialEq)]
enum ChildLimit {
    /// Before Android 12: there is no such limit.
    NoLimit,
    /// Each knob it looked at, in the order it printed them.
    Knobs(Vec<Knob>),
    /// Nothing the script prints: not the phone's answer at all.
    NoAnswer,
}

#[derive(Debug, PartialEq)]
enum Knob {
    AlreadyOff(&'static str),
    /// It was on, and the write took.
    SwitchedOff { knob: &'static str, value: &'static str },
    /// It was on, and the knob reads `now` after writing `want`: a managed or
    /// hardened phone that accepts a write and drops it.
    Refused { knob: &'static str, want: &'static str, now: String },
}

/// The verdict lines and the SDK level ("?" when missing) out of the script's output.
fn read_child_limit_answer(out: &str) -> (ChildLimit, String) {
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let sdk = lines.iter().find_map(|l| l.strip_prefix("sdk ")).unwrap_or("?").to_string();
    if lines.contains(&"none") {
        return (ChildLimit::NoLimit, sdk);
    }
    let knobs: Vec<Knob> = lines
        .iter()
        .filter(|l| l.starts_with("flag ") || l.starts_with("max "))
        .map(|line| {
            let (knob, want) = if line.starts_with("flag ") { (CHILD_LIMIT_FLAG, "false") } else { CHILD_LIMIT_MAX };
            if line.ends_with(" off") {
                return Knob::AlreadyOff(knob);
            }
            // "<knob> on <value after the write>"; the value is empty when the read failed.
            let now = line.splitn(3, ' ').nth(2).unwrap_or("").trim();
            if now == want {
                Knob::SwitchedOff { knob, value: want }
            } else {
                Knob::Refused { knob, want, now: now.to_string() }
            }
        })
        .collect();
    let answer = if knobs.is_empty() { ChildLimit::NoAnswer } else { ChildLimit::Knobs(knobs) };
    (answer, sdk)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub package: String,
    /// Full launcher component ("pkg/activity") for `am start -n`.
    pub component: String,
    pub label: String,
    pub third_party: bool,
}

/// Well-known packages whose derived label would be misleading.
const KNOWN_LABELS: &[(&str, &str)] = &[
    ("com.android.vending", "Play Store"),
    ("com.android.camera2", "Camera"),
    ("com.google.android.youtube", "YouTube"),
    ("com.google.android.gm", "Gmail"),
    ("com.google.android.googlequicksearchbox", "Google"),
    ("com.whatsapp", "WhatsApp"),
    ("com.google.android.apps.docs", "Drive"),
];

/// Human-ish label from a package name — no companion APK, so this is a
/// heuristic: last non-generic dot-segment, capitalized.
fn label_from_package(pkg: &str) -> String {
    if let Some((_, label)) = KNOWN_LABELS.iter().find(|(p, _)| *p == pkg) {
        return (*label).to_string();
    }
    const GENERIC: &[&str] = &["android", "app", "apps", "mobile", "client", "main", "ui", "free", "google"];
    let seg = pkg
        .split('.')
        .rev()
        .find(|s| !GENERIC.contains(&s.to_lowercase().as_str()))
        .unwrap_or(pkg);
    let mut chars = seg.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => pkg.to_string(),
    }
}

/// Launchable apps via `cmd package query-activities` — needs nothing on
/// the device beyond adb itself.
#[tauri::command(async)]
pub fn adb_list_apps(app: tauri::AppHandle, serial: String) -> Result<Vec<AppInfo>, String> {
    let out = run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            "cmd package query-activities --brief -a android.intent.action.MAIN -c android.intent.category.LAUNCHER",
        ],
    )?;
    let third: HashSet<String> = run_adb(&app, &["-s", &serial, "shell", "pm list packages -3"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .map(|s| s.trim().to_string())
        .collect();

    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for line in out.lines() {
        let line = line.trim();
        if !line.contains('/') || line.contains('=') {
            continue;
        }
        let Some(pkg) = line.split('/').next() else { continue };
        let pkg = pkg.trim();
        if pkg.is_empty() || !seen.insert(pkg.to_string()) {
            continue;
        }
        apps.push(AppInfo {
            package: pkg.to_string(),
            component: line.to_string(),
            label: label_from_package(pkg),
            third_party: third.contains(pkg),
        });
    }
    apps.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    Ok(apps)
}

/// The `Settings.Global` keys the desktop profile writes. Putting these back
/// is most of what "Exit DeX" means: freeform windowing and a relaxed
/// hidden-API policy are ours, not the phone's.
///
/// These, [`TOUCH_GLOBAL`] and [`PERF_GLOBALS`] are every setting the undo
/// chain armed into the window daemon can carry, and the launcher's cable-out
/// undo writes nothing else: a key added to any of the three MUST be added to
/// UnplugWatch.ARMED_KEYS too.
const DESKTOP_GLOBALS: [&str; 4] = [
    "force_desktop_mode_on_external_displays",
    "enable_freeform_support",
    "force_resizable_activities",
    "hidden_api_policy",
];

/// Android's tapjacking guard, which a desktop built out of overlay windows
/// cannot survive with.
///
/// Every piece of our shell — taskbar, app drawer, tray flyouts, the gauge —
/// is a TYPE_APPLICATION_OVERLAY window, and those are exactly what
/// `block_untrusted_touches` was written to distrust. The moment ANY system
/// surface is stacked above them, InputDispatcher stops delivering touches to
/// everything underneath and logs "Dropping untrusted touch event": the
/// desktop is still drawn, still animating, and completely dead to the mouse.
///
/// It does not take a hostile app to put such a surface there. Our own app
/// drawer asks for background blur, and the platform answers by creating a
/// display-wide "Dim Layer for - Display N" owned by uid 1000 — alpha 0.00,
/// invisible, and BLOCK_UNTRUSTED, which ignores opacity. Open the drawer once
/// and the taskbar beneath it is unclickable for the rest of the session,
/// including the click that would have dismissed the drawer.
///
/// Kept OUT of [`DESKTOP_GLOBALS`] on purpose: adding a fifth key there would
/// make every snapshot written before this existed fail the "already on file"
/// test, and re-snapshot the display profile from values we had already
/// written. A phone with such a snapshot simply has no row for this key, and
/// [`undo_globals_script`] reads a missing row as "delete it" — which is the
/// right answer anyway, since unset is the platform default and blocking.
const TOUCH_GLOBAL: &str = "block_untrusted_touches";

/// The `Settings.Global` keys "Reduce quality" zeroes (Settings → Performance).
///
/// Kept apart from [`DESKTOP_GLOBALS`] because the two are undone by different
/// rules: those four are written on every prepare and so are always ours to put
/// back, while these are only written when the user asks for the mode — see
/// [`undo_globals_script`].
///
/// This is the single biggest thing the mode does. An app launch spends most of
/// its visible time in the open transition, and at scale 0 the window is simply
/// there. Written from here, by the shell uid: the launcher holds
/// WRITE_SECURE_SETTINGS during a session, but only for the cable-pulled undo
/// (UnplugWatch).
pub const PERF_GLOBALS: [&str; 3] = [
    "window_animation_scale",
    "transition_animation_scale",
    "animator_duration_scale",
];

/// The `settings put` chain that switches the platform's animations off.
pub fn perf_globals_script() -> String {
    PERF_GLOBALS
        .iter()
        .map(|k| format!("settings put global {k} 0"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Every global we may overwrite, in ONE `settings list` round trip.
///
/// It used to be a shell loop calling `settings get` once per key. Each of
/// those boots its own process on the phone, so the cost was per-key and
/// dominated by process startup rather than by adb: measured on a Redmi Note 7
/// (SDM660, Android 10) the eight-key loop took ~240ms against ~80ms for a
/// single `settings list global`, and prepare_desktop pays it twice.
///
/// The one behavioural difference is the whole reason for the normalisation
/// below: `settings get` answers "null" for a key with no row, while
/// `settings list` simply does not print it. Those two are NOT interchangeable
/// downstream — `undo_perf_globals_script` reads a MISSING key as "this
/// snapshot predates the app knowing about this setting, leave it alone" and a
/// "null" as "the phone had no row, delete ours". Handing it absences instead
/// of nulls would strand our zeroed animation scales on the user's phone
/// forever. So every key that was asked for and did not come back is written
/// in as "null", exactly as the old loop reported it.
fn read_desktop_globals(app: &tauri::AppHandle, serial: &str) -> HashMap<String, String> {
    let wanted = DESKTOP_GLOBALS
        .iter()
        .chain(PERF_GLOBALS.iter())
        .chain(std::iter::once(&TOUCH_GLOBAL))
        .copied()
        .collect::<Vec<_>>();
    let out = run_adb(app, &["-s", serial, "shell", "settings list global"]).unwrap_or_default();
    parse_globals(&out, &wanted)
}

/// Pull the keys we asked for out of a `settings list global` dump, reporting
/// anything absent as "null" — see [`read_desktop_globals`] for why that
/// distinction is load-bearing rather than cosmetic.
fn parse_globals(out: &str, wanted: &[&str]) -> HashMap<String, String> {
    let mut found: HashMap<String, String> = out
        .lines()
        .filter_map(|l| l.trim().split_once('='))
        .filter(|(k, _)| wanted.contains(&k.trim()))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    for key in wanted {
        found.entry((*key).to_string()).or_insert_with(|| "null".into());
    }
    found
}

fn restore_store_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join("desktop-restore.json"))
}

/// phone ([`restore_key`]) → the values [`DESKTOP_GLOBALS`] held before we touched them.
type RestoreMap = HashMap<String, HashMap<String, String>>;

fn load_restore_map(app: &tauri::AppHandle) -> RestoreMap {
    restore_store_path(app).map(|p| read_records(&p)).unwrap_or_default()
}

fn read_records(path: &std::path::Path) -> RestoreMap {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Change what is on record, and return what `change` does. Nothing slow in
/// it: what has to be asked of a phone is asked before.
fn change_restore_map<T>(app: &tauri::AppHandle, change: impl FnOnce(&mut RestoreMap) -> T) -> T {
    match restore_store_path(app) {
        Some(path) => change_records(&path, change),
        None => change(&mut RestoreMap::new()),
    }
}

/// One change at a time, each made to what the file says at that moment. With a
/// copy each, a desktop that starts and the end of the texts in Linux on
/// another thread would undo what the other had just written down, and with it
/// the only word of what is to go back to a phone. Written beside the file and
/// put in its place, so that an app that ends in the middle leaves one of the two.
fn change_records<T>(path: &std::path::Path, change: impl FnOnce(&mut RestoreMap) -> T) -> T {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let before = read_records(path);
    let mut map = before.clone();
    let done = change(&mut map);
    if map != before {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let beside = path.with_extension("json.tmp");
        let written = serde_json::to_vec(&map).map_err(std::io::Error::from).and_then(|json| std::fs::write(&beside, json));
        if let Err(e) = written.and_then(|()| std::fs::rename(&beside, path)) {
            log::warn!("what goes back to the phones could not be written down: {e}");
        }
    }
    done
}

/// Where each adb serial's phone identity is remembered: see [`restore_key`].
fn identities_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("device-identities.json"))
}

fn load_identities(app: &tauri::AppHandle) -> HashMap<String, String> {
    identities_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_identities(app: &tauri::AppHandle, map: &HashMap<String, String>) {
    let Some(path) = identities_path(app) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(map) {
        let _ = std::fs::write(path, json);
    }
}

/// The phone behind `serial`, as the restore map knows it: its `ro.serialno`,
/// whichever way adb reaches it.
///
/// One phone has a serial per route — `RFCY10FRKBK` on the cable,
/// `adb-RFCY10FRKBK-….​_adb-tls-connect._tcp` or `192.168.2.12:38959` on
/// wireless debugging — and a map keyed by the route has no record for a
/// route it has not seen. A session on the cable that followed one on
/// wireless debugging which ended badly therefore found no snapshot, took
/// one, and recorded the first session's values as the originals: on the
/// Galaxy S25 Ultra (2026-10-20) the animations stayed at 0, freeform and the
/// relaxed hidden-API policy stayed on, and every later exit "restored" them.
///
/// Read once per serial per run and remembered on disk, so an exit with the
/// phone already gone — the cable pulled, the app killed and started again —
/// still finds the right record. A phone that will not say falls back to the
/// serial itself, which is the old behaviour.
pub(crate) fn restore_key(app: &tauri::AppHandle, serial: &str) -> String {
    static KNOWN: std::sync::OnceLock<std::sync::Mutex<HashMap<String, String>>> = std::sync::OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if let Some(id) = known.lock().unwrap().get(serial) {
        return id.clone();
    }
    let read = run_adb_timeout(app, &["-s", serial, "shell", "getprop ro.serialno"], Duration::from_secs(3))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| {
            !s.is_empty()
                && s != "unknown"
                && s.len() <= 64
                && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        });
    let mut identities = load_identities(app);
    let id = match read {
        Some(id) => {
            if identities.get(serial) != Some(&id) {
                identities.insert(serial.to_string(), id.clone());
                save_identities(app, &identities);
            }
            id
        }
        // Not cached: the next ask, with the phone back, should read it.
        None => return identities.get(serial).cloned().unwrap_or_else(|| serial.to_string()),
    };
    // A record kept under the route's serial, from before records were kept
    // by phone: it becomes the phone's, unless the phone already has one.
    if id != serial {
        change_restore_map(app, |map| {
            if !map.contains_key(&id) {
                if let Some(entry) = map.remove(serial) {
                    log::info!("the restore record for {serial} is now {id}'s, whichever way adb reaches it");
                    map.insert(id.clone(), entry);
                }
            }
        });
    }
    known.lock().unwrap().insert(serial.to_string(), id.clone());
    id
}

/// Record what the phone looked like before the desktop profile went on.
///
/// On disk, not in memory: the desktop app can be killed (or crash) with a
/// session live, and the next run is then the only chance to put the phone
/// back. For the same reason a snapshot is only taken when there isn't one —
/// a second prepare over a profile that is already applied would record OUR
/// values as the originals and make the restore a no-op.
///
/// A read that came back empty (adb did not answer) is recorded as such, and
/// means "none of these keys were set". That is the state of every phone that
/// has not run a desktop before, and it is the safe way to be wrong: the
/// alternative — waiting for a reading — is what records our own values later.
fn snapshot_desktop_globals(app: &tauri::AppHandle, serial: &str, before: &HashMap<String, String>) {
    let key = restore_key(app, serial);
    // Asked of the KEYS, not of the serial: `arm_perf_globals` can put an entry
    // on file holding nothing but the animation scales, and that entry says
    // nothing about the four below — treating it as "already snapshotted"
    // would leave the display profile with no recorded original values.
    if load_restore_map(app)
        .get(&key)
        .is_some_and(|saved| DESKTOP_GLOBALS.iter().all(|k| saved.contains_key(*k)))
    {
        log::info!("desktop profile snapshot for {serial} already on file — keeping it");
        return;
    }
    log::info!(
        "remembering the pre-DeX display profile of {serial}: {}",
        DESKTOP_GLOBALS
            .iter()
            .map(|k| format!("{k}={}", before.get(*k).map_or("?", String::as_str)))
            .collect::<Vec<_>>()
            .join(" ")
    );
    // Merged, not replaced, for the mirror image of the reason above: a row
    // `arm_perf_globals` already recorded holds a value from BEFORE the mode
    // was switched on, and `before` here is a reading taken after it — writing
    // over it would record our own zero as the value to restore.
    change_restore_map(app, |map| {
        let entry = map.entry(key).or_default();
        for (name, value) in before {
            entry.entry(name.clone()).or_insert_with(|| value.clone());
        }
    });
}

/// Flip the switches for a freeform desktop display. `samsung_desktop`
/// additionally forces desktop mode on external displays, which on Samsung
/// summons the DeX shell (taskbar/home) onto the display — wanted when
/// running WITHOUT our own launcher, unwanted (UI mixing) with it.
#[tauri::command(async)]
pub fn adb_prepare_desktop(
    app: tauri::AppHandle,
    serial: String,
    samsung_desktop: bool,
) -> Result<bool, String> {
    log::info!("── prepare desktop profile on {serial} (samsung_desktop={samsung_desktop}) ──");
    crate::diag::log_device(&app, &serial);
    // Read before writing: this is both the "was Samsung desktop mode already
    // on" answer and the snapshot Exit DeX restores from.
    let before = read_desktop_globals(&app, &serial);
    let already = before
        .get("force_desktop_mode_on_external_displays")
        .is_some_and(|v| v == "1");
    snapshot_desktop_globals(&app, &serial, &before);
    let desktop_flag = if samsung_desktop { 1 } else { 0 };
    // hidden_api_policy=1 lets our launcher call setLaunchWindowingMode via
    // reflection — freeform from the first frame on decoration-free
    // displays, where the freeform-by-default machinery doesn't apply.
    run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!(
                "settings put global force_desktop_mode_on_external_displays {desktop_flag}; settings put global enable_freeform_support 1; settings put global force_resizable_activities 1; settings put global hidden_api_policy 1; settings put global {TOUCH_GLOBAL} 0"
            ),
        ],
    )?;
    // Read back rather than assume: on a managed or hardened device a
    // `settings put` is accepted and dropped, and every later symptom
    // (no freeform, launcher stuck fullscreen) points somewhere else.
    let after = read_desktop_globals(&app, &serial);
    log::info!(
        "desktop profile now: {}",
        DESKTOP_GLOBALS
            .iter()
            .chain(std::iter::once(&TOUCH_GLOBAL))
            .map(|k| format!("{k}={}", after.get(*k).map_or("?", String::as_str)))
            .collect::<Vec<_>>()
            .join(" ")
    );
    // Worth its own line: this is the one whose failure looks like nothing at
    // all until the first click, and then looks like a frozen desktop.
    if after.get(TOUCH_GLOBAL).map(String::as_str) != Some("0") {
        log::warn!(
            "{TOUCH_GLOBAL} did not take on {serial} — the phone is still blocking touches that              pass under a system dim layer, so opening the app drawer will leave the taskbar and              desktop unclickable until the drawer is closed from the PC"
        );
    }
    Ok(already)
}

/// End the desktop session on the phone and leave it an ordinary phone again:
/// the "Exit DeX" button, and also what runs when a session ends any other way.
///
/// Never fails the caller. Everything here is an undo, and an undo that cannot
/// run (phone unplugged, adb gone) must not turn into an error the UI has to
/// model — the log says what did and did not land.
#[tauri::command(async)]
pub fn adb_end_desktop(app: tauri::AppHandle, serial: String) -> Result<(), String> {
    restore_phone(&app, &serial);
    crate::phonelink::look_again(&app, &serial);
    // Over for good, so the next desktop opens its window fresh.
    crate::scrcpy::forget_window(&app, &serial);
    Ok(())
}

/// Ceiling for the undo. Shorter than [`ADB_TIMEOUT`] because this also runs
/// while the app is exiting, and a phone that has stopped answering must not
/// hold the process open.
const RESTORE_TIMEOUT: Duration = Duration::from_secs(8);

/// Drop our accessibility service from a colon-separated services list,
/// leaving anything the user enabled themselves (TalkBack, a password
/// manager) exactly where it was.
fn without_caption_service(list: &str) -> String {
    without_component(list, CAPTION_SERVICE_COMPONENT)
}

/// The two `enabled_accessibility_services` values that restart our caption
/// service, from the value there now: the list without it, then with it. The
/// user's own services stay in both, so restarting ours never switches theirs
/// off — writing ours alone, as the enforcer's restart once did, turned
/// TalkBack off for the length of every desktop.
pub(crate) fn caption_service_lists(current: &str) -> (String, String) {
    let without = without_caption_service(current);
    let with = if without.is_empty() {
        CAPTION_SERVICE_COMPONENT.to_string()
    } else {
        format!("{without}:{CAPTION_SERVICE_COMPONENT}")
    };
    (without, with)
}

/// The same, for any component. Both of the secure settings we touch are
/// colon-separated lists shared with whatever the user enabled themselves, and
/// clobbering either one turns their own services off.
fn without_component(list: &str, component: &str) -> String {
    let list = list.trim();
    // `settings get` prints the literal string "null" for an unset key.
    if list.is_empty() || list == "null" {
        return String::new();
    }
    list.split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != component)
        .collect::<Vec<_>>()
        .join(":")
}

/// Add a component to a colon-separated list, or leave the list alone when it
/// is already there. The other half of [`without_component`].
fn with_component(list: &str, component: &str) -> String {
    let list = list.trim();
    let list = if list == "null" { "" } else { list };
    if list.is_empty() {
        return component.to_string();
    }
    if list.split(':').any(|s| s.trim() == component) {
        return list.to_string();
    }
    format!("{list}:{component}")
}

/// A value read back from `settings get` that is safe to hand to
/// `settings put` unquoted. These keys hold `0`/`1`; anything else is not
/// something we wrote, and is treated as "was never set".
fn restorable(value: &str) -> Option<&str> {
    let v = value.trim();
    (!v.is_empty()
        && v != "null"
        && v.len() <= 16
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
    .then_some(v)
}

/// The one pointer key Settings → Mouse &amp; cursor writes.
///
/// `Settings.System.pointer_speed`, an int in -7..=7 defaulting to 0. It is a
/// PRIVATE_SETTING: an app is refused even holding WRITE_SETTINGS ("You cannot
/// change private secure settings") and the shell uid this adb runs as is
/// exempt — which is the whole reason it is written from here rather than by
/// the launcher.
///
/// Only means anything while the PHONE draws the pointer (`--mouse=uhid`),
/// where the mouse is relative and Android applies its own speed curve. In the
/// default sdk mode the pointer's motion is the computer's and nothing on the
/// device gets to scale it.
const POINTER_SPEED: &str = "pointer_speed";

/// How the key is stored in the restore snapshot.
///
/// Namespaced, because everything else in that map is `Settings.Global` and a
/// bare "pointer_speed" would not say which `settings` command puts it back.
fn pointer_speed_slot() -> String {
    format!("system/{POINTER_SPEED}")
}

/// The phone's current pointer speed, or None if the read did not happen.
///
/// `settings get` prints the literal string "null" for a key with no row, so an
/// EMPTY answer is the unambiguous signal that the read itself failed. The
/// difference matters: recording "" as the value to restore is exactly how an
/// undo becomes a permanent change.
fn read_pointer_speed(app: &tauri::AppHandle, serial: &str) -> Option<String> {
    let out = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("settings get system {POINTER_SPEED}"),
        ],
    )
    .ok()?;
    let value = out.trim();
    (!value.is_empty()).then(|| value.to_string())
}

/// A pointer speed that is safe to hand back to `settings put` unquoted.
///
/// Separate from [`restorable`] because this one is SIGNED ("-3"), and
/// loosening the shared helper would loosen it for every `Settings.Global` key
/// too.
fn restorable_pointer_speed(value: &str) -> Option<&str> {
    let v = value.trim();
    (v != "null" && v.len() <= 4 && v.parse::<i32>().is_ok()).then_some(v)
}

/// Put the pointer speed back, off an already-loaded snapshot.
///
/// Only touches the key when the snapshot has a ROW for it. A missing row is
/// not "it was unset", it is "this desktop never changed the pointer speed" —
/// and a phone whose owner runs a fast pointer must not have that deleted by a
/// session that never touched it.
fn undo_pointer_speed_script(saved: &HashMap<String, String>) -> String {
    let Some(before) = saved.get(&pointer_speed_slot()) else {
        return String::new();
    };
    match restorable_pointer_speed(before) {
        // A negative value goes back through the provider for the reason
        // pointer_speed_script explains — but WITHOUT the read-back guard it
        // uses, because this string is also armed into the on-device watchdog
        // and that one has to stay a single line with no quotes and no command
        // substitution (WmDaemon re-joins it from whitespace-split tokens).
        // `content insert` needs neither.
        Some(v) if v.starts_with('-') => format!(
            "content insert --uri content://settings/system \
             --bind name:s:{POINTER_SPEED} --bind value:i:{v}; "
        ),
        Some(v) => format!("settings put system {POINTER_SPEED} {v}; "),
        None => format!("settings delete system {POINTER_SPEED}; "),
    }
}

/// Make sure this phone's snapshot has a row for the pointer speed before it is
/// written, and answer whether it is now safe to write.
///
/// Only ever ADDS the row. Overwriting it would record the value we are about
/// to write as the one to restore, which is the one way to make an undo
/// permanent.
///
/// Returns false when the phone could not be read. The caller must then not
/// write either: changing a setting with nothing on file that knows how to put
/// it back is worse than the setting not taking.
fn arm_pointer_speed(app: &tauri::AppHandle, serial: &str) -> bool {
    let key = restore_key(app, serial);
    if load_restore_map(app)
        .get(&key)
        .is_some_and(|e| e.contains_key(&pointer_speed_slot()))
    {
        return true;
    }
    let Some(before) = read_pointer_speed(app, serial) else {
        log::warn!(
            "could not read {POINTER_SPEED} on {serial} — refusing to change it \
             with nothing on file to put back"
        );
        return false;
    };
    log::info!("remembering system/{POINTER_SPEED}={before} on {serial} before the pointer speed");
    change_restore_map(app, |map| {
        map.entry(key).or_default().entry(pointer_speed_slot()).or_insert(before);
    });
    true
}

/// Turn the launcher's `cursor` request into a `settings` line.
///
/// Wire form is `speed.<n>`, which is what fits through the request pump's
/// argument filter (letters, digits, dots, underscores, hyphens) without
/// widening it for every other command sharing the queue. Anything that does
/// not parse — or a phone that could not be read — produces an empty script
/// rather than a half-applied one.
pub fn pointer_speed_script(app: &tauri::AppHandle, serial: &str, arg: &str) -> String {
    let Some(speed) = arg
        .strip_prefix("speed.")
        .and_then(|v| v.parse::<i32>().ok())
        .map(|v| v.clamp(-7, 7))
    else {
        return String::new();
    };
    if !arm_pointer_speed(app, serial) {
        return String::new();
    }
    if speed >= 0 {
        return format!("settings put system {POINTER_SPEED} {speed}");
    }
    // A NEGATIVE speed is an argv token starting with '-', and whether the
    // `settings` shell command takes that as a value or as an option it does
    // not recognise is a per-build detail of its argument parser that is not
    // worth betting the setting on. So the write checks itself and falls back
    // to the provider, where the value rides inside a `value:i:-3` token that
    // starts with a letter and cannot be read as an option.
    //
    // Costs one extra `settings get` only on the negative half of the slider;
    // "faster" (the reason this control exists) never reaches it.
    format!(
        "settings put system {POINTER_SPEED} {speed}; \
         [ \"$(settings get system {POINTER_SPEED})\" = \"{speed}\" ] || \
         content insert --uri content://settings/system \
         --bind name:s:{POINTER_SPEED} --bind value:i:{speed}"
    )
}

/// The `settings` chain that puts [`DESKTOP_GLOBALS`] back the way this phone
/// had them. A key that was unset is DELETED rather than written as 0 — the
/// phone never had a row for it, and a stray 0 is not "back to normal".
///
/// Shared with the on-device watchdog, which is the whole reason this is a
/// string and not a series of calls: the daemon can work out everything else
/// about a session by looking at the phone, but it cannot know what these
/// settings were BEFORE DeX — only this side kept that. So it is armed with
/// this exact line (see `wm::WmClient::arm`), which is why the output stays one
/// line with no quotes and no newlines in it.
pub fn undo_globals_script(app: &tauri::AppHandle, serial: &str) -> String {
    let saved = load_restore_map(app).remove(&restore_key(app, serial)).unwrap_or_default();
    let mut out = String::new();
    for key in DESKTOP_GLOBALS {
        match saved.get(key).and_then(|v| restorable(v)) {
            Some(v) => out.push_str(&format!("settings put global {key} {v}; ")),
            None => out.push_str(&format!("settings delete global {key}; ")),
        }
    }
    // Missing row = delete, which is also what a snapshot taken before this key
    // existed should do — see the note on [`TOUCH_GLOBAL`].
    match saved.get(TOUCH_GLOBAL).and_then(|v| restorable(v)) {
        Some(v) => out.push_str(&format!("settings put global {TOUCH_GLOBAL} {v}; ")),
        None => out.push_str(&format!("settings delete global {TOUCH_GLOBAL}; ")),
    }
    out.push_str(&undo_perf_globals_script(&saved));
    // Carried by the same string, so a pulled cable puts the pointer speed back
    // too: the daemon's watchdog is armed with this line, and it is the only
    // thing that knows what the speed was before DeX.
    out.push_str(&undo_pointer_speed_script(&saved));
    out
}

/// The animation scales half of the undo, off an already-loaded snapshot.
///
/// Only touches a key the snapshot has a ROW for — the missing-key case is not
/// "it was unset", it is "this snapshot was taken before the app knew about
/// these keys", and a phone whose owner runs at 0.5x animations must not have
/// that deleted by a desktop session that never touched it. The four in
/// [`DESKTOP_GLOBALS`] can treat missing as unset because they are written on
/// every single prepare; these are written only while Reduce quality is on.
///
/// Runs on every exit regardless of whether the mode was ever switched on this
/// session — writing a value the phone already holds costs nothing, and it is
/// what puts the animations back after a session that died with the mode on.
fn undo_perf_globals_script(saved: &HashMap<String, String>) -> String {
    let mut out = String::new();
    for key in PERF_GLOBALS {
        let Some(before) = saved.get(key) else {
            continue;
        };
        match restorable(before) {
            Some(v) => out.push_str(&format!("settings put global {key} {v}; ")),
            None => out.push_str(&format!("settings delete global {key}; ")),
        }
    }
    out
}

/// The same undo for a caller that only has the serial — the request pump,
/// when "Reduce quality" is switched back off mid-session.
pub fn undo_perf_globals(app: &tauri::AppHandle, serial: &str) -> String {
    undo_perf_globals_script(&load_restore_map(app).remove(&restore_key(app, serial)).unwrap_or_default())
}

/// Make sure this phone's snapshot has a row for each of [`PERF_GLOBALS`]
/// before any of them is written, and answer with the script that switches
/// the animations off.
///
/// `adb_prepare_desktop` already records all of them at session start, so this
/// is normally a read that changes nothing. It exists for the phone whose
/// snapshot predates this setting — an upgrade over a session that ended
/// badly, whose stored entry still has only the original four keys. Without
/// it, that phone would turn its animations off with nothing on file that
/// knows how to turn them back on.
///
/// Only ever ADDS rows. Overwriting one would record the zeros we are about to
/// write as the values to restore, which is the one way to make an undo a
/// permanent change.
pub fn arm_perf_globals(app: &tauri::AppHandle, serial: &str) -> String {
    let key = restore_key(app, serial);
    let saved = load_restore_map(app).remove(&key).unwrap_or_default();
    if PERF_GLOBALS.iter().any(|k| !saved.contains_key(*k)) {
        let now = read_desktop_globals(app, serial);
        change_restore_map(app, |map| {
            let entry = map.entry(key).or_default();
            for key in PERF_GLOBALS {
                if entry.contains_key(key) {
                    continue;
                }
                let before = now.get(key).cloned().unwrap_or_default();
                log::info!("remembering {key}={before} on {serial} before Reduce quality");
                entry.insert(key.to_string(), before);
            }
        });
    }
    perf_globals_script()
}

/// Undo the phone-side half of a desktop session.
///
/// Two adb round trips, not a dozen: the accessibility list has to be read
/// before it can be rewritten, and everything else goes down as one chained
/// shell command. Called from the app-exit path too, where each extra call is
/// another chance to hang on a phone that is already gone.
///
/// This is the path that runs when the PC is still attached. When the cable is
/// pulled instead, none of it can run, and the daemon's dead-man switch does
/// the same work on the device — see `WmDaemon.watchdog`.
pub fn restore_phone(app: &tauri::AppHandle, serial: &str) {
    log::info!("── exiting DeX on {serial}: putting the phone back ──");

    // 0. the phone's own panel, if the taskbar's tile left it dark. Ahead of everything
    //    else because step 4 kills the daemon, the call needs the daemon's authority, and
    //    ART does not run shutdown hooks on SIGTERM — once that process is gone nothing on
    //    the device can undo it, and the user is left pressing power twice at a phone that
    //    looks broken.
    let wm = crate::wm::WmClient::for_serial(serial);
    if wm.restore_screen() {
        log::info!("{serial}: the phone's own screen was off — turned back on");
    }
    // 0b. the media-route pin, for the same reason and under the same
    //     deadline: it is desktop policy set with the daemon's authority, and
    //     step 4 is about to take that authority away. Left in place it would
    //     overrule the phone's own output switcher long after DeX is gone.
    if wm.clear_audio_route() {
        log::info!("{serial}: the media-output pin was cleared");
    }
    // 0c. the desktop's refresh rate (doc/refresh-rate.md), by the same authority and
    //     before the same deadline. Left behind, it would end at the phone's next change
    //     of policy anyway; given back here, the phone's own panel is its own at once.
    match wm.release_refresh() {
        Ok(true) => log::info!("{serial}: the refresh rate held for the desktop was given back"),
        Ok(false) => {}
        Err(why) => log::warn!(
            "{serial}: the refresh rate held for the desktop could not be given back ({why}) \
             — it ends at the phone's next change of display policy"
        ),
    }

    let services = run_adb_timeout(
        app,
        &[
            "-s",
            serial,
            "shell",
            "settings get secure enabled_accessibility_services",
        ],
        RESTORE_TIMEOUT,
    )
    .unwrap_or_default();
    let remaining = without_caption_service(&services);

    // 1. the display profile, back to whatever it was before the first launch.
    let mut script = undo_globals_script(app, serial);

    // 2. the caption service. With nothing else in the list the master switch
    //    goes off too, which is the state a phone that never ran DeX is in.
    if remaining.is_empty() {
        script.push_str(
            "settings delete secure enabled_accessibility_services; \
             settings put secure accessibility_enabled 0; ",
        );
    } else {
        script.push_str(&format!(
            "settings put secure enabled_accessibility_services '{remaining}'; "
        ));
    }

    // 2b. notification access, but ONLY when this app is what turned it on.
    //
    //     The launcher runs standalone on the phone, where the user grants this
    //     themselves on the phone's own screen — and that grant is for the
    //     desktop they use without a PC. Revoking it here because a cable was
    //     unplugged would take away something we never gave, every session.
    //     `enable_notification_listener` records which case this is.
    //
    //     `disallow_listener` rather than a rewrite of
    //     `enabled_notification_listeners`, so the user's own listeners (a
    //     watch companion, a car head unit) are untouched by construction and
    //     the undo costs no extra read. On a build with no such verb it prints
    //     a usage line and changes nothing — the same outcome as the grant
    //     never having landed.
    if notification_grant_is_ours(app, serial) {
        script.push_str(&format!(
            "cmd notification disallow_listener {NOTIFICATION_LISTENER_COMPONENT}; "
        ));
    }

    // 3. the app-ops, the widget-bind whitelist and the cable-pulled undo's
    //    WRITE_SECURE_SETTINGS we granted over adb without ever asking the
    //    user. Widgets already bound stay bound — revokebind only closes the
    //    door on silent NEW binds, and the next session's deploy opens it again.
    script.push_str(&format!(
        "appops set {LAUNCHER_PACKAGE} SYSTEM_ALERT_WINDOW default; \
         appops set {LAUNCHER_PACKAGE} ACCESS_RESTRICTED_SETTINGS default; \
         cmd appwidget revokebind --package {LAUNCHER_PACKAGE} --user 0; "
    ));
    //    What goes on on the phone without this computer, remote access and
    //    the phone's texts in its Linux, as the phone reports it: read once for
    //    the three things below that they need ([`taken_back`]).
    let phone = crate::remote::phone_remote_status(app, serial);
    let stays_on = phone.as_ref().map_or(true, |a| a.enabled || a.texts);
    if phone.is_none() {
        log::warn!("{serial}: could not read remote access — keeping what it needs");
    }
    let power_ours = power_exemption_is_ours(app, serial);
    let taken = taken_back(phone.as_ref(), post_notifications_grant_is_ours(app, serial), power_ours);
    if taken.secure_settings {
        script.push_str(&format!(
            "pm revoke {LAUNCHER_PACKAGE} android.permission.WRITE_SECURE_SETTINGS; "
        ));
    } else {
        log::info!("{serial}: the launcher keeps WRITE_SECURE_SETTINGS, which it needs without a computer");
    }

    // 3a. the touchpad notification's permission, Android 13 and later — but only
    //     when it was ours to give (grant_post_notifications). A runtime permission's
    //     revoke may end the app's processes; step 5 force-stops them anyway.
    if taken.notifications {
        script.push_str(&format!(
            "pm revoke {LAUNCHER_PACKAGE} android.permission.POST_NOTIFICATIONS; "
        ));
    }

    // 3b. the battery-optimisation exemption, for the same reason: the user
    //     never asked for it, and unlike the app-ops the doze whitelist
    //     SURVIVES A REBOOT — left behind, it would keep a package the phone
    //     no longer runs permanently exempt. The standby bucket is not reset:
    //     the platform re-evaluates it on its own and there is no "unset".
    //     Collected here but run LAST, after step 5's broadcast — see there.
    let mut power_undo = String::new();
    for (op, mode) in background_ops_undo(app, serial, stays_on) {
        power_undo.push_str(&format!("appops set {LAUNCHER_PACKAGE} {op} {mode}; "));
    }
    // …but only when it was ours to remove. "Unrestricted" battery that the
    // user chose on the phone is what keeps Remote access alive with no PC
    // around, and taking it away because a cable came out would end that.
    // Remote access being ON counts as that choice too, and so do the texts in
    // Linux: switching remote access on during a session never shows the
    // phone's own battery prompt (the session's exemption is already in
    // place), so without this the first unplug would quietly take away what
    // the user had just asked for.
    if taken.power {
        power_undo.push_str(&format!(
            "dumpsys deviceidle whitelist -{LAUNCHER_PACKAGE}; "
        ));
    } else if power_ours {
        log::info!("{serial}: remote access or the texts in Linux are on — keeping the battery exemption they need");
    } else {
        log::info!("{serial}: battery exemption was the user's own — left in place");
    }

    // 4. the shell-uid window daemon. `[W]mDaemon` and not `WmDaemon`: -f
    //    matches whole command lines, and this script IS a command line
    //    containing that word — the plain spelling makes the shell kill itself
    //    partway through the undo. The bracket never matches itself.
    script.push_str("pkill -f '[W]mDaemon'; ");

    // 4b. any scrcpy server still running ON THE PHONE.
    //
    //     The virtual display belongs to this process, not to the PC one, so
    //     killing scrcpy.exe does not necessarily take the display with it — and a
    //     PC app that was killed rather than closed never even asks. Observed on
    //     SM-S938B: the app had been shut for 19 hours and display 40 was still
    //     there, still hosting a resumed LauncherActivity, which held
    //     `topDisplayFocusedRootTask` for the WHOLE DEVICE. Android sends a
    //     brand-new task to the top-focused display area when the launch does not
    //     pin one, so every app the user opened fresh on the phone went to a
    //     display nothing was rendering any more. Apps already running were fine,
    //     because those are found by task lookup on display 0 first.
    //
    //     Only `.Server` is killed: scrcpy's own `CleanUp` process is what puts
    //     the phone's settings back when the server dies, so it must outlive it.
    //     Bracketed for the same reason as the daemon above. And only one of a
    //     desktop, an app's window or their sound: the phone's own screen in a
    //     window has no display to leave behind, and stays open (scrcpy.rs).
    script.push_str(&format!("pkill -f '{}'; ", crate::scrcpy::OUR_SERVERS));

    // 5. the launcher, and the phone's own home screen in front. Killing the
    //    launcher is what actually releases top-display focus — an empty virtual
    //    display does not hold it, a resumed home activity on one does.
    //
    //    The force-stop takes Linux's Remote access down with everything else,
    //    and the broadcast right behind it is what brings it back — for a phone
    //    whose user switched it on, and nothing at all for any other. 0x20 is
    //    FLAG_INCLUDE_STOPPED_PACKAGES (a force-stopped package is skipped by
    //    broadcasts otherwise), 0x10000000 FLAG_RECEIVER_FOREGROUND. A launcher
    //    from before Remote access has no such receiver, and the broadcast is
    //    then simply delivered to no one.
    //
    //    The same broadcast picks up a Linux install the force-stop (or the
    //    POST_NOTIFICATIONS revoke in 3a, which kills the app as well) cut off:
    //    its long steps outlast many sessions, and this used to kill whichever
    //    one was running, for the next session to begin it again. Starting it
    //    from a broadcast means starting a foreground service from the
    //    background, which Android allows a battery-exempt app — so 3b's undo
    //    runs only after this. `am broadcast` returns once the receiver has run,
    //    and a service started by then is not stopped by the exemption going.
    //    Nor does the run need the exemption after its start: LinuxService
    //    holds a partial wake lock while the setup runs, and Doze leaves those
    //    alone for an app in foreground-service state.
    script.push_str(&format!(
        "am force-stop {LAUNCHER_PACKAGE}; \
         am broadcast -n {LAUNCHER_PACKAGE}/.RemoteResumeReceiver \
         -a {REMOTE_RESUME_ACTION} -f 0x10000020 >/dev/null 2>&1; \
         input keyevent KEYCODE_HOME; "
    ));
    script.push_str(&power_undo);

    let undone = match run_adb_timeout(app, &["-s", serial, "shell", &script], RESTORE_TIMEOUT) {
        Ok(_) => {
            log::info!("{serial} is back to a plain phone");
            true
        }
        Err(e) => {
            log::warn!(
                "{serial}: the desktop profile could not be fully undone ({e}) — \
                 the recorded original values are kept for the next attempt"
            );
            false
        }
    };

    // The snapshot is only forgotten once it has actually been applied. An adb
    // that was not there (the phone unplugged, the app exiting) would otherwise
    // lose the original values for good, and the profile would stay on the
    // phone with nothing left that knows how to take it off.
    if undone {
        let key = restore_key(app, serial);
        let identities = load_identities(app);
        change_restore_map(app, |map| {
            // The phone's record, and any left under another of its serials from
            // before records were kept by phone: it is back to how it was, and
            // none of them describes it any more. But for what was left on the
            // phone on purpose, which is still to be taken back one day.
            let left = map.get(&key).map(|saved| records_left(saved, taken, !stays_on)).unwrap_or_default();
            map.retain(|k, _| k != &key && k != serial && identities.get(k) != Some(&key));
            if !left.is_empty() {
                map.insert(key, left);
            }
        });
    }

    let forward = format!("tcp:{}", crate::wm::host_port(serial));
    let _ = run_adb_timeout(
        app,
        &["-s", serial, "forward", "--remove", &forward],
        RESTORE_TIMEOUT,
    );
    // Same for the file service's reverse. Left behind it would point the
    // phone at a port this process no longer owns.
    let reverse = format!("tcp:{}", crate::files::DEVICE_PORT);
    let _ = run_adb_timeout(
        app,
        &["-s", serial, "reverse", "--remove", &reverse],
        RESTORE_TIMEOUT,
    );
}

#[tauri::command(async)]
pub fn adb_reboot(app: tauri::AppHandle, serial: String) -> Result<String, String> {
    log::info!("rebooting {serial} at the user's request");
    run_adb(&app, &["-s", &serial, "reboot"])
}

/// `adb connect <ip[:port]>` — wireless debugging. adb reports failures on
/// stdout with exit code 0, so sniff the message.
#[tauri::command(async)]
pub fn adb_connect(app: tauri::AppHandle, address: String) -> Result<String, String> {
    let addr = address.trim();
    // `_` and `.` are allowed because this also accepts an mDNS service name
    // ("adb-R5CT30…-vWgJpq._adb-tls-connect._tcp"), which adb resolves itself;
    // rejecting the underscore turned every paired phone into "invalid
    // address".
    if addr.is_empty()
        || !addr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_'))
    {
        return Err("invalid address".into());
    }
    let out = run_adb(&app, &["connect", addr])?;
    let lower = out.to_lowercase();
    if lower.contains("cannot") || lower.contains("failed") || lower.contains("unable") {
        Err(out)
    } else {
        Ok(out)
    }
}

pub const LAUNCHER_PACKAGE: &str = "com.ccrstech.openandroiddex.launcher";
/// RemoteResumeReceiver's action: "bring Remote access back if it was on".
pub const REMOTE_RESUME_ACTION: &str = "com.ccrstech.openandroiddex.launcher.remote.RESUME";
pub const LAUNCHER_COMPONENT: &str =
    "com.ccrstech.openandroiddex.launcher/.LauncherActivity";

/// True when an `adb install` failure is a signing-key conflict — the device
/// already has this package signed by a *different* key, so the framework
/// refuses the update. No install flag can override this; the old copy has to
/// go first.
fn is_signature_conflict(err: &str) -> bool {
    let e = err.to_uppercase();
    e.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE")
        || e.contains("INCONSISTENT_CERTIFICATES")
        || e.contains("SIGNATURES DO NOT MATCH")
}

/// True when an `adb install` failure is the device refusing to go backwards:
/// the copy on the phone has a higher versionCode than the APK being pushed.
///
/// Reachable only since the launcher's versionCode started tracking the
/// release version (openandroiddex-launcher/app/build.gradle). It was pinned
/// at 2 for every build ever made, so no install could be a downgrade and
/// every one was accepted. Now a developer on an older checkout -- or anyone
/// rolling back to a previous release -- is pushing a lower number at a phone
/// that already has a higher one.
fn is_version_downgrade(err: &str) -> bool {
    err.to_uppercase().contains("INSTALL_FAILED_VERSION_DOWNGRADE")
}

/// True when the PHONE refused the install outright, rather than the framework
/// rejecting anything about the APK: an OEM policy that blocks whatever
/// arrives over USB.
///
/// MIUI is the one people actually hit. Its PackageManagerServiceInjector
/// answers uid 2000 -- the adb shell user -- with INSTALL_FAILED_USER_RESTRICTED,
/// and it does so by launching its own confirmation dialog
/// (com.miui.permcenter.install.AdbInstallActivity) and then dismissing it
/// again about 80 ms later. So the failure reads "Install canceled by user"
/// with nobody having touched the phone, which is the single most misleading
/// error in this whole path: measured on a Redmi Note 7, MIUI 12.5.1.
///
/// INSTALL_CANCELED_BY_USER is grouped in deliberately. It is what a real
/// person pressing "Cancel" produces too, and the guidance -- allow the
/// install on the phone -- is the same either way.
///
/// Nothing on this side can override it. No install flag, no uninstall-first
/// retry: the switch is on the phone, so the only useful thing to do is say
/// which switch.
fn is_install_restricted(err: &str) -> bool {
    let e = err.to_uppercase();
    e.contains("INSTALL_FAILED_USER_RESTRICTED") || e.contains("INSTALL_CANCELED_BY_USER")
}

/// What to tell someone whose phone refused the install.
///
/// The FIRST LINE has to stand on its own: the UI puts it in a one-line status
/// row and only the rest goes to the block underneath, which is a `<pre>` and
/// keeps the line breaks. Hence the blank line after it, and hence no wrapping
/// mid-sentence in the opening.
///
/// Both vendors are named without probing the phone for its brand. This is an
/// error path, an extra `getprop` round trip is one more thing to fail, and a
/// person reading it can tell which half is theirs.
///
/// The raw error is kept at the end, like the other guidance messages here:
/// the guidance is for the user, the tail is for the bug report.
fn install_restricted_help(err: &str) -> String {
    format!(
        "The phone refused to install the DeX launcher.\n\
         \n\
         This is the phone's own security policy blocking apps that arrive over USB — \
         not a problem with this app, the APK or the cable. Allow it on the phone:\n\
         \n\
         Xiaomi / Redmi / POCO (MIUI)\n\
         \x20 Settings → Additional settings → Developer options\n\
         \x20   • Install via USB — turn ON\n\
         \x20   • USB debugging (Security settings) — turn ON\n\
         \x20 Both are greyed out until a Mi account is signed in on the phone\n\
         \x20 (Settings → Mi Account), with internet available to verify it.\n\
         \n\
         Huawei / Honor\n\
         \x20 Settings → System → Developer options → Allow ADB install\n\
         \n\
         If a dialog flashed up on the phone and closed by itself, that is exactly \
         this setting — the phone cancelled on your behalf. Turn it on and reconnect; \
         no reboot needed.\n\
         \n\
         {err}"
    )
}

/// `adb install`, normalising the two ways it reports a rejected install.
/// `how` is its flags: [`ITS_PLACE`], or [`OVER_AN_OLDER`].
fn install_apk(app: &impl HasAdb, serial: &str, how: &[&str], apk: &str) -> Result<(), String> {
    let line: Vec<&str> = ["-s", serial, "install"].iter().chain(how).copied().chain([apk]).collect();
    match run_adb_timeout(app, &line, INSTALL_TIMEOUT) {
        Err(e) => Err(e),
        // Modern adb exits non-zero ("adb: failed to install …"), but it also
        // has a long history of printing `Failure [INSTALL_FAILED_…]` on
        // *stdout* with exit code 0. Treating only the exit code as truth makes
        // a failed install look like a success, and the real error then
        // surfaces much later as a missing launcher, so check the text as well.
        Ok(out) if out.contains("Failure [") || out.contains("failed to install") => Err(out),
        Ok(_) => Ok(()),
    }
}

/// The launcher this build ships with, whatever is there.
///
/// `-d` is INSTALL_ALLOW_DOWNGRADE. The desktop always deploys the launcher it
/// ships with (see the "always reinstall" note at the call site), so a phone
/// holding a newer launcher than this build has to yield to it -- otherwise
/// running an older release after a newer one fails with nothing but a pm
/// error code to go on. Not every framework honours the flag, which is what
/// is_version_downgrade above is for.
const ITS_PLACE: [&str; 2] = ["-r", "-d"];
/// Never over a newer one, for what is not worth taking anything back for.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const OVER_AN_OLDER: [&str; 1] = ["-r"];

/// Install the bundled launcher, recovering from a signing-key conflict by
/// removing the incompatible copy first.
///
/// This is not an edge case, it is the normal upgrade path. The launcher ships
/// as an `assembleDebug` build, so it is signed with whatever
/// `~/.android/debug.keystore` the building machine had — a key the Android
/// Gradle Plugin generates on demand. A CI runner is a fresh machine every
/// time, so *every release carries a different signature*, and so does every
/// developer's local build. Any device that already has the launcher on it
/// therefore rejects the next one with INSTALL_FAILED_UPDATE_INCOMPATIBLE, and
/// the desktop never comes up.
///
/// Uninstalling drops the launcher's own preferences with it. That is the only
/// available trade: Android offers no way to re-sign an installed package, and
/// a desktop that cannot start is worse than one that forgets its settings.
fn install_launcher(app: &tauri::AppHandle, serial: &str, apk: &str) -> Result<(), String> {
    let installed = install_launcher_once(app, serial, apk);
    if installed.is_ok() {
        // "Send to computer" looks at the new launcher once: its share entry may be had now.
        crate::send::launcher_installed(serial);
        // And so does the card of the texts, which may have found one there that is none of this computer's.
        crate::phonelink::look_again(app, serial);
    }
    installed
}

fn install_launcher_once(app: &tauri::AppHandle, serial: &str, apk: &str) -> Result<(), String> {
    let err = match install_apk(app, serial, &ITS_PLACE, apk) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };

    // Checked before the recoverable ones because it is NOT recoverable: the
    // package is not the problem, so uninstalling it and trying again just
    // reaches the same failure more slowly, having lost the user's settings on
    // the way.
    if is_install_restricted(&err) {
        return Err(install_restricted_help(&err));
    }

    let reason = if is_signature_conflict(&err) {
        "signed with a different key"
    } else if is_version_downgrade(&err) {
        // `-d` above should already have covered this; a framework that
        // ignores the flag leaves removal as the only way through.
        "newer than the one this build ships"
    } else {
        return Err(err);
    };
    log::warn!(
        "{LAUNCHER_PACKAGE}: installed copy is {reason} — \
         uninstalling it so the bundled launcher can take its place \
         (its settings are lost). Original error: {err}"
    );

    // Plain `adb uninstall` removes the package for every user it is installed
    // for, which is what we want. It fails when the package only exists in a
    // secondary profile the shell user cannot reach implicitly (Samsung's
    // Secure Folder is the common one here), so fall back to naming user 0
    // explicitly before giving up.
    let removed = run_adb(app, &["-s", serial, "uninstall", LAUNCHER_PACKAGE])
        .map(|o| o.contains("Success"))
        .unwrap_or(false)
        || run_adb(
            app,
            &[
                "-s",
                serial,
                "shell",
                &format!("pm uninstall --user 0 {LAUNCHER_PACKAGE}"),
            ],
        )
        .map(|o| o.contains("Success"))
        .unwrap_or(false);

    if !removed {
        return Err(format!(
            "The phone has an incompatible copy of {LAUNCHER_PACKAGE} that could not be \
             removed automatically. Uninstall \"Open Android DeX\" on the phone \
             (including from Secure Folder or any work profile) and reconnect.\n\n{err}"
        ));
    }

    // Retry once. A second signature conflict means something put the package
    // back — a work-profile clone or an app-cloning feature — and looping would
    // not help, so report it with the same guidance.
    install_apk(app, serial, &ITS_PLACE, apk).map_err(|e| {
        if is_signature_conflict(&e) {
            format!(
                "{LAUNCHER_PACKAGE} was removed but the install still conflicts — another \
                 profile on the phone likely holds a copy. Uninstall \"Open Android DeX\" \
                 everywhere (work profile, Secure Folder) and reconnect.\n\n{e}"
            )
        } else {
            e
        }
    })
}

/// The bundled launcher's SHA-256, hex, worked out once per build of it.
pub(crate) fn bundled_apk_sha256(apk: &std::path::Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    static CACHE: std::sync::Mutex<Option<(u64, std::time::SystemTime, String)>> = std::sync::Mutex::new(None);
    let meta = std::fs::metadata(apk).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok()?);
    let mut cache = CACHE.lock().unwrap();
    if let Some((l, m, hex)) = cache.as_ref() {
        if *l == len && *m == modified {
            return Some(hex.clone());
        }
    }
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(apk).ok()?, &mut hasher).ok()?;
    let hex = format!("{:x}", hasher.finalize());
    *cache = Some((len, modified, hex.clone()));
    Some(hex)
}

/// This build's launcher on the phone, for something of its own the computer's
/// windows of the phone's apps ask for — the phone's screen as their touchpad
/// (apps/pad.rs) — where no desktop has put it there. Installed only if the
/// phone's is not this build, and never while its Linux is running: an install
/// stops the package, and that Linux with it.
pub(crate) fn ensure_launcher(app: &tauri::AppHandle, serial: &str) -> Result<(), String> {
    ensure_launcher_with(
        app,
        serial,
        "the phone's touchpad",
        "Close Linux on your phone first: setting up the touchpad would end it.",
        "The touchpad couldn't be set up",
    )
}

/// The same, for the phone's screen as a game controller: More's "Use phone
/// as game controller", pressed by a person (apps/controller.rs).
pub(crate) fn ensure_launcher_for_controller(app: &tauri::AppHandle, serial: &str) -> Result<(), String> {
    ensure_launcher_with(
        app,
        serial,
        "the phone's game controller",
        "Close Linux on your phone first: setting up the game controller would end it.",
        "The game controller couldn't be set up",
    )
}

/// The same, for "Send to computer"'s entry in the phone's share menu: the
/// Photos tab's Set it up / Update it, pressed by a person (send/mod.rs).
pub(crate) fn ensure_launcher_for_send(app: &tauri::AppHandle, serial: &str) -> Result<(), String> {
    ensure_launcher_with(
        app,
        serial,
        "Send to computer",
        "Close Linux on your phone first: updating Open Android DeX there would end it.",
        "Open Android DeX couldn't be put on your phone",
    )
}

/// The same, for the phone's texts in its Linux (phonelink), pressed by a
/// person. Its card has words of its own for each way this can go, so it gets
/// the reason and not a sentence, and `asks` when the phone asks its owner.
///
/// Two things are done only after the person has said yes to them there.
/// `linux_may_end`: the update goes on over a running Linux. `other_copy_goes`:
/// a copy an update cannot replace is taken off first, as the desktop's start
/// does ([`install_launcher`]), and a Linux inside it goes with it. Without
/// that yes, such a copy stays and the reason is [`InstallNo::OtherCopy`].
pub(crate) fn ensure_launcher_for_texts(
    app: &tauri::AppHandle,
    serial: &str,
    linux_may_end: bool,
    other_copy_goes: bool,
    asks: impl FnOnce() + Send + 'static,
) -> Result<(), NotPut> {
    let install = if other_copy_goes { install_launcher } else { install_launcher_over_ours };
    put_launcher_when(app, serial, "text messages in Linux", linux_may_end, install, asks)
}

/// The bundled launcher over any copy an update can replace, and otherwise nothing.
fn install_launcher_over_ours(app: &tauri::AppHandle, serial: &str, apk: &str) -> Result<(), String> {
    install_apk(app, serial, &ITS_PLACE, apk)?;
    crate::send::launcher_installed(serial);
    Ok(())
}

/// [`ensure_launcher`]'s body: `what` it is for, in the log; `linux`, the
/// sentence while the phone's Linux runs; `failed`, how a failure starts.
fn ensure_launcher_with(app: &tauri::AppHandle, serial: &str, what: &str, linux: &str, failed: &str) -> Result<(), String> {
    put_launcher(app, serial, what, install_launcher, phone_asks(app, serial)).map_err(|e| e.said(linux, failed))
}

/// Why the launcher is not on the phone, or not this build's.
pub(crate) enum NotPut {
    /// This copy of the app came without it.
    NoApk,
    /// Its Linux is running, which an install would end.
    LinuxRuns,
    /// The phone has a question for its owner, and no answer yet, or a no.
    Asked,
    /// What adb said.
    Failed(String),
}

impl NotPut {
    /// For the person: `linux`, the sentence while the phone's Linux runs;
    /// `failed`, how a failure starts.
    pub(crate) fn said(self, linux: &str, failed: &str) -> String {
        match self {
            NotPut::NoApk => "This copy of Open Android DeX has no phone app to install.".into(),
            NotPut::LinuxRuns => linux.into(),
            NotPut::Asked => "Your phone is asking about installing Open Android DeX. Answer it on the phone, then try again.".into(),
            NotPut::Failed(e) => not_installed(&e, failed),
        }
    }

    /// The phone itself said no: it will say so again, whatever the way to it.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub(crate) fn is_the_phones_no(&self) -> bool {
        match self {
            NotPut::Asked => true,
            NotPut::Failed(e) => e.contains("INSTALL_") || e.contains("Failure ["),
            NotPut::NoApk | NotPut::LinuxRuns => false,
        }
    }
}

/// This build's launcher on the phone, by `install`, unless it is there
/// already; `what` it is for, in the log. `asks` is called if the phone puts a
/// question about it to its owner.
pub(crate) fn put_launcher<A: HasAdb>(
    app: &A,
    serial: &str,
    what: &str,
    install: impl Fn(&A, &str, &str) -> Result<(), String>,
    asks: impl FnOnce() + Send + 'static,
) -> Result<(), NotPut> {
    put_launcher_when(app, serial, what, false, install, asks)
}

/// Putting the launcher on a phone, and starting it anew there, one at a time:
/// a desktop opens by itself as a phone is plugged in, and somebody switches
/// its texts on in Linux a few seconds later. Side by side, the second install
/// ends what the first had just started, and the desktop's start ends a setup
/// of Linux that has just begun. One after the other, the second finds the
/// launcher there and leaves it alone.
#[derive(Default)]
struct LauncherTurn {
    held: std::sync::Mutex<()>,
    /// Whether the phone has asked its owner about the install whoever holds it is at.
    asked: std::sync::Mutex<Arc<AtomicBool>>,
}

impl LauncherTurn {
    /// Waits for it. An install in front of this one may be waiting for the
    /// phone's owner, minutes on end, and says so only where it was started: a
    /// desktop that opens says nothing on the card of the texts, and the other
    /// way round. So whoever waits calls its own `asks` as well.
    fn wait(&self, asks: impl FnOnce()) -> std::sync::MutexGuard<'_, ()> {
        let mut asks = Some(asks);
        loop {
            match self.held.try_lock() {
                Ok(turn) => return turn,
                Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {}
            }
            if self.asked.lock().unwrap().load(Ordering::SeqCst) {
                if let Some(asks) = asks.take() {
                    asks();
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
    }

    /// For the one that holds it, before its install: what its watch sets. A
    /// new one each time, so that a watch that comes late says nothing of the next.
    fn asks_nothing_yet(&self) -> Arc<AtomicBool> {
        let asked = Arc::new(AtomicBool::new(false));
        *self.asked.lock().unwrap() = asked.clone();
        asked
    }
}

fn launcher_turn(serial: &str) -> Arc<LauncherTurn> {
    static TURNS: std::sync::Mutex<Option<HashMap<String, Arc<LauncherTurn>>>> = std::sync::Mutex::new(None);
    // The phone itself, where the list knows it: it may be here by its cable and over Wi-Fi at once.
    let known = props_cache().lock().unwrap().get(serial).and_then(|p| p.hardware_serial.clone());
    let phone = known.unwrap_or_else(|| serial.to_string());
    TURNS.lock().unwrap().get_or_insert_with(HashMap::new).entry(phone).or_default().clone()
}

/// [`put_launcher`], which with `linux_may_end` goes on over a running Linux:
/// somebody was asked, and said that it may close.
fn put_launcher_when<A: HasAdb>(
    app: &A,
    serial: &str,
    what: &str,
    linux_may_end: bool,
    install: impl Fn(&A, &str, &str) -> Result<(), String>,
    asks: impl FnOnce() + Send + 'static,
) -> Result<(), NotPut> {
    let apk = app.adb_folder().map_err(NotPut::Failed)?.join("openandroiddex-launcher.apk");
    if !apk.exists() {
        return Err(NotPut::NoApk);
    }
    let turn = launcher_turn(serial);
    let mut asks = Some(asks);
    let _turn = turn.wait(|| {
        if let Some(asks) = asks.take() {
            asks();
        }
    });
    let (this_build, linux_running) = installed_launcher(app, serial, &apk);
    if this_build {
        return Ok(());
    }
    if linux_running && !linux_may_end {
        return Err(NotPut::LinuxRuns);
    }
    log::info!("installing {} for {what}", apk.display());
    let (done, asked) = (Arc::new(AtomicBool::new(false)), turn.asks_nothing_yet());
    watch_for_install_prompt(app, serial, done.clone(), asked.clone(), move || {
        if let Some(asks) = asks {
            asks();
        }
    });
    let installed = install(app, serial, &apk.to_string_lossy());
    done.store(true, Ordering::SeqCst);
    turn.asks_nothing_yet();
    installed.map_err(|e| {
        log::warn!("{LAUNCHER_PACKAGE} did not install for {what}: {e}");
        if asked.load(Ordering::SeqCst) { NotPut::Asked } else { NotPut::Failed(e) }
    })
}

/// [`put_launcher`]'s `install` for what the phone can do without: over an
/// older launcher, or where there is none, and otherwise nothing. The desktop
/// takes away a copy with another key, and its settings with it, because it
/// does not open without its own ([`install_launcher`]); a window of the
/// phone's screen is not worth that.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn install_over(app: &impl HasAdb, serial: &str, apk: &str) -> Result<(), String> {
    install_apk(app, serial, &OVER_AN_OLDER, apk)
}

/// Whether the launcher is at something on the phone that an install would
/// end: its Linux, a desktop, whatever it shows a notice for (a transfer,
/// remote access), or being looked at. A phone that does not answer is taken
/// for a busy one.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn launcher_at_work(app: &impl HasAdb, serial: &str) -> bool {
    let ask = format!(
        "{}; pgrep -f '[W]mDaemon' >/dev/null && echo busy; \
         dumpsys activity services {LAUNCHER_PACKAGE} | grep -q isForeground=true && echo busy; \
         dumpsys activity activities | grep ResumedActivity | grep -q {LAUNCHER_PACKAGE}/ && echo busy; \
         echo asked",
        linux_runs()
    );
    let quiet = |said: String| said.contains("asked") && !said.contains("busy") && !said.contains(LINUX_RUNS);
    !run_adb_quiet(app, &["-s", serial, "shell", &ask]).is_ok_and(quiet)
}

/// What [`linux_runs`] prints.
const LINUX_RUNS: &str = "linux-running";

/// For the phone's shell: says so where the launcher's Linux is running, or is
/// being set up. Its service is started then. That its process is there says
/// less: the launcher's end of the texts lives in it as well, and it stays for a
/// while after Linux has ended. Whoever has none was asked to close it. Where
/// Android does not answer about the service, the process counts.
fn linux_runs() -> String {
    format!(
        "pidof {LAUNCHER_PACKAGE}:linux >/dev/null && case \"$(dumpsys activity services {LAUNCHER_PACKAGE}/.LinuxService)\" in \
         *startRequested=true*) echo {LINUX_RUNS};; *'ACTIVITY MANAGER SERVICES'*) ;; *) echo {LINUX_RUNS};; esac"
    )
}

/// What an install failed on, as far as adb's words tell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum InstallNo {
    /// The phone takes no apps from a computer until its owner allows it ([`is_install_restricted`]).
    Restricted,
    /// The phone has no room for it.
    NoRoom,
    /// The copy on the phone is signed with another key: it would have to be taken off first.
    OtherCopy,
    /// It is a newer one, on a phone that does not go back to an older.
    Newer,
    /// Something else.
    Else,
}

pub(crate) fn install_no(err: &str) -> InstallNo {
    if is_install_restricted(err) {
        InstallNo::Restricted
    } else if err.contains("INSUFFICIENT_STORAGE") || err.contains("not enough space") {
        InstallNo::NoRoom
    } else if is_signature_conflict(err) {
        InstallNo::OtherCopy
    } else if is_version_downgrade(err) {
        InstallNo::Newer
    } else {
        InstallNo::Else
    }
}

/// Why the launcher did not install, as the one line a window's note has —
/// `failed`, then why. What adb said is the log's: this computer's path to the
/// APK is in it, and a phone's stack trace, and the desktop's own words for it
/// run to a paragraph.
fn not_installed(err: &str, failed: &str) -> String {
    let why = match install_no(err) {
        InstallNo::Restricted => "your phone doesn't allow installs from a computer (on Xiaomi: Developer options → Install via USB)",
        InstallNo::NoRoom => "your phone is out of space",
        InstallNo::OtherCopy => "uninstall Open Android DeX on your phone, then try again",
        // Not "uninstall it" for a newer one: Linux would go with it, and nothing is wrong with it.
        InstallNo::Newer | InstallNo::Else => {
            return if failed.ends_with("on your phone") { failed.to_string() } else { format!("{failed} on your phone") };
        }
    };
    format!("{failed}: {why}")
}

/// What the phone has of the launcher: whether its installed APK is this very
/// build, and whether its Linux is running. One round trip; any doubt answers
/// no, which is the plain install.
fn installed_launcher(app: &impl HasAdb, serial: &str, apk: &std::path::Path) -> (bool, bool) {
    let out = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            // `; true`: a Linux that is not running fails the `pidof`, and a
            // shell that exits 1 hands back no answer at all.
            &format!("p=$(pm path {LAUNCHER_PACKAGE} | head -n 1) && sha256sum \"${{p#package:}}\"; {}; true", linux_runs()),
        ],
    )
    .unwrap_or_default();
    (same_build(&out, bundled_apk_sha256(apk).as_deref()), out.contains(LINUX_RUNS))
}

/// Whether `sha256sum`'s answer about the installed APK is `bundled`.
fn same_build(sha256sum: &str, bundled: Option<&str>) -> bool {
    let installed = sha256sum.split_whitespace().next().unwrap_or("");
    installed.len() == 64 && bundled == Some(installed)
}

/// The launcher this app brings, by its SHA-256: a phone's texts are started
/// only in a build of it that this computer knows (phonelink).
pub(crate) fn bundled_launcher_sha256(app: &tauri::AppHandle) -> Option<String> {
    bundled_apk_sha256(&app.adb_folder().ok()?.join("openandroiddex-launcher.apk"))
}

/// The launcher's Linux is running on the phone.
pub(crate) fn phone_linux_runs(app: &tauri::AppHandle, serial: &str) -> bool {
    run_adb_quiet(app, &["-s", serial, "shell", &format!("{}; true", linux_runs())]).is_ok_and(|out| out.contains(LINUX_RUNS))
}

/// Packages whose window in front, while the launcher installs, means the
/// phone is waiting on its owner: Google Play Protect's "Send app for a
/// security check?", the package installer's own confirmation, MIUI's
/// "Install via USB". `adb install` waits on them without a word.
const INSTALL_PROMPTS: [&str; 4] = [
    "com.android.vending/",
    "com.google.android.packageinstaller/",
    "com.android.packageinstaller/",
    "com.miui.securitycenter/",
];

/// Tell the window when the phone stops an install to ask its owner
/// something, once: an install held there looks, from this side, like one
/// that hung. Seen on a Galaxy A13 — Play Protect asked about the launcher
/// with nobody at the phone, and the desktop gave up after 45s with "took too
/// long to start" while the answer it was waiting for was on the phone.
fn watch_for_install_prompt(
    app: &impl HasAdb,
    serial: &str,
    done: Arc<AtomicBool>,
    asked: Arc<AtomicBool>,
    asks: impl FnOnce() + Send + 'static,
) {
    let (app, serial) = (app.clone(), serial.to_string());
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        while !done.load(Ordering::SeqCst) {
            let front = run_adb_quiet(&app, &["-s", &serial, "shell", "dumpsys window | grep -m1 mCurrentFocus"])
                .unwrap_or_default();
            if INSTALL_PROMPTS.iter().any(|p| front.contains(p)) && !done.load(Ordering::SeqCst) {
                log::warn!("{serial}: the phone is asking its owner about the install — {}", front.trim());
                asked.store(true, Ordering::SeqCst);
                asks();
                return;
            }
            thread::sleep(Duration::from_secs(2));
        }
    });
}

/// The phone's question, told to the main window's page.
fn phone_asks(app: &tauri::AppHandle, serial: &str) -> impl FnOnce() + Send + 'static {
    let (app, serial) = (app.clone(), serial.to_string());
    move || {
        let _ = app.emit("launch:phone-asks", serde_json::json!({ "serial": serial }));
    }
}

/// Install (or update) the bundled Open Android DeX launcher APK and start
/// it on the given display.
///
/// `resume`: the desktop is being set up again around a launcher that is
/// still running — the phone undid the session while the cable was out and
/// left the launcher alone because its Linux was running (WmDaemon.cleanup).
/// Nothing is installed and nothing is force-stopped, either of which would
/// end that Linux; everything else the deploy grants and starts, it grants
/// and starts again.
#[tauri::command(async)]
pub fn adb_start_launcher(
    app: tauri::AppHandle,
    serial: String,
    display_id: i32,
    resume: Option<bool>,
) -> Result<String, String> {
    let mut resume = resume.unwrap_or(false);
    log::info!(
        "── deploy launcher on {serial}, display {display_id}{} ──",
        if resume { " (resuming around the running launcher)" } else { "" }
    );
    let deploy_started = Instant::now();
    let apk = bin_dir(&app)?.join("openandroiddex-launcher.apk");
    if !apk.exists() {
        log::error!("launcher APK missing from the bundle: {}", apk.display());
        return Err("bundled openandroiddex-launcher.apk not found".into());
    }
    let turn = launcher_turn(&serial);
    let _turn = turn.wait(phone_asks(&app, &serial));
    let (this_build, linux_running) = if resume { (false, false) } else { installed_launcher(&app, &serial, &apk) };
    // Installing the same APK again would stop the package — `install -r`
    // does — and its Linux with it, for nothing: a dev app restarting, or a
    // launch after one that failed, would end a session someone is in.
    if !resume && this_build && linux_running {
        log::info!("{LAUNCHER_PACKAGE} is already this build and its Linux is running — resuming around it");
        resume = true;
    }
    if !resume && this_build {
        // Not installed again when it is byte for byte this build. The APK is
        // tens of megabytes now, ten seconds on a Galaxy A13 — and each
        // install of it is a chance for the phone to stop and ask its owner
        // something (Play Protect), which a launch with nobody at the phone
        // never gets past.
        log::info!("{LAUNCHER_PACKAGE} is already this build — not installing it again");
    } else if !resume {
        let apk_str = apk.to_string_lossy().to_string();
        log::info!("installing {}", apk.display());
        let (done, asked) = (Arc::new(AtomicBool::new(false)), turn.asks_nothing_yet());
        watch_for_install_prompt(&app, &serial, done.clone(), asked.clone(), phone_asks(&app, &serial));
        let installed = install_launcher(&app, &serial, &apk_str);
        done.store(true, Ordering::SeqCst);
        turn.asks_nothing_yet();
        installed.map_err(|e| {
            if asked.load(Ordering::SeqCst) {
                format!(
                    "Your phone is still waiting for an answer about installing Open Android DeX.\n\
                     Answer it on the phone, then open the desktop again.\n\n{e}"
                )
            } else {
                e
            }
        })?;
        log::info!(
            "launcher installed in {}ms",
            deploy_started.elapsed().as_millis()
        );
    }

    // Overlay-taskbar permission: the taskbar is a TYPE_APPLICATION_OVERLAY
    // window so it floats above app windows (base layer ~111000 vs 21000 for
    // app windows). The op only sticks because the APK *declares*
    // SYSTEM_ALERT_WINDOW — without the manifest entry `appops set` silently
    // stays "default", canDrawOverlays() returns false and the launcher falls
    // back to an in-activity bar that every app window covers.
    //
    // SET, READ BACK, AND SET AGAIN, because on some skins the first one does
    // not take. MIUI runs its own permission pass over a package after it is
    // installed and puts floating-window rights back to "ignore" — landing
    // AFTER our grant, which was sent a millisecond behind `install`. The
    // symptom is this exact op reading "ignore" seconds later on a phone where
    // the identical command, typed by hand a minute afterwards, works.
    //
    // So the grant is not a fire-and-forget: it is retried until the phone
    // agrees, which on a skin that never interferes costs exactly one extra
    // `appops get` and is done.
    let mut overlay_ok = false;
    for attempt in 1..=OVERLAY_GRANT_TRIES {
        let _ = run_adb(
            &app,
            &[
                "-s",
                &serial,
                "shell",
                &format!("appops set {LAUNCHER_PACKAGE} SYSTEM_ALERT_WINDOW allow"),
            ],
        );
        overlay_ok = run_adb(
            &app,
            &[
                "-s",
                &serial,
                "shell",
                &format!("appops get {LAUNCHER_PACKAGE} SYSTEM_ALERT_WINDOW"),
            ],
        )
        .map(|o| o.contains("allow"))
        .unwrap_or(false);
        if overlay_ok {
            if attempt > 1 {
                log::info!("SYSTEM_ALERT_WINDOW took {attempt} attempts — the phone was undoing it");
            }
            break;
        }
        // Long enough for the skin's own pass to finish rather than to race it
        // again, short enough that a phone which will never grant it does not
        // hold the launch for long: the whole loop is under a second and a half.
        std::thread::sleep(Duration::from_millis(400));
    }
    if overlay_ok {
        log::info!("SYSTEM_ALERT_WINDOW granted — taskbar can float above app windows");
        // …and looked at again a moment later, off the launch's path. The undo can come
        // AFTER the phone has agreed: on a Redmi Note 7 (MIUI 12.5) the launcher was
        // updated at 20:49:52, the grant read back "allow" at once, and by the
        // launcher's start three seconds later it was "ignore" again — the taskbar went
        // inside the desktop, under every window, for the whole session. The launcher
        // keeps looking for the permission for a while after it starts
        // (scheduleOverlayUpgrade), so a grant given again here still lifts the bar.
        let (a2, s2) = (app.clone(), serial.clone());
        std::thread::spawn(move || {
            for wait in [2500u64, 4000] {
                std::thread::sleep(Duration::from_millis(wait));
                let still = run_adb(
                    &a2,
                    &["-s", &s2, "shell", &format!("appops get {LAUNCHER_PACKAGE} SYSTEM_ALERT_WINDOW")],
                )
                .map(|o| o.contains("allow"))
                .unwrap_or(true);
                if still {
                    continue;
                }
                let _ = run_adb(
                    &a2,
                    &["-s", &s2, "shell", &format!("appops set {LAUNCHER_PACKAGE} SYSTEM_ALERT_WINDOW allow")],
                );
                log::warn!(
                    "SYSTEM_ALERT_WINDOW was taken back after the phone had agreed (an app update \
                     on this skin) — granted again"
                );
            }
        });
    } else {
        log::warn!(
            "openandroiddex-launcher: SYSTEM_ALERT_WINDOW not granted after \
             {OVERLAY_GRANT_TRIES} attempts — the taskbar will fall back to an in-activity \
             bar that app windows can cover, and the desktop's escape bar will not appear"
        );
    }
    let_launcher_run_alone(&app, &serial);
    // Shared-folder permission, for the Linux feature's /sdcard/LinuxOnDeX.
    //
    // MediaProvider gates TOP-LEVEL names on shared storage, so the launcher
    // cannot even mkdir that folder without this op — measured on SM-S938B:
    // with the op at "default" the directory simply never appeared, and the
    // instant it was set to allow the launcher created it on next start. A
    // subdirectory of Documents/ would have needed nothing, but a folder
    // nobody can find is not a shared folder.
    //
    // Same manifest rule as SYSTEM_ALERT_WINDOW above: the op only sticks
    // because the APK declares the permission, so read it back rather than
    // trusting the set.
    //
    // DELIBERATELY NOT UNDONE in restore_phone, unlike the ops above. Two
    // reasons: revoking this op makes the platform kill the whole app id
    // (StorageManagerService.killAppForOpChange), which on a cable pull would
    // SIGKILL a live container mid-write; and the user can grant the very same
    // op themselves from the launcher's Linux menu, which a session-end reset
    // would silently undo. It is a persistent, user-visible feature, not
    // session state. `appops set ... default` by hand, or Settings > Apps >
    // Open Android DeX > All files access, takes it away.
    let _ = run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!("appops set {LAUNCHER_PACKAGE} MANAGE_EXTERNAL_STORAGE allow"),
        ],
    );
    let files_ok = run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!("appops get {LAUNCHER_PACKAGE} MANAGE_EXTERNAL_STORAGE"),
        ],
    )
    .map(|o| o.contains("allow"))
    .unwrap_or(false);
    if files_ok {
        log::info!("MANAGE_EXTERNAL_STORAGE granted — /sdcard/LinuxOnDeX is shared with Linux");
    } else {
        log::warn!(
            "openandroiddex-launcher: MANAGE_EXTERNAL_STORAGE not granted — the LinuxOnDeX              shared folder cannot be created, and Linux will start without it. Grant it from              the desktop: right-click the Linux tile > Allow access to all files"
        );
    }
    // Widget hosting: binding an AppWidget id to a provider is guarded by
    // BIND_APPWIDGET, a signature|privileged permission a sideloaded APK can
    // never hold — but the shell can whitelist a host package, which is the
    // same standing the preinstalled launcher gets at build time. Without
    // this the launcher still works: every "Add widget" just detours through
    // the system's bind-confirmation dialog. Absent on Android < 12 (no
    // `cmd appwidget`), which is exactly that fallback.
    //
    // Read back like the overlay grant above, because the failure is otherwise
    // invisible: `cmd appwidget` prints its usage text (or an error) instead of
    // failing, and the first symptom is a bind-confirmation dialog nobody
    // expected. Empty output is the command's way of saying it worked.
    let bind_grant = run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!("cmd appwidget grantbind --package {LAUNCHER_PACKAGE} --user 0"),
        ],
    );
    match bind_grant {
        Ok(out) if out.trim().is_empty() => {
            log::info!("widget bind granted — Add widget places widgets without a dialog");
        }
        Ok(out) => log::warn!(
            "widget bind not granted ({}) — every Add widget will detour through the \
             system's bind-confirmation dialog",
            out.trim()
        ),
        Err(e) => log::warn!(
            "widget bind not granted ({e}) — every Add widget will detour through the \
             system's bind-confirmation dialog"
        ),
    }
    start_wmd(&app, &serial);

    // fresh task, pinned fullscreen (windowingMode 1): the launcher IS the
    // desktop surface even though the display defaults to freeform. A
    // running instance keeps its old windowing mode, hence the force-stop —
    // except on a resume, where the instance's task went with the old display
    // (scrcpy destroys a display's content with it) and the start below makes
    // a new one.
    let stop = if resume { String::new() } else { format!("am force-stop {LAUNCHER_PACKAGE}; ") };
    // The Default density this desktop was made at, which the launcher's
    // Display size presets are multiples of. Only this side knows it: it comes
    // from the computer's screen (display.rs), not from anything on the phone.
    let base = crate::scrcpy::desktop_base_dpi(&app, &serial)
        .map(|dpi| format!(" --ei base_dpi {dpi}"))
        .unwrap_or_default();
    let started_out = run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!(
                "{stop}am start --display {display_id} --windowingMode 1{base} -n {LAUNCHER_COMPONENT}"
            ),
        ],
    )?;

    log::info!("launcher started on display {display_id}: {}", started_out.trim());

    // MUST come after the force-stop above, never before. Force-stopping a
    // package makes the framework prune its services out of
    // `enabled_accessibility_services` — granting first means the grant is
    // wiped again microseconds later, and the appop (which force-stop does NOT
    // clear) is left looking granted, so the state reads as "permission fine,
    // service just isn't running".
    enable_caption_service(&app, &serial);
    // …and not always microseconds: the prune rides the package's restart
    // broadcast, which a phone still busy with the install delivers late. On a
    // Galaxy A13 it landed 1.5 s after the force-stop, 0.6 s after the grant
    // above, and the session ran without the service — below Android 14 that
    // is the cable-pulled undo (UnplugWatch) gone, and the next reconnect read
    // the session as undone. So look again once the broadcast has had time.
    if !resume {
        let (app, serial) = (app.clone(), serial.clone());
        thread::spawn(move || {
            for wait in [3, 6] {
                thread::sleep(Duration::from_secs(wait));
                // A desktop already closed has had the service taken off on
                // purpose, by the restore.
                if crate::scrcpy::session_display_id(&app, &format!("{serial}|desktop")).is_none() {
                    return;
                }
                let on = run_adb_quiet(&app, &["-s", &serial, "shell", "settings get secure enabled_accessibility_services"])
                    .is_ok_and(|out| out.split(':').any(|s| s.trim() == CAPTION_SERVICE_COMPONENT));
                if !on {
                    log::warn!("{serial}: the caption service was pruned after the launcher's restart — enabling it again");
                    enable_caption_service(&app, &serial);
                }
            }
        });
    }
    // After the force-stop for the same reason as the line above: force-stop
    // prunes the package's services out of `enabled_notification_listeners`
    // too, so granting first would be wiped microseconds later.
    enable_notification_listener(&app, &serial);
    crate::phonelink::look_again(&app, &serial);
    log::info!(
        "── launcher deployed in {}ms ──",
        deploy_started.elapsed().as_millis()
    );

    Ok(started_out)
}

/// What the launcher needs to go on by itself, with nobody looking at it and
/// the cable out: for a desktop, and for the phone's texts in its Linux
/// (phonelink), which this is called for before they are switched on. Android
/// refuses an app in the background the service that carries them unless it is
/// exempt from battery optimisation.
///
/// Whose each grant was is recorded. What this app gave, the end of a desktop
/// session takes back, or the texts going off, once nothing on the phone lives
/// on it any more ([`taken_back`]).
pub(crate) fn let_launcher_run_alone(app: &tauri::AppHandle, serial: &str) {
    grant_secure_settings(app, serial);
    grant_post_notifications(app, serial);
    exempt_from_power_saving(app, serial);
}

/// [`let_launcher_run_alone`] for the phone's texts, with no desktop around it:
/// in its turn, so that somebody who is just taking the same back
/// ([`take_back_after_texts`]) is through with that first.
pub(crate) fn let_texts_run_alone(app: &tauri::AppHandle, serial: &str) {
    let turn = launcher_turn(serial);
    let _turn = turn.wait(|| {});
    let_launcher_run_alone(app, serial);
}

/// WRITE_SECURE_SETTINGS, for two things the launcher does without a computer.
///
/// The cable-pulled undo. A restarting adbd kills the window daemon with
/// everything else adb started — measured on SM-S938B, adbd restarts three
/// seconds after every unplug, before the daemon's switch trips — so the
/// launcher keeps a copy of that switch and puts the settings back itself
/// (UnplugWatch). And its helper: after a restart of the phone the launcher
/// starts that itself over the phone's own Wireless debugging, which it has to
/// switch on for the moment (PhoneHelperStart).
///
/// A development permission, so neither this grant nor taking it back stops
/// the app. A launcher too old to declare it is refused, and the undo stays
/// the daemon's alone.
fn grant_secure_settings(app: &tauri::AppHandle, serial: &str) {
    const PERMISSION: &str = "android.permission.WRITE_SECURE_SETTINGS";
    let not_granted = |e: String| {
        log::warn!(
            "WRITE_SECURE_SETTINGS not granted ({e}) — a pulled cable leaves the undo to the window daemon, \
             and the launcher's helper needs a computer after each restart of the phone"
        )
    };
    // How it was is written down before anything is given. The cable can go out, or this app be
    // closed, between a grant and its answer, and a grant that stands in no record is never taken
    // back. So without an answer nothing is given either.
    let state = format!("dumpsys package {LAUNCHER_PACKAGE} | grep -m1 '{PERMISSION}: granted=' || true");
    let had_it = match run_adb_quiet(app, &["-s", serial, "shell", &state]) {
        Ok(before) => before.contains("granted=true"),
        Err(e) => return not_granted(e),
    };
    remember_grant(app, serial, SECURE_SETTINGS_GRANT_KEY, !had_it);
    if had_it {
        log::info!("the launcher has WRITE_SECURE_SETTINGS already");
        return;
    }
    match run_adb(app, &["-s", serial, "shell", &format!("pm grant {LAUNCHER_PACKAGE} {PERMISSION}")]) {
        Ok(_) => log::info!("WRITE_SECURE_SETTINGS granted — the launcher can undo a session if the cable is pulled, and start its helper by itself"),
        Err(e) => {
            // The phone's own no, and not a way to it that broke: there is nothing to take back.
            if e.contains("Exception") {
                forget_grant(app, serial, SECURE_SETTINGS_GRANT_KEY);
            }
            not_granted(e);
        }
    }
}

/// Key in the per-serial restore map: "1" when THIS app gave the launcher
/// WRITE_SECURE_SETTINGS, "0" when it had it already.
const SECURE_SETTINGS_GRANT_KEY: &str = "secure_settings_granted_by_us";

/// The app-ops that decide whether the launcher may do anything while it is not
/// the foreground app. Granted on deploy, put back on exit by
/// [`background_ops_undo`].
const BACKGROUND_OPS: [&str; 2] = ["RUN_IN_BACKGROUND", "RUN_ANY_IN_BACKGROUND"];

/// Whether the end of a session leaves the launcher the WRITE_SECURE_SETTINGS
/// it granted: while remote access is on, the launcher keeps Samsung's
/// background slowdown switched off with it, and switches the slowdown back on
/// with it when remote access goes off on the phone, with no cable
/// (SamsungSlowdown). So it stays while remote access is on, while the
/// slowdown is still the launcher's to switch back on (`slowdown_ours`), and
/// when remote access could not be read at all. WmDaemon's unplug clean-up
/// follows the same rule. It stays with the phone's texts on in its Linux,
/// too: after a restart of the phone the launcher starts the part that reads
/// them with it.
fn launcher_keeps_secure_settings(remote: Option<&dexremote::usb::PhoneAnswer>) -> bool {
    remote.map_or(true, |a| a.enabled || a.slowdown_ours || a.texts)
}

/// What goes back of what [`let_launcher_run_alone`] gave.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TakenBack {
    secure_settings: bool,
    notifications: bool,
    /// The exemption from battery optimisation; and the background use its
    /// owner had restricted is restricted again.
    power: bool,
}

/// The rule for it. `phone` is what the launcher says of itself, read once for
/// all three; the other two, whether that grant was this app's own.
///
/// Each stays while something on the phone lives on it with the computer gone:
/// remote access, and the phone's texts in its Linux. Unreadable counts as on.
/// The phone can be pulled off the cable before the question is asked, or
/// between the question and the undo, and what is taken away from a phone whose
/// texts ARE on would end them at its next restart with nobody there to see
/// why. So each then stays, with the record of whose it was ([`records_left`]),
/// and the next end of a session that can read it tidies up.
fn taken_back(phone: Option<&dexremote::usb::PhoneAnswer>, notifications_ours: bool, power_ours: bool) -> TakenBack {
    let remote = phone.map_or(true, |a| a.enabled);
    let texts = phone.map_or(true, |a| a.texts);
    TakenBack {
        secure_settings: !launcher_keeps_secure_settings(phone),
        notifications: notifications_ours && !texts,
        power: power_ours && !remote && !texts,
    }
}

/// Of a phone's record, the grants of this app's that `taken` left on the
/// phone: they are still this app's to take back, at a later end. Without this
/// the next deploy reads them as the owner's own, and they stay for good.
/// `ops_restricted`: the owner's restriction of the background use was put back.
fn records_left(saved: &HashMap<String, String>, taken: TakenBack, ops_restricted: bool) -> HashMap<String, String> {
    saved
        .iter()
        .filter(|(key, value)| match key.as_str() {
            SECURE_SETTINGS_GRANT_KEY => !taken.secure_settings && *value == "1",
            POST_NOTIFICATIONS_GRANT_KEY => !taken.notifications && *value == "1",
            POWER_EXEMPTION_KEY => !taken.power && *value == "1",
            key => key.starts_with(BACKGROUND_OP_KEY) && !ops_restricted,
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// What the phone's part (the launcher's LinkShell) takes away itself when it
/// hears that the texts are off, for the case that it did not run just then: the
/// app-op that let it mark texts as read goes back to Android's own value
/// ("default" would be kept as one more mode), and its list of what was sent
/// from Linux, ids and times, goes. After the launcher's "off": a part that still
/// serves would set the op again.
fn left_by_the_texts_part() -> String {
    let sent = format!("/data/local/tmp/{LAUNCHER_PACKAGE}.texts-sent");
    format!("cmd appops set com.android.shell WRITE_SMS ignore; rm -f {sent} {sent}.new")
}

/// The phone's texts were switched off in its Linux (phonelink): what the
/// launcher was given for them goes back, by the rule a session's end follows.
///
/// Not while a desktop is open there (`desktop_open`): it lives on the same
/// grants, and its own end does this. A desktop that is just being started has
/// its turn first, or comes after this and finds what it gives not given yet.
/// POST_NOTIFICATIONS waits for such an end in any case. Taking it back can end
/// the launcher's processes, and Linux, which stays, is one of them. Only what
/// a record says this app gave: a phone whose texts another computer switched
/// on has none here.
///
/// False when the phone did not hear it, and it is still to be done. Also while
/// the launcher counts the texts as on: they are again, or it has something of
/// its own to put back. The phone's Wireless debugging, which it had switched on
/// to start its part, it can switch off only with what it was given. And with a
/// click at work by now (`clicked`): that has given the same anew, and the phone
/// is about to hear "on".
pub(crate) fn take_back_after_texts(
    app: &tauri::AppHandle,
    serial: &str,
    clicked: impl Fn() -> bool,
    desktop_open: impl Fn() -> bool,
) -> bool {
    let turn = launcher_turn(serial);
    let _turn = turn.wait(|| {});
    let phone = crate::remote::phone_remote_status(app, serial);
    if phone.as_ref().is_some_and(|a| a.texts) || clicked() {
        return false;
    }
    if let Err(e) = run_adb_timeout(app, &["-s", serial, "shell", &left_by_the_texts_part()], RESTORE_TIMEOUT) {
        log::warn!("{serial}: what the part that read the texts may have left could not be tidied up ({e})");
        return false;
    }
    if desktop_open() {
        return true;
    }
    let key = restore_key(app, serial);
    let saved = load_restore_map(app).remove(&key).unwrap_or_default();
    let ours = |key: &str| saved.get(key).is_some_and(|v| v == "1");
    let stays_on = phone.as_ref().map_or(true, |a| a.enabled || a.texts);
    let taken = taken_back(phone.as_ref(), false, ours(POWER_EXEMPTION_KEY));
    let taken = TakenBack { secure_settings: taken.secure_settings && ours(SECURE_SETTINGS_GRANT_KEY), ..taken };
    let mut script = String::new();
    if taken.secure_settings {
        script.push_str(&format!("pm revoke {LAUNCHER_PACKAGE} android.permission.WRITE_SECURE_SETTINGS; "));
    }
    if saved.keys().any(|k| k.starts_with(BACKGROUND_OP_KEY)) {
        for (op, mode) in background_ops_undo(app, serial, stays_on) {
            script.push_str(&format!("appops set {LAUNCHER_PACKAGE} {op} {mode}; "));
        }
    }
    if taken.power {
        script.push_str(&format!("dumpsys deviceidle whitelist -{LAUNCHER_PACKAGE}; "));
    }
    if script.is_empty() {
        // Without the phone's word for its remote access nothing is taken, and that is not the end of it.
        return phone.is_some();
    }
    if let Err(e) = run_adb_timeout(app, &["-s", serial, "shell", &script], RESTORE_TIMEOUT) {
        log::warn!("{serial}: what the texts in Linux were given could not be taken back ({e}) — it is when the phone is connected again, or at the next desktop's end");
        return false;
    }
    let left = records_left(&saved, taken, !stays_on);
    // Beside the grants, the record may hold a session's settings that are
    // still to be put back (one that ended badly): those stay as they are.
    change_restore_map(app, |map| {
        if let Some(entry) = map.get_mut(&key) {
            let grants = [SECURE_SETTINGS_GRANT_KEY, POST_NOTIFICATIONS_GRANT_KEY, POWER_EXEMPTION_KEY];
            entry.retain(|k, _| !(grants.contains(&k.as_str()) || k.starts_with(BACKGROUND_OP_KEY)) || left.contains_key(k));
            if entry.is_empty() {
                map.remove(&key);
            }
        }
    });
    true
}

/// Key prefix in the per-serial restore map: how the user had restricted one of
/// [`BACKGROUND_OPS`] on the phone before this app allowed it.
const BACKGROUND_OP_KEY: &str = "background_op_before:";

/// A mode the phone's own battery settings write to restrict an app. `allow` is
/// Android's own default for both ops, and the only mode that is not one.
fn is_background_restriction(mode: &str) -> bool {
    matches!(mode, "ignore" | "deny" | "foreground")
}

/// The restriction `cmd appops get <package> <op>` reports for `op`, if any.
///
/// The package's own line only (`RUN_ANY_IN_BACKGROUND: ignore`, possibly with
/// more after it); a `Uid mode:` line is not ours to put back. `allow` and "No
/// operations." are no restriction, and nor is `default`: only this app's
/// earlier exits ever wrote that — see [`background_ops_undo`].
fn background_op_restriction(out: &str, op: &str) -> Option<String> {
    let prefix = format!("{op}: ");
    let mode = out
        .lines()
        .find_map(|l| l.trim().strip_prefix(prefix.as_str()))?
        .split(|c: char| c == ';' || c.is_whitespace())
        .next()?;
    is_background_restriction(mode).then(|| mode.to_string())
}

/// Record which of [`BACKGROUND_OPS`] the user had restricted, from the
/// `cmd appops get` answers in `out`. Only ever adds, like [`remember_grant`]:
/// a reconnect's deploy reads this app's own `allow`, which says nothing about
/// the user, and a successful exit clears the record.
fn remember_background_restrictions(app: &tauri::AppHandle, serial: &str, out: &str) {
    let found: Vec<(String, String)> = BACKGROUND_OPS
        .iter()
        .filter_map(|op| {
            background_op_restriction(out, op).map(|mode| (format!("{BACKGROUND_OP_KEY}{op}"), mode))
        })
        .collect();
    if found.is_empty() {
        return;
    }
    log::info!("{serial}: the launcher's background use was restricted on the phone — put back on exit");
    let key = restore_key(app, serial);
    change_restore_map(app, |map| map.entry(key).or_default().extend(found));
}

/// What the exit sets each of [`BACKGROUND_OPS`] to: the user's own restriction
/// when one was recorded, and otherwise `allow`, Android's default for both.
///
/// Never `default`, which earlier builds wrote meaning "as it was". Android
/// reads anything but `allow` for RUN_ANY_IN_BACKGROUND as restricted
/// (`backgroundRestricted=true` in `dumpsys activity processes`), and it then
/// refuses the launcher the foreground without throwing. Linux started after
/// that, from another computer with no desktop session running, was born in
/// the phone's background core group and stayed there for its whole life: on
/// a Galaxy S24, four small cores of ten, 5–6x slower (2026-11-12). Writing
/// `allow` also heals a phone those builds left like that.
///
/// A recorded restriction loses to Remote access being on, or the texts in
/// Linux (`stays_on`), the rule the doze whitelist follows too: neither can
/// run under it.
fn background_ops_undo(app: &tauri::AppHandle, serial: &str, stays_on: bool) -> Vec<(&'static str, String)> {
    let saved = load_restore_map(app).remove(&restore_key(app, serial)).unwrap_or_default();
    let mut undo: Vec<(&'static str, String)> = BACKGROUND_OPS
        .iter()
        .map(|op| {
            let mode = saved
                .get(&format!("{BACKGROUND_OP_KEY}{op}"))
                // It goes into a shell command: only a known mode does.
                .filter(|mode| is_background_restriction(mode))
                .cloned()
                .unwrap_or_else(|| "allow".to_string());
            (*op, mode)
        })
        .collect();
    if undo.iter().any(|(_, mode)| mode != "allow") {
        if stays_on {
            log::info!("{serial}: remote access or the texts in Linux are on — the launcher keeps its background use");
            for (_, mode) in &mut undo {
                *mode = "allow".to_string();
            }
        } else {
            log::info!("{serial}: putting back the launcher's background restriction");
        }
    }
    undo
}

/// Take the launcher out of every power-saving bucket the shell can reach.
///
/// Android will not start a doze-restricted app promptly, and it is worse than
/// slow: an app the platform has decided is "unused" gets its background work
/// deferred to the next maintenance window, so the first tap on a taskbar icon
/// does nothing for a while and then everything happens at once. Samsung is the
/// most aggressive here — One UI's Device Care puts an app to sleep after a few
/// days of not being opened *on the phone*, which is the normal state of a
/// launcher that only ever runs on a desktop display.
///
/// Three separate mechanisms, because they are three separate gates and being
/// out of one does not exempt you from the others:
///
/// * the **Doze whitelist** — the same list "Unrestricted" battery usage puts an
///   app on, and what Samsung's sleeping-apps sweep honours;
/// * the **standby bucket** — `active` is the least throttled, and the bucket is
///   what actually delays a launch;
/// * the **background app-ops** — without these the process may be started and
///   then immediately have its work deferred.
///
/// Best-effort throughout, and deliberately not fatal: `dumpsys deviceidle` is
/// absent or renamed on some vendor builds, and a phone that refuses all three
/// still runs the desktop — just with a slower first launch. That is worth a
/// warning in the log and nothing more.
///
/// Everything here is undone by [`restore_phone`]. This is a permission the user
/// never explicitly granted, so it does not outlive the session.
fn exempt_from_power_saving(app: &tauri::AppHandle, serial: &str) {
    // Was the launcher exempt BEFORE we touched it? Then the user granted it on
    // the phone — Remote access asks for exactly this, so that the phone stays
    // reachable with no PC anywhere — and the exit path must leave it alone.
    // The same "only undo what we did" rule notification access follows. And
    // where adb brings no answer, nothing is given either: it would count as
    // ours, and be taken from somebody who had allowed it. The phone has gone
    // then, as a rule.
    let Ok(before) = run_adb_quiet(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("dumpsys deviceidle whitelist | grep -c {LAUNCHER_PACKAGE} || true"),
        ],
    ) else {
        return;
    };
    let already = !matches!(before.trim(), "" | "0");
    remember_power_exemption(app, serial, !already);

    // `+package` adds; the list survives reboots, which is why exit removes it.
    let whitelisted = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("dumpsys deviceidle whitelist +{LAUNCHER_PACKAGE}"),
        ],
    )
    .is_ok();

    // Read back rather than trust the call: on a device where the command is
    // accepted but the list is policy-controlled, this is the only tell.
    let exempt = run_adb_quiet(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("dumpsys deviceidle whitelist | grep -c {LAUNCHER_PACKAGE} || true"),
        ],
    )
    .map(|o| o.trim() != "0" && !o.trim().is_empty())
    .unwrap_or(false);

    // `active` is the least-restricted bucket. The system still re-evaluates
    // buckets on its own schedule, so this is a head start rather than a
    // permanent state — which is also why it needs no undo.
    let _ = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("am set-standby-bucket {LAUNCHER_PACKAGE} active"),
        ],
    );

    // Read before they are allowed, so the exit can put back a restriction the
    // user chose on the phone. An unanswered read records nothing, and the
    // exit then writes `allow` — what nearly every phone has anyway.
    let before = BACKGROUND_OPS
        .iter()
        .map(|op| format!("cmd appops get {LAUNCHER_PACKAGE} {op}"))
        .collect::<Vec<_>>()
        .join("; ");
    let before = run_adb_quiet(app, &["-s", serial, "shell", &before]).unwrap_or_default();
    remember_background_restrictions(app, serial, &before);
    let ops = BACKGROUND_OPS
        .iter()
        .map(|op| format!("cmd appops set {LAUNCHER_PACKAGE} {op} allow"))
        .collect::<Vec<_>>()
        .join("; ");
    let _ = run_adb(app, &["-s", serial, "shell", &ops]);

    if exempt {
        log::info!(
            "{LAUNCHER_PACKAGE} is exempt from battery optimisation — the desktop starts \
             without waiting on a doze maintenance window"
        );
    } else {
        log::warn!(
            "{LAUNCHER_PACKAGE} could not be exempted from battery optimisation \
             (deviceidle whitelist {}) — the first launch after the phone has been idle \
             may be slow. On Samsung, check Settings → Battery → Background usage limits \
             → Sleeping apps",
            if whitelisted { "not applied" } else { "unavailable" }
        );
    }
}

pub const CAPTION_SERVICE_COMPONENT: &str = "com.ccrstech.openandroiddex.launcher/\
     com.ccrstech.openandroiddex.launcher.CaptionService";

/// Re-grant the accessibility service that draws window captions.
///
/// This has to run after *every* install, not once at setup: installing an APK
/// drops the package out of `enabled_accessibility_services` **and** resets its
/// `ACCESS_RESTRICTED_SETTINGS` appop. Since `adb_start_launcher` always
/// reinstalls, captions would otherwise silently disappear on every dev run —
/// the service simply never starts, so there is no error anywhere to find.
///
/// It must also run after the launcher is (re)started — see the call site.
/// `am force-stop` clears the same setting that installing does.
///
/// The appop is the Android 13+ "restricted setting" gate. Without it the
/// enable below is accepted and then quietly dropped.
///
/// Appends rather than overwrites: the user's own services (TalkBack, a
/// password manager) live in the same colon-separated list and clobbering it
/// would turn them off.
fn enable_caption_service(app: &tauri::AppHandle, serial: &str) {
    let _ = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("appops set {LAUNCHER_PACKAGE} ACCESS_RESTRICTED_SETTINGS allow"),
        ],
    );

    let current = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            "settings get secure enabled_accessibility_services",
        ],
    )
    .unwrap_or_default();
    let (without, with) = caption_service_lists(&current);

    // Off, then on — even when it is on already, and as TWO separate adb invocations
    // rather than one chained shell command.
    //
    // Writing the same value is a no-op that leaves the service running, and a service that
    // was already running cannot draw on this desktop: the caption surface is attached to
    // the display's accessibility overlay, and that attach only works for a display the
    // service already knows about. Every scrcpy session mints a brand new display id, so
    // without a restart the attach silently succeeds and orphans the surface — no parent,
    // never composited, no error anywhere.
    //
    // Chaining the two writes in one shell command does NOT restart it: the pair lands
    // faster than AccessibilityManagerService tears the service down, so it never
    // disconnects. Two round trips give it the gap it needs. Verified by looking for a
    // fresh `onCreate` in the service's own breadcrumb log.
    let _ = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("settings put secure enabled_accessibility_services '{without}'"),
        ],
    );
    let _ = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!(
                "settings put secure enabled_accessibility_services '{with}'; \
                 settings put secure accessibility_enabled 1"
            ),
        ],
    );

    // Read back: a value that will not stick is the signature of a device-policy
    // allowlist (an MDM Profile Owner with `setPermittedAccessibilityServices`
    // blocks all third-party services device-wide, work profile or not). That is
    // policy, not a bug, and no amount of retrying fixes it — but it is invisible
    // unless something says so.
    let stuck = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            "settings get secure enabled_accessibility_services",
        ],
    )
    .map(|o| o.contains("CaptionService"))
    .unwrap_or(false);
    if !stuck {
        log::warn!(
            "CaptionService could not be enabled — window captions will not appear. \
             A device-policy allowlist is the usual cause; check \
             `adb shell dumpsys device_policy` for a Profile Owner"
        );
    }
}

pub const NOTIFICATION_LISTENER_COMPONENT: &str = "com.ccrstech.openandroiddex.launcher/\
     com.ccrstech.openandroiddex.launcher.DexNotifications";

/// Let the launcher read the phone's notifications and its media sessions.
///
/// A CONVENIENCE, not a dependency, and the difference matters: the launcher
/// runs standalone on the phone with no PC anywhere, and both surfaces this
/// grant feeds — the taskbar's notification flyout and the quick-settings media
/// card — say so and offer the phone's own notification-access screen when it
/// is missing. All this does is save that trip on a cabled session. Nothing
/// here is retried, escalated, or reported as a failure to the user.
///
/// Like the caption service it has to run after *every* install and after the
/// force-stop: both wipe the package out of `enabled_notification_listeners`.
/// It relies on the `ACCESS_RESTRICTED_SETTINGS` appop that
/// [`enable_caption_service`] sets just before — Android 13+ gates notification
/// access for a sideloaded package behind the same "restricted setting", and
/// without it the write below is accepted and then quietly dropped.
///
/// `cmd notification allow_listener` first because it is the platform's own
/// entry point and does the list merge itself; the `settings put` is the
/// fallback for builds whose notification shell command does not carry that
/// verb. Both append rather than overwrite — the user's own listeners (a
/// smartwatch companion, a car head unit) live in the same list.
fn enable_notification_listener(app: &tauri::AppHandle, serial: &str) {
    let current = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            "settings get secure enabled_notification_listeners",
        ],
    )
    .unwrap_or_default();

    // Already on before we touched it: the user granted this themselves on the
    // phone, for the standalone desktop, and it is not ours to take away when
    // the cable comes out. Recorded so the exit path knows to leave it —
    // without this, plugging in once and unplugging would revoke a grant we
    // never gave, every time.
    if current.contains("DexNotifications") {
        remember_notification_grant(app, serial, false);
        log::info!("notification access was already granted on {serial} — leaving it alone");
        return;
    }

    let allowed = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            &format!("cmd notification allow_listener {NOTIFICATION_LISTENER_COMPONENT}"),
        ],
    )
    .map(|o| {
        let o = o.trim();
        // The command prints nothing on success and a usage dump naming the
        // unknown command on a build that does not carry that verb.
        o.is_empty() || !o.to_ascii_lowercase().contains("unknown")
    })
    .unwrap_or(false);

    if !allowed {
        let wanted = with_component(&current, NOTIFICATION_LISTENER_COMPONENT);
        let _ = run_adb(
            app,
            &[
                "-s",
                serial,
                "shell",
                &format!("settings put secure enabled_notification_listeners '{wanted}'"),
            ],
        );
    }

    // Read back and say so once. A value that will not stick is a device-policy
    // allowlist or an OEM that gates this behind its own screen — policy, not a
    // bug, and the phone-side surfaces already handle it. Worth one line so
    // "the bell shows nothing" has an explanation in the log.
    let stuck = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            "settings get secure enabled_notification_listeners",
        ],
    )
    .map(|o| o.contains("DexNotifications"))
    .unwrap_or(false);
    remember_notification_grant(app, serial, stuck);
    if stuck {
        log::info!("notification access granted — the desktop can show the phone's notifications");
    } else {
        log::info!(
            "notification access could not be granted over adb — the taskbar's bell will \
             offer the phone's own screen for it instead"
        );
    }
}

/// Let the launcher post notifications of its own, from Android 13 — above all the
/// one that offers the phone's screen as the desktop's touchpad (TouchpadNotice in
/// the launcher), which is how anyone finds out the phone can be one.
///
/// A runtime permission, which the user normally gives on the phone. A DeX session
/// asks the phone nothing — every other grant here is given over adb — so this one is
/// given the same way, and [`restore_phone`] takes it back only when it was this app
/// that gave it, by the record notification access keeps ([`remember_grant`]).
///
/// An answer the user has already given stands, either way. Granted is theirs to
/// keep. Refused — USER_SET or USER_FIXED on a permission that is not granted — is
/// theirs too: the shell could override it, which is the one thing this must not do.
/// Without the grant the notification is simply not shown, and quick settings on the
/// desktop still opens the touchpad.
///
/// Below Android 13 there is no such runtime permission, its line is missing from
/// the package dump, and nothing happens.
fn grant_post_notifications(app: &tauri::AppHandle, serial: &str) {
    const PERMISSION: &str = "android.permission.POST_NOTIFICATIONS";
    // The colon is what picks out a permission STATE line ("…: granted=false,
    // flags=[…]"); the "requested permissions:" list names it bare. The first is user
    // 0's, which is the user a session runs for.
    let state = run_adb_quiet(
        app,
        &[
            "-s",
            serial,
            "shell",
            // `|| true`: no line is the normal answer below Android 13, not a failure
            // worth a warning on every connect.
            &format!("dumpsys package {LAUNCHER_PACKAGE} | grep -m1 '{PERMISSION}:' || true"),
        ],
    )
    .unwrap_or_default();
    let state = state.trim();
    if state.is_empty() {
        return;
    }
    if state.contains("granted=true") {
        remember_grant(app, serial, POST_NOTIFICATIONS_GRANT_KEY, false);
        log::info!("notifications were already allowed for the launcher on {serial} — leaving them alone");
        return;
    }
    if state.contains("USER_SET") || state.contains("USER_FIXED") {
        log::info!(
            "the launcher's notifications were turned off on {serial} by its owner — \
             left off, so the touchpad is offered from the desktop's quick settings only"
        );
        return;
    }
    match run_adb(
        app,
        &["-s", serial, "shell", &format!("pm grant {LAUNCHER_PACKAGE} {PERMISSION}")],
    ) {
        Ok(_) => {
            remember_grant(app, serial, POST_NOTIFICATIONS_GRANT_KEY, true);
            log::info!("POST_NOTIFICATIONS granted — the phone can offer itself as the desktop's touchpad");
        }
        Err(e) => log::warn!(
            "POST_NOTIFICATIONS not granted ({e}) — the touchpad is offered from the \
             desktop's quick settings only"
        ),
    }
}

/// Key in the per-serial restore map: "1" when THIS app allowed the launcher's
/// notifications — see [`grant_post_notifications`].
const POST_NOTIFICATIONS_GRANT_KEY: &str = "post_notifications_granted_by_us";

fn post_notifications_grant_is_ours(app: &tauri::AppHandle, serial: &str) -> bool {
    load_restore_map(app)
        .get(&restore_key(app, serial))
        .and_then(|saved| saved.get(POST_NOTIFICATIONS_GRANT_KEY))
        .is_some_and(|v| v == "1")
}

/// Key in the per-serial restore map: "1" when THIS app turned notification
/// access on, so the exit path knows whether it has anything to undo.
const NOTIFICATION_GRANT_KEY: &str = "notification_listener_granted_by_us";

fn remember_notification_grant(app: &tauri::AppHandle, serial: &str, ours: bool) {
    remember_grant(app, serial, NOTIFICATION_GRANT_KEY, ours);
}

/// Record whether this app is what granted something the exit path takes back.
///
/// Only ever raised to "1", never lowered: a grant of ours is still on the phone
/// at the next deploy — the resume behind every reconnect (Samsung restarts adbd
/// a few seconds after each plug-in), or a launch after a session the cable or a
/// killed app ended before its exit could run — and read there as the user's own
/// it was left behind for good. Seen on the Galaxy A13: one reconnect, and a
/// clean exit kept the launcher on the doze whitelist. A successful exit clears
/// the record, so a "1" is always a grant not yet taken back, or one that was
/// about to be made when the phone or this app went away.
fn remember_grant(app: &tauri::AppHandle, serial: &str, key: &str, ours: bool) {
    let id = restore_key(app, serial);
    change_restore_map(app, |map| {
        let entry = map.entry(id).or_default();
        if ours || !entry.contains_key(key) {
            entry.insert(key.to_string(), if ours { "1" } else { "0" }.to_string());
        }
    });
}

/// The phone refused it, and what is on it is as it was.
fn forget_grant(app: &tauri::AppHandle, serial: &str, key: &str) {
    let id = restore_key(app, serial);
    change_restore_map(app, |map| {
        if let Some(entry) = map.get_mut(&id) {
            entry.remove(key);
            if entry.is_empty() {
                map.remove(&id);
            }
        }
    });
}

fn notification_grant_is_ours(app: &tauri::AppHandle, serial: &str) -> bool {
    load_restore_map(app)
        .get(&restore_key(app, serial))
        .and_then(|saved| saved.get(NOTIFICATION_GRANT_KEY))
        .is_some_and(|v| v == "1")
}

/// Key in the per-serial restore map: "1" when THIS app put the launcher on the
/// doze whitelist, "0" when it was already there — the user's own grant.
const POWER_EXEMPTION_KEY: &str = "power_exemption_granted_by_us";

fn remember_power_exemption(app: &tauri::AppHandle, serial: &str, ours: bool) {
    remember_grant(app, serial, POWER_EXEMPTION_KEY, ours);
}

/// Absent counts as ours: a session recorded before this key existed was
/// always put on the whitelist by us, which is what the exit path assumed.
fn power_exemption_is_ours(app: &tauri::AppHandle, serial: &str) -> bool {
    load_restore_map(app)
        .get(&restore_key(app, serial))
        .and_then(|saved| saved.get(POWER_EXEMPTION_KEY))
        .is_none_or(|v| v == "1")
}

/// Bring the daemon's loopback port to the PC so the host can drive windows
/// directly. Without it only the device-side launcher can reach the daemon, and
/// every host->device window command has to ride the `content query`
/// ContentProvider queue, which boots a JVM per invocation (~1 s per round).
///
/// Also called from the enforcer when the daemon stops answering: forwards do
/// not survive the device dropping off adb, so after a cable is pulled and put
/// back this is what re-opens the channel — including the one the watchdog is
/// armed over, which would otherwise stay silent and have the daemon conclude
/// the PC had gone for good.
///
/// Idempotent: adb replaces an existing forward for the same local port. Each phone
/// has a computer port of its own (`wm::host_port`): with one for all, the phone
/// forwarded last took it from the others.
pub fn forward_wm_port(app: &tauri::AppHandle, serial: &str) -> bool {
    let host = format!("tcp:{}", crate::wm::host_port(serial));
    let device = format!("tcp:{}", crate::wm::DEVICE_PORT);
    match run_adb_quiet(app, &["-s", serial, "forward", &host, &device]) {
        Ok(_) => {
            crate::wm::note_forwarded(serial);
            true
        }
        Err(e) => {
            log::warn!("adb forward for wmd failed: {e} — host-side window control unavailable");
            false
        }
    }
}

/// Let the PHONE reach a server on this computer — the mirror image of
/// [`forward_wm_port`], for the file service the File transfer window talks to.
///
/// Note the argument order: `reverse` takes `<device> <host>`, the opposite way
/// round from `forward`. Getting it backwards is accepted by adb and simply
/// never carries anything, so it is written out in named bindings here rather
/// than inline.
///
/// Dies exactly the way a forward does — a reverse does not survive the device
/// dropping off adb — so the enforcer re-issues this beside `forward_wm_port`
/// whenever the daemon stops answering.
///
/// Idempotent: adb replaces an existing reverse for the same device port.
pub fn reverse_files_port(app: &tauri::AppHandle, serial: &str, host_port: u16) -> bool {
    let device = format!("tcp:{}", crate::files::DEVICE_PORT);
    let host = format!("tcp:{host_port}");
    match run_adb_quiet(app, &["-s", serial, "reverse", &device, &host]) {
        Ok(_) => true,
        Err(e) => {
            log::warn!(
                "adb reverse for the file service failed: {e} — the File transfer \
                 window will show this computer as unreachable"
            );
            false
        }
    }
}

/// Push and (re)start the shell-uid daemon.
///
/// It must run at uid 2000: MANAGE_ACTIVITY_TASKS is what lets anything move,
/// re-order or inset another app's task, and the launcher can never hold it.
/// `setsid` detaches it so it outlives the adb shell that launched it — a plain
/// background job dies with the connection.
///
/// Best-effort: the desktop is fully usable without it, minus window chrome and
/// the fast command path.
///
/// A daemon this run started on the phone a moment ago is kept, not started
/// again: it is this build's, and armed or about to be. Two starts used to land
/// seconds apart — the session's enforcer bringing back the daemon adbd took
/// down, then the deploy right behind it (a reconnect's resume, or a first
/// install slower than the enforcer's ten seconds: 9.6 s on the Galaxy A13).
/// The second killed the first, and moved its few seconds of log over
/// wmd.log.1, which is where the log of the daemon that died had just been put.
pub(crate) fn start_wmd(app: &tauri::AppHandle, serial: &str) {
    static STARTED: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Instant>>> = std::sync::OnceLock::new();
    let started = STARTED.get_or_init(Default::default);
    let last = started.lock().unwrap().get(serial).copied();
    if let Some(at) = last.filter(|at| at.elapsed() < WMD_FRESH) {
        if fresh_wmd_answers(app, serial, at) {
            log::info!("{serial}: the window daemon started {}ms ago is up — keeping it", at.elapsed().as_millis());
            return;
        }
    }
    let dex = match bin_dir(app) {
        Ok(d) => d.join("openandroiddex-wmd.dex"),
        Err(_) => return,
    };
    if !dex.exists() {
        log::warn!("openandroiddex-wmd.dex not bundled — window chrome disabled");
        return;
    }
    let dex_str = dex.to_string_lossy().to_string();
    if let Err(e) = run_adb(
        app,
        &["-s", serial, "push", &dex_str, "/data/local/tmp/wmd.dex"],
    ) {
        log::warn!("wmd push failed: {e}");
        return;
    }
    // One daemon at a time: a second bind on 7191 would just throw.
    let _ = run_adb(app, &["-s", serial, "shell", "pkill -f WmDaemon"]);
    // The last one's log kept beside the new one: it is what says whether its
    // watchdog undid the session while the cable was out, and the start of a
    // reconnect is exactly when someone wants to read that.
    let _ = run_adb(
        app,
        &[
            "-s",
            serial,
            "shell",
            "mv -f /data/local/tmp/wmd.log /data/local/tmp/wmd.log.1 2>/dev/null; \
             setsid sh -c 'CLASSPATH=/data/local/tmp/wmd.dex exec app_process /system/bin \
             com.ccrstech.openandroiddex.wmd.WmDaemon > /data/local/tmp/wmd.log 2>&1' &",
        ],
    );
    started.lock().unwrap().insert(serial.to_string(), Instant::now());

    if !forward_wm_port(app, serial) {
        return;
    }
    // The daemon writes its own startup errors to that log and nothing reads
    // it, so a daemon that died on launch looked exactly like one that never
    // ran: no chrome, no explanation.
    match run_adb(app, &["-s", serial, "shell", "tail -5 /data/local/tmp/wmd.log"]) {
        Ok(tail) if !tail.trim().is_empty() => log::info!("wmd log: {}", tail.trim()),
        Ok(_) => log::info!("wmd started (no output yet)"),
        Err(e) => log::warn!("wmd log unreadable: {e}"),
    }
}

/// How long a daemon this run started counts as fresh enough to keep: past
/// the slowest deploy measured, well short of a session's length.
const WMD_FRESH: Duration = Duration::from_secs(30);

/// What a daemon gets to start listening: app_process on the A13 took over a
/// second.
const WMD_BOOT: Duration = Duration::from_secs(3);

/// Whether the daemon started at `at` answers, given until `WMD_BOOT` after
/// its start to come up. Through a fresh forward: a reconnect drops the old one.
fn fresh_wmd_answers(app: &tauri::AppHandle, serial: &str, at: Instant) -> bool {
    if !forward_wm_port(app, serial) {
        return false;
    }
    let wm = crate::wm::WmClient::for_serial(serial);
    loop {
        if wm.ping() {
            return true;
        }
        if at.elapsed() >= WMD_BOOT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Open an app on a specific (virtual) display — how apps land on the
/// virtual desktop. `freeform` launches it as a movable, resizable window
/// (WINDOWING_MODE_FREEFORM = 5). Plain `am start`, nothing installed.
#[tauri::command(async)]
pub fn adb_launch_on_display(
    app: tauri::AppHandle,
    serial: String,
    component: String,
    display_id: i32,
    freeform: bool,
) -> Result<String, String> {
    // components come from our own query-activities parse; keep shell-safe
    if !component
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '_' | '$'))
    {
        return Err(format!("invalid component: {component}"));
    }
    let mode = if freeform { " --windowingMode 5" } else { "" };
    run_adb(
        &app,
        &[
            "-s",
            &serial,
            "shell",
            &format!("am start --display {display_id}{mode} -n {component}"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cable_out_for_a_moment_was_out() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut since = Attached::new();
        let mut look = |ready: &[(&'static str, &'static str)], s| {
            keep_attached(&mut since, &ready.iter().copied().collect(), at(s));
            let mut all: Vec<_> = since.iter().map(|(serial, (_, t))| (serial.clone(), (*t - start).as_secs())).collect();
            all.sort();
            all
        };
        assert_eq!(look(&[("R5", "4"), ("N5", "9")], 0), [("N5".into(), 0), ("R5".into(), 0)]);
        // The same connections: the time stays.
        assert_eq!(look(&[("R5", "4"), ("N5", "9")], 3), [("N5".into(), 0), ("R5".into(), 0)]);
        // There at both looks, by another connection: out in between.
        assert_eq!(look(&[("R5", "11"), ("N5", "9")], 6), [("N5".into(), 0), ("R5".into(), 6)]);
        assert_eq!(look(&[("N5", "9")], 9), [("N5".into(), 0)]);
        assert_eq!(look(&[("R5", "12"), ("N5", "9")], 12), [("N5".into(), 0), ("R5".into(), 12)]);
        // An adb that gives no numbers: what the list shows is all there is.
        assert_eq!(look(&[("R5", ""), ("N5", "")], 15), [("N5".into(), 15), ("R5".into(), 15)]);
        assert_eq!(look(&[("R5", ""), ("N5", "")], 18), [("N5".into(), 15), ("R5".into(), 15)]);
    }

    #[test]
    fn only_phones_names_a_phone_every_way_adb_lists_it() {
        let only = parse_only_phones(" RFCY10FRKBK, 192.168.1.20:5555  pmos ");
        assert_eq!(only, ["RFCY10FRKBK", "192.168.1.20:5555", "pmos"]);
        // On the cable, and on wireless debugging under its mDNS name, " (2)" and all.
        assert!(serial_listed(&only, "RFCY10FRKBK"));
        assert!(serial_listed(&only, "adb-RFCY10FRKBK-Xq7Lp2._adb-tls-connect._tcp"));
        assert!(serial_listed(&only, "adb-RFCY10FRKBK-Xq7Lp2 (2)._adb-tls-connect._tcp"));
        assert!(serial_listed(&only, "192.168.1.20:5555"));
        // Every other phone, one whose serial only starts the same way among them.
        assert!(!serial_listed(&only, "R58T51N3G2X"));
        assert!(!serial_listed(&only, "adb-YPKRA6VS754L6XTO-g2Hl70._adb-tls-connect._tcp"));
        assert!(!serial_listed(&only, "RFCY10FRKBKX"));
        assert!(!serial_listed(&only, "adb-RFCY10FRKBKX-abc._adb-tls-connect._tcp"));
        assert!(!serial_listed(&only, "192.168.1.20:5556"));
        // Blank: no list, so every phone, as without it.
        assert!(parse_only_phones("").is_empty());
        assert!(parse_only_phones(" , ").is_empty());
    }

    #[test]
    fn only_phones_leaves_every_other_phone_out_of_the_list() {
        let phone = |serial: &str, connection: &str| DeviceInfo {
            serial: serial.to_string(),
            state: "device".to_string(),
            model: String::new(),
            product: String::new(),
            connection: connection.to_string(),
            brand: None,
            android_version: None,
            hardware_serial: None,
            name: None,
        };
        // As adb listed them on 2026-11-19 at 22:16: another session's two
        // phones on the cable and Wi-Fi, and the S25 under test on Wi-Fi.
        let mut devices = vec![
            phone("R58T51N3G2X", "usb"),
            phone("YPKRA6VS754L6XTO", "usb"),
            phone("adb-RFCY10FRKBK-Xq7Lp2._adb-tls-connect._tcp", "wifi"),
            phone("adb-YPKRA6VS754L6XTO-g2Hl70._adb-tls-connect._tcp", "wifi"),
        ];
        let left = leave_out_unlisted(&mut devices, &parse_only_phones("RFCY10FRKBK"));
        let kept: Vec<&str> = devices.iter().map(|d| d.serial.as_str()).collect();
        assert_eq!(kept, ["adb-RFCY10FRKBK-Xq7Lp2._adb-tls-connect._tcp"]);
        assert_eq!(left, ["R58T51N3G2X", "YPKRA6VS754L6XTO", "adb-YPKRA6VS754L6XTO-g2Hl70._adb-tls-connect._tcp"]);
    }

    #[test]
    fn only_phones_calls_back_only_the_listed_remembered_phones() {
        let only = parse_only_phones("RFCY10FRKBK,192.168.1.20:5555");
        assert!(remembered_listed(&only, Some("RFCY10FRKBK"), "192.168.1.7:41235"));
        assert!(remembered_listed(&only, None, "192.168.1.20:5555"));
        assert!(!remembered_listed(&only, Some("YPKRA6VS754L6XTO"), "192.168.1.9:37159"));
        assert!(!remembered_listed(&only, None, "192.168.1.9:37159"));
    }

    #[test]
    fn the_launcher_keeps_its_settings_permission_while_it_needs_it() {
        use dexremote::usb::PhoneAnswer;
        // Remote access unreadable: kept, the next exit tidies up.
        assert!(launcher_keeps_secure_settings(None));
        let off: PhoneAnswer = serde_json::from_str(r#"{"ok":true,"enabled":false,"slowdownOurs":false}"#).unwrap();
        assert!(!launcher_keeps_secure_settings(Some(&off)));
        let on = PhoneAnswer { enabled: true, ..off.clone() };
        assert!(launcher_keeps_secure_settings(Some(&on)));
        // Off, but the slowdown is still the launcher's to switch back on.
        let owed: PhoneAnswer = serde_json::from_str(r#"{"ok":true,"enabled":false,"slowdownOurs":true}"#).unwrap();
        assert!(owed.slowdown_ours);
        assert!(launcher_keeps_secure_settings(Some(&owed)));
        // A launcher too old to say: off is off.
        let old: PhoneAnswer = serde_json::from_str(r#"{"ok":true,"enabled":false}"#).unwrap();
        assert!(!launcher_keeps_secure_settings(Some(&old)));
    }

    /// What the launcher was given over adb, at the end of a desktop session: it stays for texts
    /// that are on in the phone's Linux, which nobody is there to switch on again.
    #[test]
    fn texts_in_linux_keep_what_they_were_given() {
        use dexremote::usb::PhoneAnswer;
        let ours = |phone: Option<&PhoneAnswer>| taken_back(phone, true, true);
        let off = PhoneAnswer { ok: true, ..Default::default() };
        let all = TakenBack { secure_settings: true, notifications: true, power: true };
        let none = TakenBack { secure_settings: false, notifications: false, power: false };
        assert_eq!(ours(Some(&off)), all, "no texts, no remote access: it all goes, as ever");
        assert_eq!(ours(Some(&PhoneAnswer { texts: true, ..off.clone() })), none);
        // Remote access has the rule it always had: the notifications go.
        let remote = PhoneAnswer { enabled: true, ..off.clone() };
        assert_eq!(ours(Some(&remote)), TakenBack { notifications: true, ..none });
        assert_eq!(ours(Some(&PhoneAnswer { texts: true, ..remote })), none);
        // What was the owner's own is never taken, whatever is on.
        assert_eq!(taken_back(Some(&off), false, false), TakenBack { secure_settings: true, ..none });
        // Pulled off the cable before it could be asked: nothing is taken from a phone whose texts may be on.
        assert_eq!(ours(None), none);
    }

    /// …and it is still known for this app's own afterwards, so a later end can take it back.
    #[test]
    fn a_grant_left_on_the_phone_keeps_its_record() {
        let saved: HashMap<String, String> = [
            ("enable_freeform_support", "null"),
            (SECURE_SETTINGS_GRANT_KEY, "1"),
            (POST_NOTIFICATIONS_GRANT_KEY, "0"),
            (POWER_EXEMPTION_KEY, "1"),
            ("background_op_before:RUN_IN_BACKGROUND", "ignore"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let left = |taken: TakenBack, restricted: bool| {
            let mut keys: Vec<String> = records_left(&saved, taken, restricted).into_keys().collect();
            keys.sort();
            keys
        };
        let nothing = TakenBack { secure_settings: false, notifications: false, power: false };
        // Not the session's settings, which were put back, nor the notifications its owner had allowed.
        assert_eq!(left(nothing, false), ["background_op_before:RUN_IN_BACKGROUND", POWER_EXEMPTION_KEY, SECURE_SETTINGS_GRANT_KEY]);
        assert!(left(TakenBack { secure_settings: true, notifications: true, power: true }, true).is_empty());
    }

    #[test]
    fn records_changed_side_by_side_are_all_kept() {
        let dir = std::env::temp_dir().join(format!("oadx-records-{}", std::process::id()));
        let path = dir.join("desktop-restore.json");
        // A desktop that starts, and texts switched off, each with ten things to write down.
        std::thread::scope(|s| {
            for who in ["desktop", "texts"] {
                let path = &path;
                s.spawn(move || {
                    for n in 0..10 {
                        change_records(path, |map| {
                            std::thread::sleep(Duration::from_millis(2));
                            map.entry("R5".into()).or_default().insert(format!("{who}{n}"), "1".into());
                        });
                    }
                });
            }
        });
        assert_eq!(read_records(&path)["R5"].len(), 20);
        // Nothing beside it is left, and a change that changes nothing writes nothing.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::write(&path, r#"{ "R5": {"a": "1"} }"#).unwrap();
        change_records(&path, |map| map.len());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{ "R5": {"a": "1"} }"#);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_install_that_failed_says_what_stood_in_the_way() {
        assert_eq!(install_no("Failure [INSTALL_FAILED_USER_RESTRICTED: Install canceled by user]"), InstallNo::Restricted);
        assert_eq!(install_no("Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]"), InstallNo::NoRoom);
        assert_eq!(install_no("INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match"), InstallNo::OtherCopy);
        assert_eq!(install_no("Failure [INSTALL_FAILED_VERSION_DOWNGRADE]"), InstallNo::Newer);
        assert_eq!(not_installed("Failure [INSTALL_FAILED_VERSION_DOWNGRADE]", "It couldn't be set up"), "It couldn't be set up on your phone");
        assert_eq!(install_no("error: device 'X' not found"), InstallNo::Else);
        assert_eq!(not_installed("INSTALL_FAILED_INSUFFICIENT_STORAGE", "It couldn't be put on your phone"), "It couldn't be put on your phone: your phone is out of space");
    }

    #[test]
    fn only_a_users_restriction_of_background_use_is_put_back() {
        const ANY: &str = "RUN_ANY_IN_BACKGROUND";
        const RUN: &str = "RUN_IN_BACKGROUND";
        // The Galaxy S24 (Android 15), 2026-11-13, as earlier exits left it:
        // `default`, which Android reads as restricted. Not the user's, so the
        // exit writes `allow` over it.
        let ours = "RUN_IN_BACKGROUND: default\nRUN_ANY_IN_BACKGROUND: default\n";
        assert_eq!(background_op_restriction(ours, ANY), None);
        assert_eq!(background_op_restriction(ours, RUN), None);
        // An app nothing has touched, the same phone.
        assert_eq!(background_op_restriction("No operations.\nDefault mode: allow\n", ANY), None);
        // Restricted on the phone, as that phone prints it; CRLF as adb on
        // Windows may hand it over, and a line with more after the mode.
        let user = "RUN_IN_BACKGROUND: ignore; time=+1h2m ago\r\nRUN_ANY_IN_BACKGROUND: ignore\r\n";
        assert_eq!(background_op_restriction(user, ANY).as_deref(), Some("ignore"));
        assert_eq!(background_op_restriction(user, RUN).as_deref(), Some("ignore"));
        // A uid-wide mode is not the package's, and not ours to put back.
        let uid = "Uid mode: RUN_ANY_IN_BACKGROUND: ignore\nRUN_ANY_IN_BACKGROUND: allow\n";
        assert_eq!(background_op_restriction(uid, ANY), None);
        // One op's line never answers for the other.
        assert_eq!(background_op_restriction("RUN_ANY_IN_BACKGROUND: ignore\n", RUN), None);
        assert_eq!(background_op_restriction("RUN_IN_BACKGROUND: deny\n", ANY), None);
        assert!(!is_background_restriction("allow"));
        assert!(!is_background_restriction("default"));
        assert!(!is_background_restriction("ignore; rm -rf /"));
    }

    #[test]
    fn the_child_limit_answer_reads_every_way_a_phone_answers() {
        const MAX: &str = "max_phantom_processes";
        let knobs = |out: &str| match read_child_limit_answer(out).0 {
            ChildLimit::Knobs(k) => k,
            other => panic!("expected knobs from {out:?}, got {other:?}"),
        };
        // The S25 Ultra (Android 17), 2026-11-11: the flag already off from
        // the first version of this, the cap not yet raised; CRLF as adb on
        // Windows may hand it over.
        assert_eq!(
            read_child_limit_answer("flag off\r\nmax on 2147483647\r\nsdk 37\r\n"),
            (
                ChildLimit::Knobs(vec![
                    Knob::AlreadyOff(CHILD_LIMIT_FLAG),
                    Knob::SwitchedOff { knob: MAX, value: "2147483647" },
                ]),
                "37".to_string()
            )
        );
        // A phone seen for the first time, and one with both already off.
        assert_eq!(
            knobs("flag on false\nmax on 2147483647\nsdk 35\n"),
            vec![
                Knob::SwitchedOff { knob: CHILD_LIMIT_FLAG, value: "false" },
                Knob::SwitchedOff { knob: MAX, value: "2147483647" },
            ]
        );
        assert_eq!(
            knobs("flag off\nmax off\nsdk 37\n"),
            vec![Knob::AlreadyOff(CHILD_LIMIT_FLAG), Knob::AlreadyOff(MAX)]
        );
        // Android 12: the cap only, there is no flag yet.
        assert_eq!(knobs("max on 2147483647\nsdk 31\n"), vec![Knob::SwitchedOff { knob: MAX, value: "2147483647" }]);
        // Writes taken and dropped, and a read that failed.
        assert_eq!(
            knobs("flag on null\nmax on 32\nsdk 33\n"),
            vec![
                Knob::Refused { knob: CHILD_LIMIT_FLAG, want: "false", now: "null".to_string() },
                Knob::Refused { knob: MAX, want: "2147483647", now: "32".to_string() },
            ]
        );
        assert_eq!(
            knobs("flag on\nmax off\nsdk 33\n"),
            vec![
                Knob::Refused { knob: CHILD_LIMIT_FLAG, want: "false", now: String::new() },
                Knob::AlreadyOff(MAX),
            ]
        );
        // Before Android 12 (the Redmi 9A), and nothing that is an answer.
        assert_eq!(read_child_limit_answer("none\nsdk 30\n"), (ChildLimit::NoLimit, "30".to_string()));
        assert_eq!(read_child_limit_answer(""), (ChildLimit::NoAnswer, "?".to_string()));
        assert_eq!(read_child_limit_answer("error: closed\n").0, ChildLimit::NoAnswer);
    }

    #[test]
    fn a_phone_whose_check_failed_is_checked_again_backing_off() {
        let now = Instant::now();
        // Seen for the first time: check number 1.
        assert_eq!(limit_check_due(None, now), Some(1));
        // Running, or read back off: nothing to start.
        assert_eq!(limit_check_due(Some(&LimitCheck::Running { attempt: 1 }), now), None);
        assert_eq!(limit_check_due(Some(&LimitCheck::Off), now), None);
        // Failed: not before its time, then the next attempt.
        let later = now + Duration::from_secs(30);
        let failed = LimitCheck::Retry { attempt: 2, at: later };
        assert_eq!(limit_check_due(Some(&failed), now), None);
        assert_eq!(limit_check_due(Some(&failed), later), Some(3));
        // 30 s, doubling, never more than ten minutes.
        let waits: Vec<u64> = (1..=8).map(|n| limit_retry_after(n).as_secs()).collect();
        assert_eq!(waits, vec![30, 60, 120, 240, 480, 600, 600, 600]);
        assert_eq!(limit_retry_after(0).as_secs(), 30);
        assert_eq!(limit_retry_after(u32::MAX).as_secs(), 600);
    }

    #[test]
    fn the_child_limit_script_reads_before_it_writes() {
        let s = child_limit_script();
        // Each write sits in the else of a test that it is already off.
        let flag_read = s.find("settings get global settings_enable_monitor_phantom_procs").unwrap();
        let flag_write = s.find("settings put global settings_enable_monitor_phantom_procs false").unwrap();
        assert!(flag_read < flag_write);
        assert!(s.find("echo flag off").unwrap() < flag_write);
        let max_read = s.find("device_config get activity_manager max_phantom_processes").unwrap();
        let max_write = s.find("device_config put activity_manager max_phantom_processes 2147483647").unwrap();
        assert!(max_read < max_write);
        assert!(s.find("echo max off").unwrap() < max_write);
        // Never the guides' sync switch: it stops every remote config update on the phone.
        assert!(!s.contains("set_sync_disabled_for_tests"));
    }

    #[test]
    fn a_serial_with_a_space_in_it_stays_whole() {
        // Verbatim from a Galaxy S25 Ultra on wireless debugging, 2026-10-19.
        let line = "adb-RFCY10FRKBK-JGcERD (2)._adb-tls-connect._tcp device product:pa3qxeea \
                    model:SM_S938B device:pa3q transport_id:9";
        let (serial, rest) = split_device_line(line);
        assert_eq!(serial, "adb-RFCY10FRKBK-JGcERD (2)._adb-tls-connect._tcp");
        assert!(rest.starts_with("device product:pa3qxeea"));

        let usb = "R5CT30ABCDE            device usb:1-1 product:x model:SM_G991B transport_id:2";
        assert_eq!(split_device_line(usb), ("R5CT30ABCDE", "device usb:1-1 product:x model:SM_G991B transport_id:2"));
        let tcp = "192.168.2.12:41409     unauthorized transport_id:3";
        assert_eq!(split_device_line(tcp).0, "192.168.2.12:41409");
        let locked = "0123456789ABCDEF       no permissions; see [http://developer.android.com/tools/device.html]";
        let (serial, rest) = split_device_line(locked);
        assert_eq!(serial, "0123456789ABCDEF");
        assert!(rest.starts_with("no permissions"));
        // A line that reads as nothing known keeps the old first-token split.
        assert_eq!(split_device_line("weird-serial whatever"), ("weird-serial", "whatever"));
    }

    #[test]
    fn a_device_name_is_the_one_its_owner_set_or_nothing() {
        assert_eq!(clean_device_name("Galaxy S25 Ultra\r\n").as_deref(), Some("Galaxy S25 Ultra"));
        assert_eq!(clean_device_name("Idrees's Pixel\n").as_deref(), Some("Idrees's Pixel"));
        // Never set: `settings get` prints the word.
        assert_eq!(clean_device_name("null\n"), None);
        assert_eq!(clean_device_name("  \n"), None);
        // Not a name: something else answered on the shell.
        assert_eq!(clean_device_name("line one\nline two\n"), None);
    }

    /// Verbatim from a user report on the 0.3.0 portable build — the string
    /// this detector exists for.
    const REAL_FAILURE: &str = "adb.exe: failed to install \
        \\\\?\\C:\\Users\\x\\Downloads\\Open.Android.DeX_0.3.0_x64_portable\\resources\\bin\\openandroiddex-launcher.apk: \
        Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Existing package \
        com.ccrstech.openandroiddex.launcher signatures do not match newer version; ignoring!]";

    #[test]
    fn detects_signature_conflicts() {
        assert!(is_signature_conflict(REAL_FAILURE));
        assert!(is_signature_conflict(
            "Failure [INSTALL_PARSE_FAILED_INCONSISTENT_CERTIFICATES]"
        ));
        // Some framework builds phrase it without any INSTALL_ code.
        assert!(is_signature_conflict("signatures do not match"));
    }

    /// The launcher's versionCode tracks the release version now, so this is
    /// a real failure mode rather than a theoretical one: an older desktop
    /// build pushing its bundled launcher at a phone a newer release already
    /// updated. Same recovery as a key mismatch, different cause and a
    /// different message, so the two detectors must not overlap.
    #[test]
    fn detects_version_downgrades() {
        let real = "adb: failed to install openandroiddex-launcher.apk: Failure [INSTALL_FAILED_VERSION_DOWNGRADE]";
        assert!(is_version_downgrade(real));
        assert!(!is_signature_conflict(real));
        assert!(!is_version_downgrade(REAL_FAILURE));
        for other in [
            "Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]",
            "Failure [INSTALL_PARSE_FAILED_NO_CERTIFICATES]",
            "adb: device offline",
        ] {
            assert!(!is_version_downgrade(other), "not a downgrade: {other}");
        }
    }

    /// Verbatim from a Redmi Note 7 on MIUI 12.5.1 / Android 10, captured
    /// 2026-08-22. The wording is the whole trap: MIUI opens its own
    /// AdbInstallActivity and dismisses it again ~80 ms later, so the phone
    /// reports a cancellation that nobody made.
    const REAL_RESTRICTED: &str = "adb: failed to install \
        /Users/ik/Documents/GitHub/open-android-dex/open-android-dex-tauri/src-tauri/target/debug/resources/bin/openandroiddex-launcher.apk: \
        Failure [INSTALL_FAILED_USER_RESTRICTED: Install canceled by user]";

    /// This one is NOT recoverable — the switch is on the phone — so it must
    /// be told apart from the two that are, in both directions. Claiming it as
    /// `settings list global` prints nothing at all for a key with no row,
    /// while the `settings get` loop this replaced answered "null". The two are
    /// not interchangeable: `undo_perf_globals_script` reads a MISSING key as
    /// "leave the user's setting alone" and a "null" as "delete the row we
    /// added". Losing that distinction would strand DeX's zeroed animation
    /// scales on the phone after every session.
    #[test]
    fn absent_globals_are_reported_as_null() {
        let dump = "enable_freeform_support=1
window_animation_scale=0.5
unrelated_key=7
";
        let got = parse_globals(
            dump,
            &[
                "enable_freeform_support",
                "window_animation_scale",
                "hidden_api_policy",
            ],
        );
        assert_eq!(got.get("enable_freeform_support").unwrap(), "1");
        assert_eq!(got.get("window_animation_scale").unwrap(), "0.5");
        // asked for, never printed -> must look exactly like `settings get` did
        assert_eq!(got.get("hidden_api_policy").unwrap(), "null");
        // a global we never asked about must not enter the snapshot
        assert!(!got.contains_key("unrelated_key"));
    }

    /// The dump is hundreds of lines of other people's settings; values may
    /// themselves contain '=' and must survive intact.
    #[test]
    fn parses_values_containing_equals() {
        let got = parse_globals("some_key=a=b=c
", &["some_key"]);
        assert_eq!(got.get("some_key").unwrap(), "a=b=c");
    }

    /// a key mismatch would uninstall the launcher and lose its settings to
    /// reach the identical failure a second time.
    #[test]
    fn detects_oem_install_restriction() {
        assert!(is_install_restricted(REAL_RESTRICTED));
        assert!(is_install_restricted("Failure [INSTALL_FAILED_USER_RESTRICTED]"));
        // What a person actually pressing Cancel produces. Same guidance.
        assert!(is_install_restricted("Failure [INSTALL_CANCELED_BY_USER]"));

        // Must not swallow the recoverable ones.
        assert!(!is_install_restricted(REAL_FAILURE));
        assert!(!is_install_restricted(
            "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]"
        ));
        assert!(!is_install_restricted("adb: device offline"));

        // ...and they must not claim this one.
        assert!(!is_signature_conflict(REAL_RESTRICTED));
        assert!(!is_version_downgrade(REAL_RESTRICTED));
    }

    /// The UI splits this message in two — first line into a one-line status
    /// row, whole text into a <pre> below — so the first line has to read as a
    /// complete sentence on its own, and the guidance has to survive intact.
    #[test]
    fn restricted_help_reads_correctly_split() {
        let help = install_restricted_help(REAL_RESTRICTED);
        let first = help.lines().next().unwrap();

        assert_eq!(first, "The phone refused to install the DeX launcher.");
        // A status row cannot scroll; anything long enough to be clipped there
        // belongs in the block instead.
        assert!(first.len() < 60, "status line too long: {} chars", first.len());
        assert!(help.lines().nth(1).unwrap().is_empty(), "blank line must follow");

        // The actionable part, and the bit that is actually load-bearing.
        assert!(help.contains("Install via USB"));
        assert!(help.contains("USB debugging (Security settings)"));
        assert!(help.contains("Mi account"));
        assert!(help.contains("Allow ADB install"));
        // Leading spaces on the indented steps must survive the line
        // continuations -- \x20 is there precisely because a trailing \ eats
        // the newline AND the next line's indentation. Two levels: headings
        // flush left, their steps at 2, the toggles under them at 4.
        assert!(help.contains("\nXiaomi / Redmi / POCO (MIUI)\n  Settings →"), "indent lost:\n{help}");
        assert!(help.contains("\n    • Install via USB"), "indent lost:\n{help}");
        assert!(help.contains("\n    • USB debugging (Security settings)"), "indent lost:\n{help}");
        assert!(help.contains("\nHuawei / Honor\n  Settings →"), "indent lost:\n{help}");
        // The raw failure is kept for bug reports.
        assert!(help.ends_with(REAL_RESTRICTED));
    }

    /// A false positive here uninstalls the launcher and takes its settings
    /// with it, so everything that is *not* a key mismatch must fall through
    /// to a plain error — including the two failures that merely sound alike.
    #[test]
    fn leaves_other_failures_alone() {
        for other in [
            "Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]",
            "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]",
            // Unsigned APK — a build problem, not an installed-copy problem.
            "Failure [INSTALL_PARSE_FAILED_NO_CERTIFICATES]",
            "Failure [INSTALL_FAILED_USER_RESTRICTED]",
            "adb: device offline",
            "error: no devices/emulators found",
        ] {
            assert!(!is_signature_conflict(other), "must not uninstall for: {other}");
        }
    }

    /// A window's note has one line, for a person: what adb said — the path
    /// to the APK on this computer, the phone's stack trace — stays in the log.
    #[test]
    fn a_launcher_not_installed_for_the_pad_is_one_line_and_no_path() {
        // As an Android 16 emulator with a full /data answered, 2026-10-26.
        let full = "adb.exe: failed to install C:\\Users\\someone\\open-android-dex-tauri\\src-tauri\\target\\debug\\\
                    resources\\bin\\openandroiddex-launcher.apk: \nException occurred while executing 'install':\n\
                    android.os.ParcelableException: java.io.IOException: Requested internal only, but not enough space\n\
                    \tat android.util.ExceptionUtils.wrap(ExceptionUtils.java:34)";
        let other =
            "adb: failed to install C:\\x\\openandroiddex-launcher.apk: Failure [INSTALL_FAILED_INTERNAL_ERROR]";
        let pad = "The touchpad couldn't be set up";
        let said = [
            not_installed(full, pad),
            not_installed("Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]", pad),
            not_installed(&install_restricted_help(REAL_RESTRICTED), pad),
            not_installed("Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package signatures do not match]", pad),
            not_installed(other, pad),
        ];
        // Send to computer's Set it up says it in its own words.
        let send = "Open Android DeX couldn't be put on your phone";
        assert_eq!(not_installed(other, send), send);
        assert_eq!(not_installed(full, send), format!("{send}: your phone is out of space"));
        assert_eq!(said[0], "The touchpad couldn't be set up: your phone is out of space");
        assert_eq!(said[1], said[0]);
        assert!(said[2].contains("doesn't allow installs from a computer"), "{}", said[2]);
        assert!(said[3].contains("uninstall Open Android DeX"), "{}", said[3]);
        assert_eq!(said[4], "The touchpad couldn't be set up on your phone");
        for s in &said {
            assert!(!s.contains('\n') && !s.contains(".apk") && !s.contains("C:\\"), "{s}");
        }
    }

    /// Exiting DeX must take OUR service out of the accessibility list and
    /// nothing else. The list is shared with whatever the user runs — turning
    /// TalkBack off on the way out would be the worst bug in this file.
    #[test]
    fn exit_removes_only_our_accessibility_service() {
        let theirs = "com.google.android.marvin.talkback/.TalkBackService";
        assert_eq!(
            without_caption_service(&format!("{theirs}:{CAPTION_SERVICE_COMPONENT}")),
            theirs
        );
        assert_eq!(
            without_caption_service(&format!("{CAPTION_SERVICE_COMPONENT}:{theirs}")),
            theirs
        );
        assert_eq!(without_caption_service(CAPTION_SERVICE_COMPONENT), "");
        // `settings get` on an unset key, and on a device that never had one
        assert_eq!(without_caption_service("null"), "");
        assert_eq!(without_caption_service("  "), "");
        assert_eq!(without_caption_service(theirs), theirs);
    }

    /// The installed launcher is only "this build" on a full, matching hash —
    /// an error, a missing package or an empty answer must all mean install.
    #[test]
    fn only_a_matching_hash_skips_the_install() {
        let hash = "a".repeat(64);
        let path = "/data/app/~~x==/com.ccrstech.openandroiddex.launcher-y==/base.apk";
        assert!(same_build(&format!("{hash}  {path}\n"), Some(&hash)));
        assert!(same_build(&format!("{hash}  {path}\nlinux-running\n"), Some(&hash)));
        assert!(!same_build(&format!("{}  {path}\n", "b".repeat(64)), Some(&hash)));
        assert!(!same_build("linux-running\n", Some(&hash)));
        assert!(!same_build("", Some(&hash)));
        assert!(!same_build("sha256sum: /data/app/base.apk: Permission denied", Some(&hash)));
        assert!(!same_build(&format!("{hash}  {path}\n"), None));
    }

    /// Restarting our service — the list without it, then with it — must
    /// never take the user's own off, in either write.
    #[test]
    fn restarting_the_caption_service_keeps_the_users_services_on() {
        let talkback = "com.google.android.marvin.talkback/.TalkBackService";
        let ours_too = format!("{talkback}:{CAPTION_SERVICE_COMPONENT}");
        assert_eq!(caption_service_lists(&ours_too), (talkback.to_string(), ours_too.clone()));
        assert_eq!(caption_service_lists(talkback), (talkback.to_string(), ours_too));
        for nothing in ["", "null", "  "] {
            assert_eq!(
                caption_service_lists(nothing),
                (String::new(), CAPTION_SERVICE_COMPONENT.to_string())
            );
        }
    }

    /// Same rule for the notification-listener list, which is shared with the
    /// user's watch companion, their car head unit and anything else that reads
    /// their notifications. The fallback path writes this list back verbatim.
    #[test]
    fn granting_notification_access_keeps_the_user_s_own_listeners() {
        let theirs = "com.google.android.wearable.app/\
                      com.google.android.clockwork.companion.NotificationListener";
        assert_eq!(
            with_component(theirs, NOTIFICATION_LISTENER_COMPONENT),
            format!("{theirs}:{NOTIFICATION_LISTENER_COMPONENT}")
        );
        // Already there: the list must come back byte for byte, not doubled.
        let both = format!("{theirs}:{NOTIFICATION_LISTENER_COMPONENT}");
        assert_eq!(with_component(&both, NOTIFICATION_LISTENER_COMPONENT), both);
        // `settings get` on an unset key, and on a phone that never had one.
        assert_eq!(
            with_component("null", NOTIFICATION_LISTENER_COMPONENT),
            NOTIFICATION_LISTENER_COMPONENT
        );
        assert_eq!(
            with_component("  ", NOTIFICATION_LISTENER_COMPONENT),
            NOTIFICATION_LISTENER_COMPONENT
        );
        // …and the way back out leaves theirs standing.
        assert_eq!(
            without_component(&both, NOTIFICATION_LISTENER_COMPONENT),
            theirs
        );
    }

    /// The desktop's start and the click on the texts may each wait behind the
    /// other's install: the one that waits says too that the phone asks, once.
    #[test]
    fn a_question_is_told_to_whoever_waits_behind_it() {
        let turn = LauncherTurn::default();
        let told = std::sync::atomic::AtomicU32::new(0);
        thread::scope(|both| {
            let held = turn.wait(|| unreachable!("nobody is in front"));
            let asked = turn.asks_nothing_yet();
            let waits = both.spawn(|| {
                drop(turn.wait(|| {
                    told.fetch_add(1, Ordering::SeqCst);
                }))
            });
            thread::sleep(Duration::from_millis(500));
            assert_eq!(told.load(Ordering::SeqCst), 0, "it has asked nothing yet");
            asked.store(true, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(1500));
            assert_eq!(told.load(Ordering::SeqCst), 1);
            drop(held);
            waits.join().unwrap();
        });
        assert_eq!(told.load(Ordering::SeqCst), 1);
        // A watch that comes late says nothing about the install after its own.
        let late = turn.asks_nothing_yet();
        turn.asks_nothing_yet();
        late.store(true, Ordering::SeqCst);
        assert!(!turn.asked.lock().unwrap().load(Ordering::SeqCst));
    }

    /// The restore writes these values straight into `settings put global`, so
    /// anything that is not a value we could have written is refused — the key
    /// is then deleted instead, which is the state an untouched phone is in.
    #[test]
    fn only_plain_setting_values_are_written_back() {
        assert_eq!(restorable("1"), Some("1"));
        assert_eq!(restorable(" 0 "), Some("0"));
        assert_eq!(restorable("null"), None);
        assert_eq!(restorable(""), None);
        assert_eq!(restorable("1; reboot"), None);
        assert_eq!(restorable("$(id)"), None);
    }
}
