//! Phone Linux over SSH — the desktop app's half of remote access.
//!
//! The phone runs Ubuntu with an sshd behind an iroh tunnel (see
//! openandroiddex-remote/ and doc/remote-access.md). This module makes this
//! computer one of the ones allowed in, and then gets out of the way: pairing
//! writes a `Host` block for the phone into `~/.ssh`, after which `ssh <phone>`
//! works from any terminal, and so do scp, rsync, git and VS Code's Remote-SSH
//! — none of which know this app exists. The app binary is their ProxyCommand
//! (`ssh-proxy`, handled by [`run_cli`] before Tauri starts), so there is
//! nothing else to install, on Windows least of all.
//!
//! Two ways to pair:
//!
//! * **By code.** The phone shows eight characters; [`remote_pair_code`] turns
//!   them into a meeting place and pairs over the network, wherever both are.
//! * **Over the cable.** With the phone plugged in, adb has already proved
//!   which computer is at the other end, so [`remote_pair_usb`] exchanges keys
//!   with the launcher's RemoteProvider in one `content call` — no code at all.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use std::sync::OnceLock;

use dexremote::computer::{self, Computer, Phone};
use dexremote::iroh::EndpointId;
use dexremote::pc::Client;
use dexremote::usb::{self, PhoneAnswer};
use serde::Serialize;
use tauri::AppHandle;
use tokio::sync::Mutex;

use crate::adb;

/// The ProxyCommand every phone's `Host` block runs: this very binary.
fn proxy_command() -> Vec<String> {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "open-android-dex".into());
    vec![exe, "ssh-proxy".into()]
}

/// A phone, as the window lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    pub id: String,
    pub name: String,
    pub alias: String,
    pub user: String,
    pub paired_at: u64,
    pub via: String,
    /// What to type: `ssh <alias>`.
    pub ssh_command: String,
    /// Straight after a USB pairing: what still stands between this and a
    /// login on the phone's side, in a sentence (see `PhoneAnswer::caveat`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl From<&Phone> for PhoneView {
    fn from(p: &Phone) -> Self {
        PhoneView {
            id: p.id.clone(),
            name: p.name.clone(),
            alias: p.alias.clone(),
            user: p.user.clone(),
            paired_at: p.paired_at,
            via: p.via.clone(),
            ssh_command: format!("ssh {}", p.alias),
            note: None,
        }
    }
}

/// How a phone answered a probe.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeView {
    pub reachable: bool,
    pub direct: bool,
    pub rtt_ms: u64,
    /// The guest sshd: up, starting, down, failed, missing, installing.
    pub ssh: String,
    pub sessions: u32,
    /// The phone can open its desktop to this computer.
    pub desktop_ok: bool,
    /// The desktop: running, starting, stopped, failed, unfinished,
    /// installing, missing — or empty from a phone too old to say.
    pub desktop: String,
    /// A sentence, when it was not reachable.
    pub error: Option<String>,
}

pub(crate) fn computer() -> Result<Computer, String> {
    Computer::open_default().map_err(|e| e.to_string())
}

/// One network client for the window's lifetime — probes every few seconds
/// would otherwise each pay for a fresh endpoint and a relay handshake.
static CLIENT: OnceLock<Mutex<Option<Arc<Client>>>> = OnceLock::new();

pub(crate) async fn client() -> Result<Arc<Client>, String> {
    let mut slot = CLIENT.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some(c) = slot.as_ref() {
        if !c.endpoint().is_closed() {
            return Ok(c.clone());
        }
    }
    let key = computer()?.endpoint_key().map_err(|e| e.to_string())?;
    let c = Arc::new(Client::bind(key).await.map_err(|e| e.to_string())?);
    *slot = Some(c.clone());
    Ok(c)
}

