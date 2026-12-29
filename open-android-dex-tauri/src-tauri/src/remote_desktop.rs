//! A paired phone's Linux desktop, in a window of its own.
//!
//! On the phone, XFCE runs behind Xvnc, and websockify serves the viewer page
//! and the VNC WebSocket on one loopback port (linux-rt.sh). This puts that
//! port on this computer's loopback through the same tunnel `ssh` uses
//! ([`dexremote::pc::Desktop`]) and shows it: the phone's own viewer page
//! (dex.html, with `ctx=pc`) in a frame, inside a page of ours that owns
//! everything around it — reaching the phone, having the desktop started,
//! saying what is happening while that takes a minute, bringing the picture
//! back after the network drops, and fullscreen.
//!
//! The viewer is a frame rather than the window's own page because it comes
//! from the phone's Linux, where anything running as root can rewrite it. The
//! window's own page is given the app's IPC; a frame from another origin is
//! not — no capability names one (see capabilities/phone-desktop.json), and
//! Tauri refuses every command from a remote origin that none does. The most a
//! rewritten page can do is draw inside its rectangle and post messages, which
//! the window checks.
//!
//! Files dropped on the window go onto the guest's Desktop over SFTP, in the
//! same tunnel ([`dexremote::sftp`]); and while the window is open, what Linux
//! sends this computer — Thunar's Send To, the dock's "Send to computer" — is
//! fetched from its outbox into Downloads ([`dexremote::outbox`], [`inbox`]).
//! Both go through the tunnel whichever way the picture comes (remote_usb.rs
//! brings it over adb), so they belong to the window, not to the viewer.
//! The clipboard is the window page's own business (clipboardShare.ts),
//! through the clipboard plugin.
//!
//! Design record: doc/remote-access.md, "The desktop, in a window".

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dexremote::computer::Phone;
use dexremote::iroh::EndpointId;
use dexremote::outbox::{self, Received};
use dexremote::pc::{self, Desktop, DialError, PathKind};
use dexremote::proto::{DesktopSize, Refusal};
use dexremote::sftp::{self, CancellationToken, Guest, Progress, Report};
use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// What a desktop window hears while it is open.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DesktopEvent {
    /// The phone is starting the desktop, which can take a minute.
    Starting,
    /// The path to the phone: straight there or through a relay, its round
    /// trip, and where it runs in the title's words (Wi-Fi, Remote, Remote
    /// (relay)). The window sets the picture's quality from it.
    Path { direct: bool, rtt_ms: u64, route: Option<&'static str> },
}

/// What a desktop window hears of what Linux sends this computer.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum InboxEvent {
    /// Linux sent this computer something, and it is on its way: its name.
    Receiving { name: String },
    /// …and here it is, in Downloads.
    Received(Received),
}

/// How opening the desktop went.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Opened {
    /// Up: the viewer page, password included, to load in the frame.
    Up { url: String },
    /// Not running, and the window did not ask for it to start.
    Stopped,
    /// Not now, in a sentence. `again`: it may pass by itself — the phone
    /// offline for a moment, Linux being updated — so trying again later is
    /// worth it; otherwise it takes someone at the phone.
    Failed { message: String, again: bool },
}

/// One window's way to its phone: the tunnel, the port the viewer is served
/// on, and where path changes go. It lives as long as the window, across any
/// number of reconnects, so the frame's origin never changes under it.
struct Link {
    desktop: Arc<Desktop>,
    port: u16,
    events: Arc<Mutex<Option<Channel<DesktopEvent>>>>,
    tasks: [JoinHandle<()>; 3],
}

fn links() -> &'static Mutex<HashMap<String, Link>> {
    static LINKS: OnceLock<Mutex<HashMap<String, Link>>> = OnceLock::new();
    LINKS.get_or_init(Default::default)
}

/// One window's fetching of what Linux sends it, for as long as the window is
/// open — over adb or through the tunnel, the files come the same way.
struct Inbox {
    /// Cancelled, never aborted, so that a file half fetched is taken back
    /// rather than left in Downloads.
    cancel: CancellationToken,
    events: Arc<Mutex<Option<Channel<InboxEvent>>>>,
    /// What this window has saved, the only paths its "Show" may reveal.
    received: Arc<Mutex<Vec<PathBuf>>>,
}

fn inboxes() -> &'static Mutex<HashMap<String, Inbox>> {
    static INBOXES: OnceLock<Mutex<HashMap<String, Inbox>>> = OnceLock::new();
    INBOXES.get_or_init(Default::default)
}

