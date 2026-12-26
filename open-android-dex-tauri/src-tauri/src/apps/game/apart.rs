//! The editor's page as a program of its own, for a window whose program has no
//! webview: the one of the phone's own screen (apps/screen, doc/phone-screen.md,
//! "Game controls").
//!
//! On Windows that program is this app's, started once more for the page alone,
//! so the small one stays as small as it is. On a Mac it is the small one
//! itself: in the App Store's sandbox it may start its own program again, but
//! not the app's.
//!
//! The two speak over the page's stdin and stdout ([`Message`]): the page asks,
//! and the window's program answers (page.rs), opens it and calls it forward.
//! Where one of them goes, the other hears it as the end of the line.

use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::page::{Answer, Ask, Counter, Desk, Place, GONE};
use super::{editor, Session};

/// The first word of the line it is started with.
pub const ARG: &str = "--game-controls";
/// The longest message: a still is a picture's few hundred kilobytes.
const MOST: u32 = 64 << 20;
/// How long the page waits for an answer. A still takes up to two seconds of it.
const ANSWERED_IN: Duration = Duration::from_secs(20);

/// What the page's program is to open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Opening {
    /// The game's window.
    id: u64,
    /// That window's process.
    by: u32,
    title: String,
    place: Option<Place>,
}

/// One message, whichever way it goes.
#[derive(Debug, PartialEq)]
enum Message {
    /// To the page, before anything else.
    Open(Opening),
    /// To the page: its window to the front.
    Front,
    /// A question of the page's, and the number its answer will have.
    Ask(u32, Ask),
    Answer(u32, Result<Answer, String>),
    /// A line for the log, which the window's program keeps.
    Said(String),
}

impl Message {
    /// How long the rest is (u32), what it is (a letter), the question's number
    /// (u32), and then what it says. The numbers are big-endian.
    fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let (kind, n, body) = match self {
            Message::Open(o) => (b'O', 0, json(o)?),
            Message::Front => (b'F', 0, Vec::new()),
            Message::Ask(n, ask) => (b'A', *n, json(ask)?),
            Message::Answer(n, Ok(Answer::Value(v))) => (b'V', *n, json(v)?),
            Message::Answer(n, Ok(Answer::Bytes(b))) => (b'B', *n, b.clone()),
            Message::Answer(n, Err(why)) => (b'N', *n, why.clone().into_bytes()),
            Message::Said(line) => (b'L', 0, line.clone().into_bytes()),
        };
        let mut all = Vec::with_capacity(9 + body.len());
        all.extend_from_slice(&(5 + body.len() as u32).to_be_bytes());
        all.push(kind);
        all.extend_from_slice(&n.to_be_bytes());
        all.extend_from_slice(&body);
        // All at once, so that two threads' messages never mix.
        out.write_all(&all)?;
        out.flush()
    }

    /// The next one; None at the end of the line.
    fn read(from: &mut impl Read) -> io::Result<Option<Message>> {
        let mut len = [0u8; 4];
        match from.read_exact(&mut len) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            other => other?,
        }
        let len = u32::from_be_bytes(len);
        if !(5..=MOST).contains(&len) {
            return Err(io::Error::other(format!("a message of {len} bytes")));
        }
        let mut rest = vec![0u8; len as usize];
        from.read_exact(&mut rest)?;
        let body = rest.split_off(5);
        let n = u32::from_be_bytes([rest[1], rest[2], rest[3], rest[4]]);
        let text = |body: Vec<u8>| String::from_utf8_lossy(&body).into_owned();
        Ok(Some(match rest[0] {
            b'O' => Message::Open(serde_json::from_slice(&body)?),
            b'F' => Message::Front,
            b'A' => Message::Ask(n, serde_json::from_slice(&body)?),
            b'V' => Message::Answer(n, Ok(Answer::Value(serde_json::from_slice(&body)?))),
            b'B' => Message::Answer(n, Ok(Answer::Bytes(body))),
            b'N' => Message::Answer(n, Err(text(body))),
            b'L' => Message::Said(text(body)),
            other => return Err(io::Error::other(format!("a message of the kind {other}"))),
        }))
    }
}

fn json(v: &impl Serialize) -> io::Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(io::Error::other)
}

// ── the window's program ──

/// A page that is open.
struct Page {
    process: u32,
    /// The only one that keeps its end of the line open: it goes with this.
    to: Arc<Mutex<ChildStdin>>,
}

/// The open ones, by their game's window and the game. The phone's own screen
/// has one game after another, and each may have its page.
fn pages() -> &'static Mutex<HashMap<(u64, String), Page>> {
    static P: OnceLock<Mutex<HashMap<(u64, String), Page>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// The editor for `session`'s game, over its window, as a run of `program`; or