/// Rewrite the SSH files from the list, so a moved or updated app fixes its
/// own ProxyCommand. Run once at startup; a no-op with nothing paired.
pub fn refresh_ssh_files() {
    let Ok(c) = computer() else { return };
    if c.phones().is_empty() {
        return;
    }
    match c.write_ssh_files(&proxy_command()) {
        Ok(()) => log::info!("remote: SSH config refreshed for {} phone(s)", c.phones().len()),
        Err(e) => log::warn!("remote: could not refresh the SSH config: {e:#}"),
    }
}

#[tauri::command]
pub fn remote_phones() -> Result<Vec<PhoneView>, String> {
    Ok(computer()?.phones().iter().map(PhoneView::from).collect())
}

#[tauri::command]
pub async fn remote_pair_code(code: String) -> Result<PhoneView, String> {
    let c = computer()?;
    let ssh_key = c.ssh_public_key().map_err(|e| e.to_string())?;
    let client = client().await?;
    log::info!("remote: pairing by code");
    let paired = client
        .pair(&code, &computer::computer_name(), computer::os_name(), &ssh_key)
        .await
        .map_err(|e| e.to_string())?;
    let phone = c.add_phone(&paired, "code", &proxy_command()).map_err(|e| e.to_string())?;
    // It answered through remote access.
    has_remote(&phone.id, true);
    log::info!("remote: paired with {} as `{}`", phone.name, phone.alias);
    Ok(PhoneView::from(&phone))
}