/// One window per phone, named after it.
pub(crate) fn label_for(id: &str) -> String {
    format!("desktop-{}", &id[..id.len().min(16)])
}

/// The windows onto a Linux without a desktop, by their labels, and the program
/// that fills its screen: such a window speaks of that program, and not of a
/// desktop that is not there.
fn program_windows() -> &'static Mutex<HashMap<String, &'static str>> {
    static WINDOWS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    WINDOWS.get_or_init(Default::default)
}

/// The program that is all the window `label` shows; none where it shows a desktop.
pub(crate) fn shows(label: &str) -> Option<&'static str> {
    program_windows().lock().unwrap().get(label).copied()
}

/// What the phone's Linux shows, from the one who has just asked the phone: said
/// before its window is opened. A phone may get a desktop later, or lose it.
pub(crate) fn note_shows(id: &str, program: Option<&'static str>) {
    let (label, mut windows) = (label_for(id), program_windows().lock().unwrap());
    match program {
        Some(program) => windows.insert(label, program),
        None => windows.remove(&label),
    };
}

/// There is a window onto the phone's Linux.
pub(crate) fn is_open(app: &AppHandle, id: &str) -> bool {
    app.get_webview_window(&label_for(id)).is_some()
}

/// The phone's Linux is up. A window that had to say it was closed goes on by
/// itself (DesktopCards.tsx); any other one has nothing to do with this word.
pub(crate) fn runs(app: &AppHandle, id: &str) {
    let _ = app.emit_to(label_for(id).as_str(), "desktop:runs", ());
}

/// Closes the window that shows one program of a phone: its Linux goes, and
/// that program with it. A window onto a desktop stays, for so does that Linux.
pub(crate) fn close_program(app: &AppHandle, id: &str) {
    let label = label_for(id);
    if shows(&label).is_none() {
        return;
    }
    note_shows(id, None);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.close();
    }
}

/// A phone's own screen in a window (Remote desktop, the phone's Android
/// screen rather than its Linux): a window of its own, beside the desktop's.
pub(crate) fn phone_label_for(id: &str) -> String {
    format!("phonescreen-{}", &id[..id.len().min(16)])
}

/// The title for whichever window `label` is: the phone's Linux, or the
/// phone's own screen.
///
/// The phone, what the window shows of it, and how the window reaches it.
pub(crate) fn title_for_window(label: &str, name: &str, route: Option<&str>) -> String {
    let what = match label {
        _ if label.starts_with("phonescreen-") => "Remote desktop",
        _ => shows(label).unwrap_or("Linux"),
    };
    match route {
        Some(route) => format!("{name} — {what} · {route}"),
        None => format!("{name} — {what}"),
    }
}

/// The tunnel's path, in the words of a title. A direct path on the local
/// network is Wi-Fi — the phone's half of it always is — and one across the
/// internet is remote, whether the phone is on mobile data or someone else's
/// Wi-Fi.
fn route_for(kind: PathKind) -> &'static str {
    match kind {
        PathKind::Local => "Wi-Fi",
        PathKind::Internet => "Remote",
        PathKind::Relay => "Remote (relay)",
    }
}

/// The window's link, made on its first connect.
async fn link(
    window: &WebviewWindow,
    paired: &Phone,
    phone: EndpointId,
) -> Result<(Arc<Desktop>, u16, Arc<Mutex<Option<Channel<DesktopEvent>>>>), String> {
    let label = window.label();
    let existing = |map: &HashMap<String, Link>| map.get(label).map(|l| (l.desktop.clone(), l.port, l.events.clone()));
    if let Some(found) = existing(&links().lock().unwrap()) {
        return Ok(found);
    }
    let client = crate::remote::client().await?;
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|e| format!("cannot open a local port for the desktop: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let desktop = Desktop::new(client, phone);
    let events: Arc<Mutex<Option<Channel<DesktopEvent>>>> = Arc::default();

    let mut map = links().lock().unwrap();
    // A second connect raced this one in (React runs a window's first effect
    // twice in development): keep the first, and let this listener go.
    if let Some(found) = existing(&map) {
        return Ok(found);
    }
    let serve = {
        let desktop = desktop.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = desktop.serve(listener).await {
                log::warn!("remote: the desktop's local port failed: {e}");
            }
        })
    };
    let watch = tauri::async_runtime::spawn(watch_path(desktop.clone(), events.clone(), window.clone(), paired.name.clone()));
    // A phone whose daemon was started again — the app updated, the end of a
    // DeX session — never says the old connection died; this notices.
    let alive = tauri::async_runtime::spawn(desktop.clone().keep_alive());
    map.insert(label.to_string(), Link { desktop: desktop.clone(), port, events: events.clone(), tasks: [serve, watch, alive] });
    Ok((desktop, port, events))
}