/// brought forward, if it is open. On a thread of its own.
pub fn open(program: &Path, session: Arc<Session>) {
    if let Err(e) = start(program, &session) {
        log::warn!("game: the editor did not open: {e}");
        session.note(NOT_OPEN);
    }
}

pub const NOT_OPEN: &str = "The window to set up game controls didn't open.";

fn start(program: &Path, session: &Arc<Session>) -> io::Result<()> {
    // No app is in front any more: nothing to set up.
    let Some(app) = session.app() else { return Ok(()) };
    let mut pages = pages().lock().unwrap();
    if let Some(page) = pages.get(&(session.id, app.pkg.clone())) {
        may_come_forward(page.process);
        if Message::Front.write(&mut *page.to.lock().unwrap()).is_ok() {
            return Ok(());
        }
        // It is just going: the next one takes its place.
    }
    let Some(counter) = Counter::open(session) else { return Ok(()) };
    let mut command = Command::new(program);
    command.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    crate::adb::hide_console(&mut command);
    let mut child = command.spawn()?;
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else { return Err(io::Error::other("no way to speak to it")) };
    let (process, to) = (child.id(), Arc::new(Mutex::new(to)));
    may_come_forward(process);
    let opening = Opening { id: session.id, by: std::process::id(), title: counter.title(), place: counter.place() };
    Message::Open(opening).write(&mut *to.lock().unwrap())?;
    log::info!("game: {}: the editor opens, as a program of its own", counter.pkg());
    let (key, back) = ((session.id, counter.pkg().to_string()), Arc::downgrade(&to));
    pages.insert(key.clone(), Page { process, to });
    drop(pages);
    let session = session.clone();
    std::thread::Builder::new().name("game-page".into()).spawn(move || {
        let asked = answer(BufReader::new(from), &back, Arc::new(counter));
        // Its window was closed, or it went by itself: the next one is a new one.
        {
            let mut pages = self::pages().lock().unwrap();
            if pages.get(&key).is_some_and(|p| p.process == process) {
                pages.remove(&key);
            }
        }
        let end = child.wait();
        // One that never asked for its game, and did not end as a window that is closed, was never seen.
        let seen = asked || end.as_ref().is_ok_and(|s| s.success());
        log::info!("game: {}: the editor is closed ({})", key.1, end.map_or_else(|e| e.to_string(), |s| s.to_string()));
        if !seen {
            session.note(NOT_OPEN);
        }
    })?;
    Ok(())
}

/// What a page asks, answered until it goes. False: it never asked anything.
fn answer(mut from: impl Read, to: &Weak<Mutex<ChildStdin>>, desk: Arc<Counter>) -> bool {
    let mut asked = false;
    loop {
        match Message::read(&mut from) {
            Ok(Some(Message::Ask(n, ask))) => {
                asked = true;
                // Each on a thread of its own: the picture may take a while, and the person does not wait for it.
                let (to, desk) = (to.clone(), desk.clone());
                std::thread::spawn(move || {
                    let answer = Message::Answer(n, desk.ask(ask));
                    if let Some(to) = to.upgrade() {
                        let _ = answer.write(&mut *to.lock().unwrap());
                    }
                });
            }
            Ok(Some(Message::Said(line))) => log::info!("game: the editor: {line}"),
            Ok(Some(_)) => {}
            Ok(None) => return asked,
            Err(e) => {
                log::warn!("game: the editor says something else: {e}");
                return asked;
            }
        }
    }
}

/// The game's window `id` closed: its editors go too, as they hear the end of the line.
pub fn closed(id: u64) {
    pages().lock().unwrap().retain(|(window, _), _| *window != id);
}

/// Windows lets a program to the front only if the one that is there says so.
fn may_come_forward(_process: u32) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
        // SAFETY: a number. This program may not be in front itself: then nothing changes.
        let _ = unsafe { AllowSetForegroundWindow(_process) };
    }
}

// ── the page's program ──

/// The page's end of the line.
#[derive(Default)]
struct Line {
    /// The window's program.
    by: u32,
    asked: Mutex<HashMap<u32, Sender<Result<Answer, String>>>>,
    last: AtomicU32,
}

