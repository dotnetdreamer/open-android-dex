//! What the editor's page asks of the window it was opened over
//! (doc/game-mode.md, "The editor"), and what it is answered.
//!
//! The page is in a webview, the window's game with its [`Session`]. For an
//! app's window both are this app. The phone's own screen is another program's
//! window (apps/screen), which has no webview: its page is a program of its own
//! beside it (apart.rs). So all that is asked and answered here is plain data,
//! and nothing in this file knows of a webview.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::layout::{self, Layout, Shape};
use super::{editor_title, keys, made_for, Frame, Session};
use crate::apps::link::{App, Still};

/// The toolbar and its line under it, above the picture; the line under the picture. Points.
const TOP: f64 = 96.0;
const FOOT: f64 = 46.0;
/// The editor is never narrower than its toolbar.
pub const MIN_W: f64 = 620.0;
/// A picture larger than this much of its screen (full screen) is shown smaller, at the same shape.
const MOST: f64 = 0.9;
/// How long a still waits for the phone's key frame.
const STILL_WAIT: Duration = Duration::from_secs(2);
/// What the page says once there is no game's window any more.
pub const GONE: &str = "The game's window has closed.";

/// Where the editor's content goes, in logical points: its picture over the game's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

fn placed(f: Frame) -> Place {
    let s = f.scale.max(0.5);
    let (px, py, pw, ph) = (f.x / s, f.y / s, f.w / s, f.h / s);
    let (sx, sy, sw, sh) = (f.screen.0 / s, f.screen.1 / s, f.screen.2 / s, f.screen.3 / s);
    let w = pw.max(MIN_W);
    let h = ph + TOP + FOOT;
    if pw > MOST * sw || h > MOST * sh {
        // A full-screen game: shown smaller, at its shape, in the middle of its screen.
        let k = (MOST * sw / pw).min((MOST * sh - TOP - FOOT) / ph).max(0.1);
        let (w, h) = ((pw * k).max(MIN_W), ph * k + TOP + FOOT);
        return Place { x: sx + (sw - w) / 2.0, y: sy + (sh - h) / 2.0, w, h };
    }
    let x = (px - (w - pw) / 2.0).clamp(sx, (sx + sw - w).max(sx));
    let y = (py - TOP).clamp(sy, (sy + sh - h).max(sy));
    Place { x, y, w, h }
}

/// What the page asks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "lowercase")]
pub enum Ask {
    /// The game, its picture's size and shape, its controls for that shape (or
    /// a starter), whether the warning was accepted.
    Load,
    /// The game's picture, to be placed on.
    Still,
    /// The warning was read and "Set up controls" pressed.
    Warned,
    /// Done: the controls stored under the shape the page loaded, on, the game in front.
    Save { controls: Value, shape: String },
    /// The file without this computer's part, in Downloads as "<App> controls.json". Its path.
    Export { controls: Value, shape: String },
    /// A file's text read as a game's controls: those for the shape the page
    /// loaded, as Done and Export store them, whatever shape the game's window
    /// is by then; and whose game they were made for.
    Import { text: String, shape: String },
}

/// What it is told, or else the sentence why not.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Value(Value),
    /// The still ([`still_bytes`]).
    Bytes(Vec<u8>),
}

/// Whoever answers a page.
pub trait Desk: Send + Sync {
    /// Takes its time: never asked on a thread that a window waits for.
    fn ask(&self, ask: Ask) -> Result<Answer, String>;
}

/// The window's side of it, in the program that has the game's session.
pub struct Counter {
    session: Weak<Session>,
    /// The app the page was opened for: on the phone's own screen another may be in front by now.
    app: App,
    /// The still asked for as the page opened, while the game still had the
    /// keyboard: many games stop drawing once they lose it.
    early: Mutex<Option<Receiver<Still>>>,
}

impl Counter {
    /// For the app `session` has now. None: it has none, or its window has closed.
    pub fn open(session: &Arc<Session>) -> Option<Counter> {
        let (app, link) = (session.app()?, session.link()?);
        Some(Counter { session: Arc::downgrade(session), app, early: Mutex::new(Some(link.ask_still())) })
    }