/// How often the outbox is looked at while the window is open, how often
/// this computer says it is the one looking, and how long a phone that could
/// not be reached is left before the next try.
const INBOX_EVERY: Duration = Duration::from_secs(2);
const SEEN_EVERY: Duration = Duration::from_secs(5);
const INBOX_RETRY: Duration = Duration::from_secs(15);

/// While the window is open: this computer's Send To entry kept in the guest,
/// its outbox there looked at every two seconds, and whatever Linux sent
/// fetched into Downloads, the window told as it goes (see dexremote::outbox).
/// One SFTP session for all of it, opened again when the phone drops it.
async fn inbox(
    app: AppHandle,
    phone: Phone,
    events: Arc<Mutex<Option<Channel<InboxEvent>>>>,
    received: Arc<Mutex<Vec<PathBuf>>>,
    cancel: CancellationToken,
) {
    let downloads = match app.path().download_dir() {
        Ok(dir) => dir,
        Err(e) => return log::warn!("remote: no Downloads folder to fetch into: {e}"),
    };
    let me = (|| -> Result<_, String> {
        let c = crate::remote::computer()?;
        let seed = c.ssh_key_seed().map_err(|e| e.to_string())?;
        let id = c.endpoint_key().map_err(|e| e.to_string())?.public();
        Ok((seed, outbox::Me::new(&id, &dexremote::computer::computer_name())))
    })();
    let (seed, me) = match me {
        Ok(me) => me,
        Err(e) => return log::warn!("remote: cannot fetch what Linux sends: {e}"),
    };
    let tell = |event: InboxEvent| {
        if let Some(channel) = events.lock().unwrap().as_ref() {
            let _ = channel.send(event);
        }
    };
    let mut session: Option<(Guest, String)> = None;
    let mut seen_at: Option<Instant> = None;
    let mut wait = Duration::from_secs(1);
    let mut said = false;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = cancel.cancelled() => break,
        }
        wait = INBOX_EVERY;
        if session.is_none() {
            let opened = async {
                let client = crate::remote::client().await.map_err(sftp::PutError::Link)?;
                let guest = Guest::open(&client, &phone, &seed).await?;
                let set_up = async {
                    let home = guest.home().await?;
                    outbox::install(&guest, &home, &me, true).await?;
                    Ok::<_, sftp::PutError>(home)
                }
                .await;
                match set_up {
                    Ok(home) => Ok((guest, home)),
                    Err(e) => {
                        guest.close().await;
                        Err(e)
                    }
                }
            }
            .await;
            match opened {
                Ok(opened) => {
                    log::info!("remote: Send To → {} is set up in {}'s Linux", me.name, phone.name);
                    session = Some(opened);
                    seen_at = Some(Instant::now());
                    said = false;
                }
                Err(e) => {
                    if !said {
                        log::info!("remote: what Linux sends cannot be fetched yet: {e}");
                        said = true;
                    }
                    wait = INBOX_RETRY;
                    continue;
                }
            }
        }
        let (guest, home) = session.as_ref().expect("opened above");
        let beat = if seen_at.is_none_or(|at| at.elapsed() >= SEEN_EVERY) {
            outbox::heartbeat(guest, home, &me).await.map(|()| seen_at = Some(Instant::now()))
        } else {
            Ok(())
        };
        let fetched = match beat {
            Ok(()) => {
                outbox::fetch(guest, home, &me, &downloads, |name| tell(InboxEvent::Receiving { name: name.to_string() }), &cancel)
                    .await
            }
            Err(e) => Err(e),
        };
        match fetched {
            Ok(batches) => {
                for batch in batches {
                    let dir = Path::new(&batch.dir);
                    received.lock().unwrap().extend(batch.landed.iter().map(|name| dir.join(name)));
                    log::info!("remote: saved {} item(s) from {} to {}", batch.landed.len(), phone.name, batch.dir);
                    tell(InboxEvent::Received(batch));
                }
            }
            Err(e) => {
                log::info!("remote: the outbox went away ({e}); opening it again");
                if let Some((guest, _)) = session.take() {
                    guest.close().await;
                }
                wait = INBOX_RETRY;
            }
        }
    }
    if let Some((guest, _)) = session {
        guest.close().await;
    }
}