#[tauri::command]
pub async fn remote_forget(app: AppHandle, id: String, serial: Option<String>) -> Result<(), String> {
    computer()?.remove_phone(&id, &proxy_command()).map_err(|e| e.to_string())?;
    // With the cable in, the phone forgets this computer too — the one case
    // where "forget" can be made to mean both ends without asking anyone to
    // pick the phone up.
    if let Some(serial) = serial {
        let key = computer()?.endpoint_key().map_err(|e| e.to_string())?;
        let arg = serde_json::json!({ "id": key.public().to_string() });
        if let Err(e) = tauri::async_runtime::spawn_blocking(move || content_call(&app, &serial, "forget", &arg))
            .await
            .map_err(|e| e.to_string())?
        {
            log::warn!("remote: the phone could not forget this computer over USB: {e}");
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn remote_probe(id: String) -> Result<ProbeView, String> {
    let phone: EndpointId = id.parse().map_err(|_| "not a phone id".to_string())?;
    let client = client().await?;
    let probed = client.probe(phone).await;
    if probed.is_ok() {
        has_remote(&id, true);
    }
    Ok(match probed {
        Ok(p) => ProbeView {
            reachable: true,
            direct: p.direct,
            rtt_ms: p.rtt_ms,
            ssh: p.status.ssh,
            sessions: p.status.sessions,
            desktop_ok: p.status.features.iter().any(|f| f == dexremote::proto::FEATURE_DESKTOP),
            desktop: p.status.desktop,
            error: None,
        },
        Err(e) => ProbeView {
            reachable: false,
            direct: false,
            rtt_ms: 0,
            ssh: String::new(),
            sessions: 0,
            desktop_ok: false,
            desktop: String::new(),
            error: Some(e.to_string()),
        },
    })
}

// ── over the cable ─────────────────────────────────────────────────────────

/// What the launcher on a plugged-in phone says about remote access.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbStatus {
    pub ok: bool,
    pub available: bool,
    pub enabled: bool,
    pub name: String,
    /// ready, installing, missing, failed or ssh-failed.
    pub linux: String,
    pub id: String,
    /// This computer is already in the phone's list, and the phone in ours.
    pub paired_here: bool,
}

/// `content call` the launcher's RemoteProvider (see dexremote::usb).
fn content_call(app: &AppHandle, serial: &str, method: &str, arg: &serde_json::Value) -> Result<PhoneAnswer, String> {
    let mut args: Vec<String> = vec!["-s".into(), serial.into(), "shell".into()];
    args.extend(usb::shell_args(method, arg));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = adb::run_adb_timeout(app, &refs, Duration::from_secs(20))?;
    usb::parse_answer(&out)
}

fn usb_status_blocking(app: &AppHandle, serial: &str) -> Result<UsbStatus, String> {
    let answer = content_call(app, serial, "status", &serde_json::json!({}))?;
    if answer.ok {
        has_remote(&answer.id, answer.enabled);
    }
    let me = computer()?.endpoint_key().map_err(|e| e.to_string())?.public().to_string();
    let ours = computer()?.phones().iter().any(|p| p.id == answer.id);
    Ok(UsbStatus {
        ok: answer.ok,
        available: answer.available,
        enabled: answer.enabled,
        paired_here: ours && answer.peers.iter().any(|p| *p == me),
        name: answer.name,
        linux: answer.linux,
        id: answer.id,
    })
}

#[tauri::command]
pub async fn remote_usb_status(app: AppHandle, serial: String) -> Result<UsbStatus, String> {
    tauri::async_runtime::spawn_blocking(move || usb_status_blocking(&app, &serial))
        .await
        .map_err(|e| e.to_string())?
}

/// Pair with the phone on the cable, and (with `enable`) switch remote access
/// on there in the same step.
#[tauri::command]
pub async fn remote_pair_usb(app: AppHandle, serial: String, enable: bool) -> Result<PhoneView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = computer()?;
        let key = c.endpoint_key().map_err(|e| e.to_string())?;
        let ssh_key = c.ssh_public_key().map_err(|e| e.to_string())?;
        let request = serde_json::json!({
            "id": key.public().to_string(),
            "name": computer::computer_name(),
            "os": computer::os_name(),
            "ssh": ssh_key,
            "enable": enable,
        });
        let answer = content_call(&app, &serial, "pair", &request)?;
        let paired = answer.paired()?;
        let phone = c.add_phone(&paired, "usb", &proxy_command()).map_err(|e| e.to_string())?;
        met(&serial, &phone.id, &phone.name, answer.enabled);
        log::info!("remote: paired over USB with {} as `{}`", phone.name, phone.alias);
        let mut view = PhoneView::from(&phone);
        view.note = answer.caveat().map(str::to_string);
        if let Some(note) = &view.note {
            log::info!("remote: {note}");
        }
        Ok(view)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Remote access as the phone reports it, or None when that cannot be read —
/// no answer, or one that says it failed. Asked by the end-of-session
/// clean-up, which must not take away what remote access lives on, and reads
/// None as "on" for exactly that reason (restore_phone).
pub fn phone_remote_status(app: &AppHandle, serial: &str) -> Option<PhoneAnswer> {
    content_call(app, serial, "status", &serde_json::json!({}))
        .ok()
        .filter(|a| a.ok)
}

// ── a desktop over adb, without pairing ────────────────────────────────────

/// What a phone on adb said about itself when its desktop was opened from here.
#[derive(Debug, Clone)]
struct Met {
    name: String,
    /// Its remote access is on.
    enabled: bool,
}

/// Such phones, by their ids. They need not be in this computer's list.
fn met_on_adb() -> &'static std::sync::Mutex<HashMap<String, Met>> {
    static MET: OnceLock<std::sync::Mutex<HashMap<String, Met>>> = OnceLock::new();
    MET.get_or_init(Default::default)
}

fn met(serial: &str, id: &str, name: &str, enabled: bool) {
    met_on_adb().lock().unwrap().insert(id.into(), Met { name: name_from(name), enabled });
    crate::remote_usb::phone_is(serial, id);
}

/// Heard since, one way or another: remote access is on there, or off. A phone
/// that is not known by adb needs no word of it, for it counts as on.
fn has_remote(id: &str, on: bool) {
    if let Some(m) = met_on_adb().lock().unwrap().get_mut(id) {
        m.enabled = on;
    }
}

/// The id of the phone on adb, for a window with its desktop. Nothing is
/// paired, and nothing kept: adb has shown already which phone it is, and the
/// window's picture comes over adb as well. A phone whose remote access nobody
/// asked for is not written into this computer's list, nor into its ssh files.
///
/// Asked anew each time. A phone our app was taken off, and put on again, has
/// another id than before.
pub async fn phone_on_adb(app: AppHandle, serial: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let answer = content_call(&app, &serial, "status", &serde_json::json!({}))?;
        let id = id_from(&answer)?;
        met(&serial, &id, &answer.name, answer.enabled);
        Ok(id)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A phone's id out of its answer: it names a window and stands in a page's address.
fn id_from(answer: &PhoneAnswer) -> Result<String, String> {
    if !answer.ok || !answer.available {
        return Err("the phone has no Linux desktop".into());
    }
    let id: EndpointId = answer.id.parse().map_err(|_| "the phone sent no id".to_string())?;
    Ok(id.to_string())
}

/// A phone's name as it said it, for a window's title.
fn name_from(said: &str) -> String {
    let name: String = said.chars().filter(|c| !c.is_control()).take(60).collect();
    match name.trim() {
        "" => "Phone".into(),
        name => name.into(),
    }
}

/// What a phone's desktop window calls it: by the list, or by its own word on adb.
pub(crate) fn desktop_name(id: &str) -> Result<String, String> {
    find(id).map(|p| p.name).or_else(|e| met_on_adb().lock().unwrap().get(id).map(|m| m.name.clone()).ok_or(e))
}

/// A phone, for its desktop window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopPhone {
    pub name: String,
    /// There is a way to it besides adb: it is paired, and its remote access
    /// was not off when it was last asked here.
    pub remote: bool,
    /// Its Linux has no desktop: the program that is all the window shows.
    pub shows: Option<&'static str>,
}

#[tauri::command]
pub fn remote_desktop_phone(id: String) -> Result<DesktopPhone, String> {
    let off = met_on_adb().lock().unwrap().get(&id).is_some_and(|m| !m.enabled);
    let shows = crate::remote_desktop::shows(&crate::remote_desktop::label_for(&id));
    Ok(DesktopPhone { name: desktop_name(&id)?, remote: !off && find(&id).is_ok(), shows })
}

// ── opening things ─────────────────────────────────────────────────────────

pub(crate) fn find(id: &str) -> Result<Phone, String> {
    computer()?
        .phones()
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "that phone is not paired with this computer".to_string())
}