    /// The app's package, for the log.
    pub fn pkg(&self) -> &str {
        &self.app.pkg
    }

    pub fn title(&self) -> String {
        editor_title(&self.app.label)
    }

    /// Where the page's window goes: over the game's. None, if that cannot be worked out: the middle of a screen.
    pub fn place(&self) -> Option<Place> {
        self.session.upgrade()?.shell()?.picture_frame().map(placed)
    }

    fn load(&self, s: &Session) -> Result<Value, String> {
        let size = s.link().ok_or(GONE)?.display();
        let shape = Shape::of(size.w, size.h);
        let file = s.file(&self.app.pkg);
        let controls = file.as_ref().and_then(|l| l.controls(shape)).map(|c| layout::controls_to_value(c));
        let other = file.as_ref().is_some_and(|l| l.controls(shape.other()).is_some());
        log::info!("game: {}: the editor's page asked for the game ({} picture, {})", self.app.pkg, shape.name(), if controls.is_some() { "its controls" } else { "the starter" });
        Ok(json!({
            "id": s.id,
            "app": { "pkg": self.app.pkg, "name": self.app.label },
            "shape": shape.name(),
            "picture": { "w": size.w, "h": size.h },
            "dpi": size.dpi,
            "controls": controls,
            "other": other,
            "starter": layout::controls_to_value(&layout::starter(shape, size.w as f32, size.h as f32)),
            "warned": file.as_ref().is_some_and(|l| l.warned),
            "mac": cfg!(target_os = "macos"),
            // An Apple JIS keyboard has no key under Esc: a look area asks for a key instead.
            "underEsc": keys::has_key_under_escape(),
        }))
    }

    fn still(&self, s: &Session) -> Result<Vec<u8>, String> {
        let link = s.link().ok_or(GONE)?;
        let early = self.early.lock().unwrap().take();
        let when = if early.is_some() { "asked as it opened" } else { "asked now" };
        let t0 = Instant::now();
        let got = link.still_from(early.unwrap_or_else(|| link.ask_still()), STILL_WAIT);
        let ms = t0.elapsed().as_millis();
        match &got {
            Ok(still) => log::info!("game: {}: a still for the editor ({when}): {} frame(s), {} bytes, in {ms} ms", self.app.pkg, still.frames.len(), still.frames.iter().map(Vec::len).sum::<usize>()),
            Err(e) => log::warn!("game: {}: no still for the editor after {ms} ms: {e}", self.app.pkg),
        }
        got.map(|still| still_bytes(&still))
    }

    /// The game's file with `controls` for `shape`, the one the page loaded; the other shape's are kept.
    fn with_controls(&self, s: &Session, controls: &Value, shape: &str) -> Result<Layout, String> {
        let shape = shape_named(shape)?;
        let mut l = s.file(&self.app.pkg).unwrap_or_default();
        l.pkg = self.app.pkg.clone();
        l.name = self.app.label.clone();
        l.set_controls(shape, layout::controls_from_value(controls));
        Ok(l)
    }

    fn export(&self, l: &Layout) -> Result<String, String> {
        let dir = crate::apps::fetch::downloads().ok_or("This computer has no Downloads folder.")?;
        let name = crate::apps::fetch::safe_name(&format!("{} controls.json", self.app.label));
        let path = crate::apps::fetch::free_name(&dir.join(name));
        let text = serde_json::to_string_pretty(&l.to_value(false)).map_err(|e| e.to_string())?;
        // Made here: never written into a file put at that name since it was found free.
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| {
            use std::io::Write;
            f.write_all(text.as_bytes())
        });
        written.map_err(|e| format!("It couldn't be saved: {e}"))?;
        log::info!("game: {}: controls exported to {}", self.app.pkg, path.display());
        Ok(path.to_string_lossy().into_owned())
    }

    fn import(&self, s: &Session, text: &str, shape: &str) -> Result<Value, String> {
        let shape = shape_named(shape)?;
        let l = Layout::parse(text).map_err(|r| r.sentence().to_string())?;
        let controls = imported(&l, shape, s.screen)?;
        log::info!("game: {}: controls imported for a {} picture", self.app.pkg, shape.name());
        // The names are shown in a dialog: a file's may be anything.
        Ok(json!({ "app": { "pkg": shown(&l.pkg, 255), "name": shown(&l.name, 60) }, "controls": layout::controls_to_value(&controls) }))
    }
}