/// The path, to the window, when it changes enough to matter: from relayed to
/// direct (hole punching gets there a few seconds after every connect) or by
/// a noticeable step in round trip. And to its title — while the window is on
/// the tunnel: on adb, remote_usb.rs says so itself.
async fn watch_path(
    desktop: Arc<Desktop>,
    events: Arc<Mutex<Option<Channel<DesktopEvent>>>>,
    window: WebviewWindow,
    name: String,
) {
    let mut last: Option<(bool, u64, Option<&'static str>)> = None;
    let mut titled: Option<&'static str> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let route = desktop.path_kind().map(route_for);
        if crate::remote_usb::streaming(window.label()) {
            titled = None;
        } else if let Some(route) = route {
            if titled != Some(route) {
                let _ = window.set_title(&title_for_window(window.label(), &name, Some(route)));
                titled = Some(route);
            }
        }
        let Some((direct, rtt)) = desktop.path() else { continue };
        let moved = match last {
            Some((was_direct, was_rtt, was_route)) => was_direct != direct || was_rtt.abs_diff(rtt) >= 10 || was_route != route,
            None => true,
        };
        if !moved {
            continue;
        }
        last = Some((direct, rtt, route));
        if let Some(channel) = events.lock().unwrap().as_ref() {
            let _ = channel.send(DesktopEvent::Path { direct, rtt_ms: rtt, route });
        }
    }
}

/// The copy each window has in flight, to cancel by — numbered, so a copy
/// that finishes after its window was closed and opened again cannot take the
/// new window's with it.
fn copies() -> &'static Mutex<HashMap<String, (u64, CancellationToken)>> {
    static COPIES: OnceLock<Mutex<HashMap<String, (u64, CancellationToken)>>> = OnceLock::new();
    COPIES.get_or_init(Default::default)
}

/// The window is gone: so is its port, and the phone is told rather than left
/// to time the connection out — it stays awake for as long as it believes
/// someone is looking. A copy still going is stopped, and takes back what it
/// was in the middle of; so does a fetch from the outbox.
pub fn window_closed(label: &str) {
    if let Some((_, copy)) = copies().lock().unwrap().remove(label) {
        copy.cancel();
    }
    if let Some(inbox) = inboxes().lock().unwrap().remove(label) {
        inbox.cancel.cancel();
    }
    // Its port over adb too, when it had one.
    crate::remote_usb::window_closed(label);
    let Some(link) = links().lock().unwrap().remove(label) else { return };
    for task in &link.tasks {
        task.abort();
    }
    link.desktop.close();
    log::info!("remote: closed the desktop window {label}");
}

/// The app is exiting. A window that only ever went over adb has an inbox and
/// no link.
pub fn close_all() {
    let mut labels: Vec<String> = links().lock().unwrap().keys().cloned().collect();
    labels.extend(inboxes().lock().unwrap().keys().cloned());
    labels.sort();
    labels.dedup();
    for label in labels {
        window_closed(&label);
    }
}

/// The port a window's viewer is served on, for its navigation rule.
fn port_of(label: &str) -> Option<u16> {
    links().lock().unwrap().get(label).map(|l| l.port)
}

/// Where a desktop window may go: its own page — bundled, or from the dev
/// server in development — and the phone's viewer on its own port. Nowhere
/// else: not a link in the guest, and not the phone page's `dexremote:`, which
/// is LinuxActivity's to catch.
fn may_navigate(label: &str, dev: Option<&Url>, url: &Url) -> bool {
    match url.scheme() {
        // A frame before its page.
        "about" => true,
        // tauri://localhost, or http://tauri.localhost where the webview
        // cannot serve a scheme of its own.
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" if url.host_str() == Some("tauri.localhost") => true,
        _ if dev.is_some_and(|dev| dev.origin() == url.origin()) => true,
        "http" => url.host_str() == Some("127.0.0.1") && url.port().is_some() && url.port() == port_of(label),
        _ => false,
    }
}

/// Logical size for a new desktop window: most of the screen the app's main
/// window is on, so the desktop is not shrunk much before F11 makes it exact.
fn window_size(app: &AppHandle) -> (f64, f64) {
    let monitor = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return (1280.0, 800.0) };
    let scale = monitor.scale_factor();
    let area = monitor.work_area().size;
    let (w, h) = (f64::from(area.width) / scale, f64::from(area.height) / scale);
    ((w * 0.85).round().max(800.0), (h * 0.85).round().max(520.0))
}