/// A terminal window running `ssh <alias>`, in whatever terminal this host has.
#[tauri::command]
pub fn remote_open_terminal(id: String) -> Result<(), String> {
    // The Mac App Store edition: the phone's `Host` block is in the app's own
    // folder, where Terminal never looks, and no sandboxed app may drive
    // Terminal anyway (store.rs). The window leaves the button out.
    if crate::store::sandboxed() {
        return Err("This edition of Open Android DeX can't open Terminal for the phone.".into());
    }
    let phone = find(&id)?;
    let alias = phone.alias;
    #[cfg(windows)]
    {
        // Windows Terminal when it is there, the classic console otherwise.
        // `start` gives ssh a window of its own; cmd itself is hidden.
        let mut wt = std::process::Command::new("wt.exe");
        wt.args(["new-tab", "--title", &alias, "ssh", &alias]);
        if wt.spawn().is_ok() {
            return Ok(());
        }
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/c", "start", "", "ssh", &alias]);
        adb::hide_console(&mut cmd);
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\"\n  activate\n  do script \"ssh {alias}\"\nend tell"
        );
        std::process::Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let attempts: [(&str, Vec<&str>); 5] = [
            ("x-terminal-emulator", vec!["-e", "ssh", &alias]),
            ("gnome-terminal", vec!["--", "ssh", &alias]),
            ("konsole", vec!["-e", "ssh", &alias]),
            ("xfce4-terminal", vec!["-x", "ssh", &alias]),
            ("xterm", vec!["-e", "ssh", &alias]),
        ];
        for (bin, args) in attempts {
            if std::process::Command::new(bin).args(&args).spawn().is_ok() {
                return Ok(());
            }
        }
        Err(format!("No terminal was found. Run `ssh {alias}` in yours."))
    }
}