impl Desk for Line {
    fn ask(&self, ask: Ask) -> Result<Answer, String> {
        if matches!(ask, Ask::Save { .. }) {
            // Done brings the game's window to the front.
            may_come_forward(self.by);
        }
        let n = self.last.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.asked.lock().unwrap().insert(n, tx);
        let answer = match Message::Ask(n, ask).write(&mut io::stdout().lock()) {
            Ok(()) => rx.recv_timeout(ANSWERED_IN).unwrap_or_else(|_| Err(GONE.into())),
            Err(_) => Err(GONE.into()),
        };
        self.asked.lock().unwrap().remove(&n);
        answer
    }
}

/// What this program would write to its log goes to the window's.
struct Log;

impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info && m.target().starts_with(env!("CARGO_CRATE_NAME"))
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let _ = Message::Said(r.args().to_string()).write(&mut io::stdout().lock());
        }
    }

    fn flush(&self) {}
}

/// Whether this run is for the page alone.
pub fn is_asked_for() -> bool {
    std::env::args().nth(1).as_deref() == Some(ARG)
}

/// Such a run: until the page's window is closed, or the program that wanted it goes.
pub fn run(context: tauri::Context) -> i32 {
    // The line is this program's alone: a webview's own programs may live on when the page is closed.
    #[cfg(windows)]
    crate::apps::keep_our_pipes();
    let mut from = BufReader::new(io::stdin());
    let Ok(Some(Message::Open(opening))) = Message::read(&mut from) else { return 1 };
    if log::set_logger(&Log).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let line = Arc::new(Line { by: opening.by, ..Line::default() });
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        // The page is the app's, which asks what it runs on before it draws anything (src/lib/host.ts).
        .plugin(tauri_plugin_os::init())
        .invoke_handler(tauri::generate_handler![
            editor::game_editor_load,
            editor::game_still,
            editor::game_warned,
            editor::game_save,
            editor::game_export,
            editor::game_import,
            editor::game_reveal,
        ])
        .setup(move |app| {
            // The phone's window has its place in the Dock: this one belongs to it.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let app = app.handle().clone();
            std::thread::Builder::new().name("game-page".into()).spawn(move || {
                if let Err(e) = editor::show(&app, opening.id, &opening.title, opening.place, line.clone()) {
                    log::warn!("no window: {e}");
                    return app.exit(1);
                }
                loop {
                    match Message::read(&mut from) {
                        Ok(Some(Message::Answer(n, answer))) => {
                            if let Some(tx) = line.asked.lock().unwrap().remove(&n) {
                                let _ = tx.send(answer);
                            }
                        }
                        Ok(Some(Message::Front)) => drop(editor::forward(&app, opening.id)),
                        Ok(Some(_)) => {}
                        // The game's window has closed, or its program has gone.
                        Ok(None) | Err(_) => return app.exit(0),
                    }
                }
            })?;
            Ok(())
        })
        .build(context);
    match app {
        // Ends the program itself, once its window is closed.
        Ok(app) => app.run(|_, _| {}),
        Err(e) => {
            log::warn!("no page: {e}");
            return 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_reads_as_it_was_written() {
        let place = Some(Place { x: 10.5, y: -3.0, w: 620.0, h: 700.0 });
        let all = [
            Message::Open(Opening { id: 1, by: 4711, title: "Controls for Übung".into(), place }),
            Message::Front,
            Message::Ask(3, Ask::Still),
            Message::Ask(4, Ask::Save { controls: json!([{"type": "stick"}]), shape: "wide".into() }),
            Message::Answer(3, Ok(Answer::Bytes(vec![0, 1, 2, 255]))),
            Message::Answer(4, Ok(Answer::Value(json!({"a": [1, null]})))),
            Message::Answer(5, Err("It couldn't be saved: “no”".into())),
            Message::Said("a line\nand another".into()),
        ];
        let mut line = Vec::new();
        for m in &all {
            m.write(&mut line).unwrap();
        }
        let mut from = line.as_slice();
        for m in &all {
            assert_eq!(Message::read(&mut from).unwrap().as_ref(), Some(m));
        }
        assert_eq!(Message::read(&mut from).unwrap(), None, "the end of the line");
    }

    #[test]
    fn what_is_no_message_is_the_end() {
        // Broken off in the middle, a length nobody sends, a kind nobody knows.
        let mut whole = Vec::new();
        Message::Said("cut".into()).write(&mut whole).unwrap();
        assert!(Message::read(&mut &whole[..whole.len() - 1]).is_err());
        assert!(Message::read(&mut &[0xFF, 0xFF, 0xFF, 0xFF, b'F'][..]).is_err());
        assert!(Message::read(&mut &[0, 0, 0, 1, b'F'][..]).is_err());
        assert!(Message::read(&mut &[0, 0, 0, 5, b'?', 0, 0, 0, 0][..]).is_err());
    }
}