/// Open a phone's desktop window, or bring it to the front if it is open.
/// Async because a window built on the main thread from a synchronous command
/// deadlocks on Windows.
#[tauri::command]
pub async fn remote_open_desktop(app: AppHandle, id: String) -> Result<(), String> {
    let name = crate::remote::desktop_name(&id)?;
    let label = label_for(&id);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        // Where it says that the desktop has stopped, it starts it now, as by its own button
        // (DesktopCards.tsx): whoever opens it does not want to press once more in there.
        let _ = app.emit_to(label.as_str(), "desktop:again", ());
        return Ok(());
    }
    let (w, h) = window_size(&app);
    // One program needs no window as large as a desktop, and is as large as the window:
    // a smaller one is less for the phone to draw and to send. The edge can be dragged.
    let alone = shows(&label).is_some();
    let ((w, h), least) = if alone { ((w.min(1080.0), h.min(760.0)), (420.0, 420.0)) } else { ((w, h), (640.0, 420.0)) };
    let rule = label.clone();
    let dev = if tauri::is_dev() { app.config().build.dev_url.clone() } else { None };
    WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(format!("index.html#desktop={id}").into()))
        .title(title_for_window(&label, &name, None))
        .inner_size(w, h)
        .min_inner_size(least.0, least.1)
        .center()
        .background_color(tauri::window::Color(9, 11, 16, 255))
        // Nothing kept between windows: each one serves the viewer on a new
        // port, and a cached copy of a page the phone has since updated is the
        // one thing worth less than none.
        .incognito(true)
        .on_navigation(move |url| may_navigate(&rule, dev.as_ref(), url))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(|e| e.to_string())?;
    log::info!("remote: opened a desktop window for {name}");
    Ok(())
}

/// From a desktop window: reach the phone, and have its desktop up — started
/// at `width`×`height` (the screen's logical size) when `start` and it is not
/// running. Without `start` a stopped desktop stays stopped: that is how a
/// window coming back after a drop asks, so that a desktop someone logged out
/// of is not booted up again behind them.
#[tauri::command]
pub async fn remote_desktop_connect(
    window: WebviewWindow,
    id: String,
    width: u32,
    height: u32,
    start: bool,
    events: Channel<DesktopEvent>,
) -> Result<Opened, String> {
    // A window reaches its own phone and no other.
    if window.label() != label_for(&id) {
        return Err("this window belongs to another phone".into());
    }
    let paired = crate::remote::find(&id)?;
    let phone: EndpointId = id.parse().map_err(|_| "not a phone id".to_string())?;
    let (desktop, port, channel) = link(&window, &paired, phone).await?;
    *channel.lock().unwrap() = Some(events.clone());
    let size = start.then_some(DesktopSize { w: width, h: height });
    let result = desktop
        .open(size, move || {
            let _ = events.send(DesktopEvent::Starting);
        })
        .await;
    Ok(match result {
        Ok(login) => {
            log::info!("remote: the desktop is up ({})", match login.size {
                Some(s) => format!("{}x{}", s.w, s.h),
                None => "size unknown".into(),
            });
            Opened::Up { url: pc::desktop_url(port, &login) }
        }
        Err(DialError::Refused(Refusal::DesktopStopped)) => Opened::Stopped,
        Err(e) => {
            log::info!("remote: no desktop: {e}");
            let again = matches!(
                e,
                DialError::Unreachable | DialError::Other(_) | DialError::Refused(Refusal::LinuxInstalling)
            );
            Opened::Failed { message: e.to_string(), again }
        }
    })
}

/// The desktop app's own page, as a browser names it in `Origin`: bundled
/// (tauri://localhost on macOS and Linux, http://tauri.localhost on Windows)
/// or, in development, the dev server.
pub(crate) fn app_origins(app: &AppHandle) -> Vec<String> {
    let mut origins: Vec<String> =
        ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].map(String::from).to_vec();
    if tauri::is_dev() {
        if let Some(dev) = app.config().build.dev_url.as_ref() {
            origins.push(dev.origin().ascii_serialization());
        }
    }
    origins
}

/// How a window reaches its phone's desktop as video through the tunnel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelVideo {
    /// The WebSocket to open: this window's port, and its token.
    pub url: String,
    /// Where the path runs, in the title's words; the window's bitrate goes by it.
    pub route: Option<&'static str>,
}