/// VS Code, connected to the phone through Remote-SSH, in the guest's home.
#[tauri::command]
pub fn remote_open_vscode(app: AppHandle, id: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    // The Mac App Store edition: VS Code reads the real ~/.ssh/config, and the
    // phone's `Host` block is only in the app's own folder (store.rs).
    if crate::store::sandboxed() {
        return Err("This edition of Open Android DeX can't open VS Code on the phone.".into());
    }
    let phone = find(&id)?;
    let home = if phone.user == "root" { "/root".to_string() } else { format!("/home/{}", phone.user) };
    let url = format!("vscode://vscode-remote/ssh-remote+{}{}", phone.alias, home);
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ── the ProxyCommand ───────────────────────────────────────────────────────

/// `open-android-dex ssh-proxy <phone-id>`: what each phone's `Host` block runs.
///
/// Handled before Tauri is touched — no window, no single-instance check, no
/// log plugin — and the process exits as soon as the connection does: stdin is
/// read on a thread that a returning `main` would otherwise wait on. stdout is
/// the SSH connection itself, so nothing may print to it; the one sentence a
/// failure earns goes to stderr, which ssh shows.
pub fn run_cli() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("ssh-proxy") {
        return None;
    }
    let Some(id) = args.next() else {
        eprintln!("Open Android DeX: usage: ssh-proxy <phone id>");
        return Some(2);
    };
    dexremote::pc::ignore_hangup();
    let run = || -> Result<(), String> {
        let phone: EndpointId = id.parse().map_err(|_| format!("{id} is not a phone id"))?;
        let key = computer()?.endpoint_key().map_err(|e| e.to_string())?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async {
            let client = Client::bind(key).await.map_err(|e| e.to_string())?;
            let result = client.proxy_stdio(phone).await.map_err(|e| e.to_string());
            client.close().await;
            result
        })
    };
    Some(match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Open Android DeX: {e}");
            255
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(id: &str, ok: bool) -> PhoneAnswer {
        serde_json::from_value(serde_json::json!({ "ok": ok, "available": true, "id": id, "name": "Galaxy S24" })).unwrap()
    }

    #[test]
    fn a_phone_on_adb_is_known_by_the_id_it_says_now() {
        let id = |seed: u8| dexremote::iroh::SecretKey::from_bytes(&[seed; 32]).public().to_string();
        assert_eq!(id_from(&says(&id(1), true)), Ok(id(1)));
        for no_id in ["", "../../x", "R5CT30ABCDE", "desktop=1&x"] {
            assert!(id_from(&says(no_id, true)).is_err(), "{no_id:?}");
        }
        assert!(id_from(&says(&id(1), false)).is_err());
        // Its window opens without a pairing, and knows that adb is its only way.
        met("a serial", &id(1), "Galaxy S24", false);
        let phone = remote_desktop_phone(id(1)).unwrap();
        assert_eq!((phone.name.as_str(), phone.remote, phone.shows), ("Galaxy S24", false, None));
        // A Linux without a desktop shows Messages alone, and may get a desktop later.
        for program in [Some("Messages"), None] {
            crate::remote_desktop::note_shows(&id(1), program);
            assert_eq!(remote_desktop_phone(id(1)).unwrap().shows, program);
        }
        assert!(remote_desktop_phone(id(9)).is_err(), "no window for one that was never here");
    }

    #[test]
    fn a_phones_name_fits_a_title() {
        assert_eq!(name_from(" Pixel\n8\u{7} "), "Pixel8");
        assert_eq!(name_from("\u{1b}\n"), "Phone");
        assert_eq!(name_from(&"x".repeat(500)).len(), 60);
    }
}