impl Desk for Counter {
    fn ask(&self, ask: Ask) -> Result<Answer, String> {
        let s = self.session.upgrade().ok_or(GONE)?;
        Ok(match ask {
            Ask::Load => Answer::Value(self.load(&s)?),
            Ask::Still => Answer::Bytes(self.still(&s)?),
            Ask::Warned => {
                s.warned(&self.app)?;
                Answer::Value(Value::Null)
            }
            Ask::Save { controls, shape } => {
                s.apply(&self.app, self.with_controls(&s, &controls, &shape)?)?;
                Answer::Value(Value::Null)
            }
            Ask::Export { controls, shape } => Answer::Value(json!(self.export(&self.with_controls(&s, &controls, &shape)?)?)),
            Ask::Import { text, shape } => Answer::Value(self.import(&s, &text, &shape)?),
        })
    }
}

/// A still for the page: the width and the height of what shows of it, how long
/// its configuration is, that, and then each frame with its length before it.
/// Lengths and sizes are u32, big-endian; the rest is H.264 Annex B, for WebCodecs.
fn still_bytes(still: &Still) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + still.config.len() + still.frames.iter().map(|f| 4 + f.len()).sum::<usize>());
    out.extend_from_slice(&still.shows.0.to_be_bytes());
    out.extend_from_slice(&still.shows.1.to_be_bytes());
    for part in std::iter::once(&still.config).chain(&still.frames) {
        out.extend_from_slice(&(part.len() as u32).to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

/// The shape the page loaded, as it says it back: the controls on it were
/// placed on that shape's still, whatever shape the game's window is now.
fn shape_named(name: &str) -> Result<Shape, String> {
    match name {
        "wide" => Ok(Shape::Wide),
        "tall" => Ok(Shape::Tall),
        _ => Err("The editor did not say which shape its controls are for.".into()),
    }
}

/// A file's controls for `shape`, the page's, or the sentence why there are none.
fn imported(l: &Layout, shape: Shape, screen: bool) -> Result<Vec<layout::Control>, String> {
    match (l.controls(shape), l.controls(shape.other())) {
        (Some(c), _) => Ok(c.clone()),
        (None, Some(_)) => Err(format!("That file has controls for {} only.", made_for(shape.other(), screen))),
        (None, None) => Err(layout::Refused::NotControls.sentence().to_string()),
    }
}

/// `s` as a dialog may show it: no control characters, at most `most` characters, an ellipsis if cut.
fn shown(s: &str, most: usize) -> String {
    let clean: String = s.chars().filter(|c| !c.is_control()).collect();
    if clean.chars().count() <= most {
        return clean;
    }
    let mut cut: String = clean.chars().take(most.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame { x, y, w, h, screen: (0.0, 25.0, 1920.0, 1055.0), scale: 1.0 }
    }

    #[test]
    fn the_editor_s_picture_lies_over_the_game_s() {
        let p = placed(frame(500.0, 300.0, 800.0, 450.0));
        assert_eq!(p, Place { x: 500.0, y: 300.0 - TOP, w: 800.0, h: 450.0 + TOP + FOOT });
        // A phone's shape: the editor wider than the picture, the picture in its middle.
        let p = placed(frame(700.0, 100.0, 400.0, 800.0));
        assert_eq!((p.w, p.x), (MIN_W, 700.0 - (MIN_W - 400.0) / 2.0));
        // A full-screen game: smaller, at its shape, in the middle of the screen.
        let p = placed(frame(0.0, 0.0, 1920.0, 1080.0));
        assert!(p.w < 1920.0 && p.h <= 1055.0 * MOST + 1.0);
        let k = (p.h - TOP - FOOT) / 1080.0;
        assert!((p.w - 1920.0 * k).abs() < 1.0);
        // Pixels on Windows: logical points out.
        let f = Frame { x: 1000.0, y: 600.0, w: 1600.0, h: 900.0, screen: (0.0, 0.0, 3840.0, 2100.0), scale: 2.0 };
        assert_eq!(placed(f), Place { x: 500.0, y: 300.0 - TOP, w: 800.0, h: 450.0 + TOP + FOOT });
    }

    #[test]
    fn done_and_export_say_the_shape_the_editor_loaded() {
        assert_eq!(shape_named("wide"), Ok(Shape::Wide));
        assert_eq!(shape_named("tall"), Ok(Shape::Tall));
        assert!(shape_named("").is_err() && shape_named("Wide").is_err());
        // Placed on a tall still, stored as tall, whatever the window is now; the wide set kept.
        let mut l = Layout { wide: Some(layout::starter(Shape::Wide, 1280.0, 720.0)), ..Layout::default() };
        let tall = layout::controls_to_value(&layout::starter(Shape::Tall, 720.0, 1280.0));
        l.set_controls(shape_named("tall").unwrap(), layout::controls_from_value(&tall));
        assert_eq!(l.wide.as_ref().map(Vec::len), Some(4));
        assert_eq!(l.tall.as_ref().map(Vec::len), Some(2));
    }

    #[test]
    fn import_takes_the_shape_the_editor_loaded() {
        // A file with both shapes: the editor's set, whichever shape the game's window has turned to.
        let both = Layout {
            wide: Some(layout::starter(Shape::Wide, 1280.0, 720.0)),
            tall: Some(layout::starter(Shape::Tall, 720.0, 1280.0)),
            ..Layout::default()
        };
        assert_eq!(imported(&both, shape_named("wide").unwrap(), false).unwrap().len(), 4);
        assert_eq!(imported(&both, shape_named("tall").unwrap(), false).unwrap().len(), 2);
        // Only the other shape's: said, nothing taken.
        let wide_only = Layout { wide: both.wide.clone(), ..Layout::default() };
        assert_eq!(imported(&wide_only, Shape::Tall, false).unwrap_err(), "That file has controls for a wide window only.");
        assert_eq!(imported(&wide_only, Shape::Tall, true).unwrap_err(), "That file has controls for a phone held sideways only.");
        assert_eq!(imported(&Layout::default(), Shape::Wide, false).unwrap_err(), "That file isn't a set of game controls.");
    }

    #[test]
    fn a_file_s_names_are_kept_short_for_the_dialog() {
        assert_eq!(shown("Calculator", 60), "Calculator");
        assert_eq!(shown("a\u{0}b\nc", 60), "abc");
        let long = "x".repeat(500);
        let s = shown(&long, 60);
        assert_eq!(s.chars().count(), 60);
        assert!(s.ends_with('…'));
    }

    #[test]
    fn a_still_says_what_shows_of_it() {
        let still = Still { shows: (450, 1000), config: vec![7, 8], frames: vec![vec![1, 2, 3], vec![4]] };
        assert_eq!(still_bytes(&still), [0, 0, 1, 194, 0, 0, 3, 232, 0, 0, 0, 2, 7, 8, 0, 0, 0, 3, 1, 2, 3, 0, 0, 0, 1, 4]);
    }

    #[test]
    fn what_is_asked_reads_the_same_on_the_other_side() {
        let all = [
            Ask::Load,
            Ask::Still,
            Ask::Warned,
            Ask::Save { controls: json!([{ "type": "button" }]), shape: "wide".into() },
            Ask::Export { controls: json!([]), shape: "tall".into() },
            Ask::Import { text: "{\"a\":\n1}".into(), shape: "tall".into() },
        ];
        for ask in all {
            let said = serde_json::to_vec(&ask).unwrap();
            assert_eq!(serde_json::from_slice::<Ask>(&said).unwrap(), ask);
        }
        assert_eq!(serde_json::to_value(Ask::Load).unwrap(), json!({ "ask": "load" }));
    }
}