/// From a desktop window off adb: does its phone carry the desktop as video
/// through the tunnel (LinuxStream, by the daemon's `stream` op)? `Some` with
/// the WebSocket to open if it does — this window's own port, which then
/// takes `/stream/<token>` from this window's page alone — and `None` for a
/// phone whose app is older, which leaves the viewer page. `events` hears the
/// path as it changes, as `remote_desktop_connect`'s does.
#[tauri::command]
pub async fn remote_desktop_stream(
    window: WebviewWindow,
    id: String,
    events: Channel<DesktopEvent>,
) -> Result<Option<TunnelVideo>, String> {
    if window.label() != label_for(&id) {
        return Err("this window belongs to another phone".into());
    }
    let paired = crate::remote::find(&id)?;
    let phone: EndpointId = id.parse().map_err(|_| "not a phone id".to_string())?;
    let (desktop, port, channel) = link(&window, &paired, phone).await?;
    *channel.lock().unwrap() = Some(events);
    if !desktop.can_stream().await.map_err(|e| e.to_string())? {
        log::info!("remote: {}'s app has no desktop video; the viewer page it is", paired.name);
        return Ok(None);
    }
    let token = desktop.allow_stream(app_origins(window.app_handle()));
    let route = desktop.path_kind().map(route_for);
    log::info!("remote: the desktop goes as video through the tunnel ({})", route.unwrap_or("path unknown"));
    Ok(Some(TunnelVideo { url: format!("ws://127.0.0.1:{port}/stream/{token}"), route }))
}

/// Open a window on a paired phone's own screen (Remote desktop), or bring it
/// to the front if it is open. Portrait, like the phone: the picture keeps its
/// shape in whatever size the window is given.
#[tauri::command]
pub async fn remote_open_phone(app: AppHandle, id: String) -> Result<(), String> {
    let phone = crate::remote::find(&id)?;
    let label = phone_label_for(&phone.id);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return Ok(());
    }
    let (_, h) = window_size(&app);
    let height = (h * 0.95).max(560.0);
    let width = (height * 0.5).round().max(320.0);
    let rule = label.clone();
    let dev = if tauri::is_dev() { app.config().build.dev_url.clone() } else { None };
    // The window's own choices from last time, in its address: the window is
    // private (incognito), so its storage goes when it closes.
    let mut page = format!("index.html#phone={}", phone.id);
    if let Some(v) = read_phone_views().get(&phone.id) {
        if let Some(q) = &v.quality {
            page.push_str(&format!("&quality={q}"));
        }
        if let Some(s) = v.scale {
            page.push_str(&format!("&scale={s}"));
        }
        if let Some(s) = &v.sound {
            page.push_str(&format!("&sound={s}"));
        }
    }
    WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(page.into()))
        .title(title_for_window(&label, &phone.name, None))
        .inner_size(width, height)
        .min_inner_size(300.0, 420.0)
        .center()
        .background_color(tauri::window::Color(9, 11, 16, 255))
        .incognito(true)
        .on_navigation(move |url| may_navigate(&rule, dev.as_ref(), url))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()
        .map_err(|e| e.to_string())?;
    log::info!("remote: opened a phone screen window for {}", phone.name);
    Ok(())
}

/// A phone screen window's own choices, one entry per phone: kept here
/// because the window is private (incognito) and its storage goes with it.
#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct PhoneViewChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<f64>,
    /// Where the phone's sound plays: "phone", "here" (this computer), "both" or "off".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
}

fn phone_views_path() -> Result<std::path::PathBuf, String> {
    Ok(crate::remote::computer()?.state_dir().join("phone-views.json"))
}

