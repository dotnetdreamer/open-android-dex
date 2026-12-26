//! The game controls' editor (doc/game-mode.md, "The editor"): a window of
//! the app's webview, opened over the game's window at its picture's size,
//! with a still of the game in it and the controls on top
//! (src/features/game). A frozen frame is easier to aim at than a moving one,
//! and while the editor is open the game's window is not in front, so nothing
//! presses the game by accident.
//!
//! The editor's commands answer only the editor of a window that is open, with
//! what that window's side says to them (page.rs): in this program, or, where
//! this run is nothing but the page, in the other one (apart.rs).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use super::page::{Answer, Ask, Counter, Desk, Place, GONE, MIN_W};
use super::Session;

struct Open {
    desk: Arc<dyn Desk>,
    /// Files this editor exported: the only ones it may show in Finder or Explorer.
    exported: HashSet<PathBuf>,
}

fn editors() -> &'static Mutex<HashMap<u64, Open>> {
    static E: OnceLock<Mutex<HashMap<u64, Open>>> = OnceLock::new();
    E.get_or_init(Default::default)
}

fn label(id: u64) -> String {
    format!("game-{id}")
}

/// The editor for `session`'s game, over its window — or brought forward, if it is open.
/// On a thread of its own: a window built from the main thread or a window's deadlocks on Windows.
pub fn open(app: &tauri::AppHandle, session: Arc<Session>) {
    if forward(app, session.id) {
        return;
    }
    let Some(counter) = Counter::open(&session) else { return };
    let (pkg, title, place) = (counter.pkg().to_string(), counter.title(), counter.place());
    match show(app, session.id, &title, place, Arc::new(counter)) {
        Ok(()) => log::info!("game: {pkg}: the editor is open{}", if place.is_some() { ", over the game's picture" } else { "" }),
        Err(e) => log::warn!("game: {pkg}: the editor did not open: {e}"),
    }
}

/// The editor of the window `id` brought forward. False: there is none.
pub(super) fn forward(app: &tauri::AppHandle, id: u64) -> bool {
    let Some(w) = app.get_webview_window(&label(id)) else { return false };
    let _ = w.unminimize();
    let _ = w.set_focus();
    true
}

/// The editor's window for the game's window `id`, at `place`. What its page asks goes to `desk`.
pub(super) fn show(app: &tauri::AppHandle, id: u64, title: &str, place: Option<Place>, desk: Arc<dyn Desk>) -> tauri::Result<()> {
    editors().lock().unwrap().insert(id, Open { desk, exported: HashSet::new() });
    let mut b = WebviewWindowBuilder::new(app, label(id), WebviewUrl::App(format!("index.html#game={id}").into()))
        .title(title)
        .resizable(false)
        .maximizable(false)
        .background_color(tauri::window::Color(9, 11, 16, 255))
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
    b = match place {
        Some(p) => b.inner_size(p.w, p.h).position(p.x, p.y),
        None => b.inner_size(MIN_W, 720.0).center(),
    };
    let w = b.build()?;
    // The title bar is above the content: the content is moved to where the picture is.
    if let (Some(p), Ok(inner), Ok(outer), Ok(scale)) = (place, w.inner_position(), w.outer_position(), w.scale_factor()) {
        let want = (p.x * scale, p.y * scale);
        let off = (inner.x as f64 - outer.x as f64, inner.y as f64 - outer.y as f64);
        let _ = w.set_position(tauri::PhysicalPosition::new((want.0 - off.0).round() as i32, (want.1 - off.1).round() as i32));
    }
    // Windows shows a window built here without making it the one in front: the game's
    // window, another thread's, keeps the keyboard, and the editor opens behind it and
    // behind any window over that (seen with the phone's desktop open). Asked for again,
    // as the editor's second Set up does, it comes forward.
    #[cfg(windows)]
    let _ = w.set_focus();
    Ok(())
}

/// The window `id` closed: its editor goes too.
pub fn closed(app: &tauri::AppHandle, id: u64) {
    editors().lock().unwrap().remove(&id);
    if let Some(w) = app.get_webview_window(&label(id)) {
        let _ = w.close();
    }
}

/// Whose editor `window` is; no other window has one.
fn id_of(window: &WebviewWindow) -> Result<u64, String> {
    window.label().strip_prefix("game-").and_then(|s| s.parse().ok()).ok_or_else(|| "not a game controls editor".into())
}

/// What the page in `window` asks, answered by its game's side, which may take a while.
async fn asked(window: &WebviewWindow, ask: Ask) -> Result<Answer, String> {
    let id = id_of(window)?;
    let desk = editors().lock().unwrap().get(&id).map(|o| o.desk.clone()).ok_or(GONE)?;
    tauri::async_runtime::spawn_blocking(move || desk.ask(ask)).await.map_err(|e| e.to_string())?
}

/// An answer that is a value.
fn value(answer: Answer) -> Value {
    match answer {
        Answer::Value(v) => v,
        Answer::Bytes(_) => Value::Null,
    }
}

// The commands: what each asks for is said at `Ask`.

#[tauri::command]
pub async fn game_editor_load(window: WebviewWindow) -> Result<Value, String> {
    asked(&window, Ask::Load).await.map(value)
}

#[tauri::command]
pub async fn game_still(window: WebviewWindow) -> Result<tauri::ipc::Response, String> {
    match asked(&window, Ask::Still).await? {
        Answer::Bytes(still) => Ok(tauri::ipc::Response::new(still)),
        Answer::Value(_) => Err("no picture".into()),
    }
}

#[tauri::command]
pub async fn game_warned(window: WebviewWindow) -> Result<(), String> {
    asked(&window, Ask::Warned).await.map(drop)
}

/// Done closes the editor too.
#[tauri::command]
pub async fn game_save(window: WebviewWindow, controls: Value, shape: String) -> Result<(), String> {
    asked(&window, Ask::Save { controls, shape }).await?;
    let _ = window.close();
    Ok(())
}

#[tauri::command]
pub async fn game_export(window: WebviewWindow, controls: Value, shape: String) -> Result<String, String> {
    let path = value(asked(&window, Ask::Export { controls, shape }).await?).as_str().unwrap_or_default().to_string();
    if let Some(o) = editors().lock().unwrap().get_mut(&id_of(&window)?) {
        o.exported.insert(PathBuf::from(&path));
    }
    Ok(path)
}

#[tauri::command]
pub async fn game_import(window: WebviewWindow, text: String, shape: String) -> Result<Value, String> {
    asked(&window, Ask::Import { text, shape }).await.map(value)
}

/// An exported file, shown in Finder or Explorer.
#[tauri::command]
pub async fn game_reveal(window: WebviewWindow, path: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    let ours = editors().lock().unwrap().get(&id_of(&window)?).is_some_and(|o| o.exported.contains(&path));
    if !ours {
        return Err("Only a file this editor saved can be shown.".into());
    }
    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| e.to_string())
}