fn read_phone_views() -> std::collections::BTreeMap<String, PhoneViewChoice> {
    phone_views_path()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// From a phone screen window: its quality, Picture size or Sound, kept for
/// the next time it opens. Only the values the window offers are kept.
#[tauri::command]
pub fn remote_phone_view_set(id: String, quality: Option<String>, scale: Option<f64>, sound: Option<String>) -> Result<(), String> {
    crate::remote::find(&id)?;
    let path = phone_views_path()?;
    let mut all = read_phone_views();
    let choice = all.entry(id).or_default();
    if let Some(q) = quality.filter(|q| matches!(q.as_str(), "low" | "medium" | "high")) {
        choice.quality = Some(q);
    }
    if let Some(s) = scale.filter(|s| [1.0, 0.75, 0.5, 0.333].contains(s)) {
        choice.scale = Some(s);
    }
    if let Some(s) = sound.filter(|s| matches!(s.as_str(), "phone" | "here" | "both" | "off")) {
        choice.sound = Some(s);
    }
    // Whole or not at all: written beside, then renamed over.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// From a phone screen window: the WebSocket to its phone's screen through
/// the tunnel (the daemon's `phone` op, Remote desktop's PhoneStream), this
/// window's own port with `/phone/<token>`, which takes it from this
/// window's page alone. `events` hears the path as it changes.
#[tauri::command]
pub async fn remote_phone_stream(
    window: WebviewWindow,
    id: String,
    events: Channel<DesktopEvent>,
) -> Result<TunnelVideo, String> {
    if window.label() != phone_label_for(&id) {
        return Err("this window belongs to another phone".into());
    }
    let paired = crate::remote::find(&id)?;
    let phone: EndpointId = id.parse().map_err(|_| "not a phone id".to_string())?;
    let (desktop, port, channel) = link(&window, &paired, phone).await?;
    *channel.lock().unwrap() = Some(events);
    let token = desktop.allow_stream(app_origins(window.app_handle()));
    let route = desktop.path_kind().map(route_for);
    log::info!("remote: the phone's screen through the tunnel ({})", route.unwrap_or("path unknown"));
    Ok(TunnelVideo { url: format!("ws://127.0.0.1:{port}/phone/{token}"), route })
}

/// Files dropped on a desktop window, onto the Desktop of that phone's Linux:
/// over SFTP in the tunnel, logged in with the pairing's key, never over
/// anything already there (see dexremote::sftp). `events` hears the progress
/// ten times a second. One copy per window at a time — the window queues the
/// drops that arrive during one.
#[tauri::command]
pub async fn remote_desktop_put(
    window: WebviewWindow,
    id: String,
    paths: Vec<String>,
    events: Channel<Progress>,
) -> Result<Report, String> {
    let label = window.label().to_string();
    if label != label_for(&id) {
        return Err("this window belongs to another phone".into());
    }
    let phone = crate::remote::find(&id)?;
    let seed = crate::remote::computer()?.ssh_key_seed().map_err(|e| e.to_string())?;
    let client = crate::remote::client().await?;
    let cancel = CancellationToken::new();
    let number = {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut copies = copies().lock().unwrap();
        if copies.contains_key(&label) {
            return Err("a copy is already running in this window".into());
        }
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        copies.insert(label.clone(), (number, cancel.clone()));
        number
    };
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    log::info!("remote: copying {} dropped item(s) to the desktop on {}", paths.len(), phone.name);
    let result = sftp::put(&client, &phone, &seed, &paths, sftp::DESKTOP, |p| {
        let _ = events.send(p.clone());
    }, &cancel)
    .await;
    {
        let mut copies = copies().lock().unwrap();
        if copies.get(&label).is_some_and(|(n, _)| *n == number) {
            copies.remove(&label);
        }
    }
    match result {
        Ok(report) => {
            log::info!(
                "remote: {} {} file(s), {} bytes, to {}{}",
                if report.cancelled { "stopped after" } else { "copied" },
                report.files,
                report.bytes,
                report.dir,
                if report.links + report.unreadable > 0 {
                    format!(" ({} links, {} unreadable, left out)", report.links, report.unreadable)
                } else {
                    String::new()
                }
            );
            Ok(report)
        }
        Err(e) => {
            log::warn!("remote: the copy failed: {e}");
            Err(e.to_string())
        }
    }
}

/// Stop the copy a window has in flight. What it was in the middle of is
/// taken back; what had finished stays.
#[tauri::command]
pub fn remote_desktop_put_cancel(window: WebviewWindow) {
    if let Some((_, copy)) = copies().lock().unwrap().get(window.label()) {
        copy.cancel();
    }
}

/// From a desktop window, once it is open, whichever way it reaches its
/// phone: fetch what Linux sends this computer into Downloads for as long as
/// the window stays open, and tell `events` (see [`inbox`]). Asked again — the
/// page reloaded — the fetching goes on, and tells the new page.
#[tauri::command]
pub async fn remote_desktop_inbox(window: WebviewWindow, id: String, events: Channel<InboxEvent>) -> Result<(), String> {
    let label = window.label().to_string();
    if label != label_for(&id) {
        return Err("this window belongs to another phone".into());
    }
    let paired = crate::remote::find(&id)?;
    let mut inboxes = inboxes().lock().unwrap();
    if let Some(inbox) = inboxes.get(&label) {
        *inbox.events.lock().unwrap() = Some(events);
        return Ok(());
    }
    let inbox = Inbox { cancel: CancellationToken::new(), events: Arc::new(Mutex::new(Some(events))), received: Arc::default() };
    tauri::async_runtime::spawn(self::inbox(
        window.app_handle().clone(),
        paired,
        inbox.events.clone(),
        inbox.received.clone(),
        inbox.cancel.clone(),
    ));
    inboxes.insert(label, inbox);
    Ok(())
}

/// "Show": what Linux sent, in Finder or Explorer — only ever something this
/// window itself saved.
#[tauri::command]
pub fn remote_desktop_reveal(window: WebviewWindow, path: String) -> Result<(), String> {
    let wanted = PathBuf::from(&path);
    let ours = inboxes()
        .lock()
        .unwrap()
        .get(window.label())
        .is_some_and(|inbox| inbox.received.lock().unwrap().iter().any(|p| *p == wanted));
    if !ours {
        return Err("that is not something this window saved".into());
    }
    tauri_plugin_opener::reveal_item_in_dir(&wanted).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_window_goes_to_its_own_page_and_its_own_viewer_only() {
        let label = "desktop-test";
        let go = |url: &str| may_navigate(label, None, &url.parse().unwrap());
        assert!(go("tauri://localhost/index.html#desktop=ab"));
        assert!(go("http://tauri.localhost/index.html"));
        assert!(go("about:blank"));
        // No link yet, so no viewer port is anyone's.
        assert!(!go("http://127.0.0.1:6080/dex.html"));
        assert!(!go("dexremote:open"));
        assert!(!go("https://example.com/"));
        assert!(!go("file:///etc/passwd"));
        assert!(!go("http://localhost:1420/index.html"), "the dev server only in development");
        let dev: Url = "http://localhost:1420".parse().unwrap();
        assert!(may_navigate(label, Some(&dev), &"http://localhost:1420/index.html#desktop=ab".parse().unwrap()));
    }

    #[test]
    fn a_window_is_called_by_what_it_shows() {
        let id = "f00d".repeat(16);
        let (linux, phone) = (label_for(&id), phone_label_for(&id));
        assert_eq!(title_for_window(&linux, "N55", None), "N55 — Linux");
        note_shows(&id, Some("Messages"));
        assert_eq!(title_for_window(&linux, "N55", Some("USB")), "N55 — Messages · USB");
        assert_eq!(title_for_window(&phone, "N55", Some("Wi-Fi")), "N55 — Remote desktop · Wi-Fi");
        // That Linux has got a desktop since.
        note_shows(&id, None);
        assert_eq!(title_for_window(&linux, "N55", Some("USB")), "N55 — Linux · USB");
    }

    #[test]
    fn events_read_as_the_window_expects_them() {
        let path = serde_json::to_string(&DesktopEvent::Path { direct: true, rtt_ms: 23, route: Some("Wi-Fi") }).unwrap();
        assert_eq!(path, r#"{"kind":"path","direct":true,"rttMs":23,"route":"Wi-Fi"}"#);
        let video = serde_json::to_string(&TunnelVideo { url: "ws://127.0.0.1:1/stream/t".into(), route: Some("Remote (relay)") }).unwrap();
        assert_eq!(video, r#"{"url":"ws://127.0.0.1:1/stream/t","route":"Remote (relay)"}"#);
        let failed = serde_json::to_string(&Opened::Failed { message: "x".into(), again: false }).unwrap();
        assert_eq!(failed, r#"{"kind":"failed","message":"x","again":false}"#);
        let progress = serde_json::to_value(Progress { current: "a.jpg".into(), files_done: 1, ..Default::default() }).unwrap();
        assert_eq!(progress["filesDone"], 1);
        assert_eq!(progress["current"], "a.jpg");
        let report = serde_json::to_value(Report { landed: vec!["a (copy 1).jpg".into()], ..Default::default() }).unwrap();
        for key in ["dir", "landed", "files", "bytes", "links", "unreadable", "cancelled"] {
            assert!(report.get(key).is_some(), "the window reads {key}");
        }
        let receiving = serde_json::to_string(&InboxEvent::Receiving { name: "a.pdf".into() }).unwrap();
        assert_eq!(receiving, r#"{"kind":"receiving","name":"a.pdf"}"#);
        let got = Received { dir: "/Users/me/Downloads".into(), landed: vec!["a.pdf".into()], first: Some("/Users/me/Downloads/a.pdf".into()), ..Default::default() };
        let got = serde_json::to_value(InboxEvent::Received(got)).unwrap();
        assert_eq!(got["kind"], "received");
        for key in ["dir", "landed", "first", "files", "bytes", "links", "missing", "failed"] {
            assert!(got.get(key).is_some(), "the window reads {key}");
        }
    }
}
