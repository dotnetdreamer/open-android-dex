//! Game controls: keyboard and mouse for touch-only games, in an Android
//! app's window (doc/game-mode.md) and in the one of the phone's own screen
//! (doc/phone-screen.md, "Game controls").
//!
//! Each of these windows has a [`Session`]. While its controls are on,
//! the window hands it the keys a control is bound to and every mouse event,
//! and sends the phone no mouse of its own; the session runs the engine
//! (engine.rs) on a thread of its own and sends the fingers it makes on the
//! window's connection (Wire's 0x24), and asks the window to capture the
//! pointer while a look area wants it. The controls themselves are the game's
//! file (layout.rs), set up in the editor: a page (page.rs) in a window of the
//! app's (editor.rs), or of a program of its own (apart.rs).
//!
//! An app's window has one app, the phone's own screen whichever is in front
//! there. The controls stay that app's: they rest while another one is in
//! front, or none, or the phone is held the way they are not made for, and are
//! back as soon as they fit again ([`Session::follow`]).

pub mod apart;
pub mod editor;
pub mod engine;
#[cfg(debug_assertions)]
pub mod hook;
pub mod keys;
pub mod layout;
pub mod page;

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde_json::json;

use super::around::Program;
use super::link::{App, Link};
use super::wire;
use engine::{Engine, Event, Finger, Input};
use layout::{Control, Layout, Shape};

/// What a session asks of its native window. Called from the session's
/// threads, never the window's own: each does its part on the window's thread.
pub trait Shell: Send + Sync {
    /// Take the pointer for looking around (hidden, held in the picture, its
    /// movement as deltas), or give it back where it was.
    fn capture(&self, on: bool);
    /// A note in the strip under the title bar (link::Surface::note).
    fn game_note(&self, text: Option<String>, busy: bool);
    /// The window brought to the front.
    fn bring_forward(&self);
    /// Where the picture is on screen: x, y from the main screen's top left,
    /// width, height, in points (a Mac's) or pixels (Windows'); and the
    /// screen's own rectangle the same way. None if it cannot be worked out.
    fn picture_frame(&self) -> Option<Frame>;
    /// The controls came on or went off: a window that keeps the keyboard's
    /// input method from composing over the game while they are on (Windows) does so.
    fn controls(&self, _on: bool) {}
}

/// The picture on screen, and its screen's work area: x, y, width, height.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub screen: (f64, f64, f64, f64),
    /// What these are counted in, per point: 1 on a Mac, the screen's DPI over 96 on Windows.
    pub scale: f64,
}

/// The note that asks for the mouse back is said this many times in a run, no more.
const ESC_NOTES: u32 = 3;
static ESC_SAID: AtomicU32 = AtomicU32::new(0);
/// How often the engine's thread looks at the display's size when nothing else wakes it.
const SIZE_LOOK: Duration = Duration::from_millis(100);

enum Msg {
    Event(Event, Instant),
    Stop(Option<Sender<()>>),
}

/// The controls that are on: whose they are, and the way to their engine.
struct Running {
    pkg: String,
    engine: Sender<Msg>,
}

/// A window's game controls.
pub struct Session {
    me: Weak<Session>,
    program: Program,
    pub id: u64,
    /// Whose the controls are: the window's app, or on the phone's own screen
    /// the one in front there. None: there is none in front.
    app: Mutex<Option<App>>,
    /// The window shows the phone's own screen.
    screen: bool,
    /// One change at a time, the person's, the editor's or the phone's: none
    /// starts controls for an app that has just left. The engine's thread, which
    /// the others wait for, never asks for it.
    changing: Mutex<()>,
    on: AtomicBool,
    captured: AtomicBool,
    /// What the window must hand the session instead of the phone, while on.
    bound: Mutex<HashSet<Input>>,
    /// The keys the window holds as the controls', as it has said — kept while
    /// the controls are off, since their releases still come here (the window
    /// keeps them as the controls' and swallows their repeats): pressed again
    /// in each new engine, which starts with nothing held ([`Engine::press_again`]).
    held: Mutex<HashSet<Input>>,
    window: Mutex<Option<(Arc<Link>, Arc<dyn Shell>)>>,
    running: Mutex<Option<Running>>,
    /// The window has shown its app: the controls may come on by themselves.
    live: AtomicBool,
}

impl Session {
    /// The controls of the app `pkg`, in a window of its own.
    pub fn new(program: impl Into<Program>, id: u64, pkg: &str, label: &str) -> Arc<Session> {
        Session::make(program.into(), id, Some(App { pkg: pkg.to_string(), label: label.to_string() }), false)
    }

    /// The controls of whichever app is in front on the phone's own screen: none, until the phone has said so ([`Session::in_front`]).
    #[cfg_attr(not(feature = "screen"), allow(dead_code))]
    pub fn of_screen(program: impl Into<Program>, id: u64) -> Arc<Session> {
        Session::make(program.into(), id, None, true)
    }

    fn make(program: Program, id: u64, app: Option<App>, screen: bool) -> Arc<Session> {
        Arc::new_cyclic(|me| Session {
            me: me.clone(),
            program,
            id,
            app: Mutex::new(app),
            screen,
            changing: Mutex::new(()),
            on: AtomicBool::new(false),
            captured: AtomicBool::new(false),
            bound: Mutex::new(HashSet::new()),
            held: Mutex::new(HashSet::new()),
            window: Mutex::new(None),
            running: Mutex::new(None),
            live: AtomicBool::new(false),
        })
    }

    /// The native window, once it exists.
    pub fn attach(&self, link: Arc<Link>, shell: Arc<dyn Shell>) {
        *self.window.lock().unwrap() = Some((link, shell));
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    /// The pointer is captured for a look area.
    pub fn captured(&self) -> bool {
        self.captured.load(Ordering::SeqCst)
    }

    /// The controls are on, and `input` is theirs, not the app's.
    pub fn takes(&self, input: Input) -> bool {
        self.is_on() && self.bound.lock().unwrap().contains(&input)
    }

    /// An event for the engine.
    pub fn event(&self, e: Event) {
        hold(&mut self.held.lock().unwrap(), &e);
        if let Some(r) = self.running.lock().unwrap().as_ref() {
            let _ = r.engine.send(Msg::Event(e, Instant::now()));
        }
    }

    /// Whose the controls are now. None: no app is in front on the phone's own screen, so there is nothing to set any up for.
    pub fn app(&self) -> Option<App> {
        self.app.lock().unwrap().clone()
    }

    /// The phone's own name for the app, once it says it.
    pub fn named(&self, name: &str) {
        if let Some(app) = self.app.lock().unwrap().as_mut().filter(|_| !name.is_empty()) {
            app.label = name.to_string();
        }
    }

    /// The phone's own screen shows this app now, or none.
    pub fn in_front(&self, app: Option<App>) {
        *self.app.lock().unwrap() = app;
        self.follow();
    }

    fn link(&self) -> Option<Arc<Link>> {
        self.window.lock().unwrap().as_ref().map(|(l, _)| l.clone())
    }

    fn shell(&self) -> Option<Arc<dyn Shell>> {
        self.window.lock().unwrap().as_ref().map(|(_, s)| s.clone())
    }

    /// A note in the window, which fades.
    pub fn note(&self, text: &str) {
        if let Some(s) = self.shell() {
            s.game_note(Some(text.to_string()), false);
        }
    }

    pub fn is_mac() -> bool {
        cfg!(target_os = "macos")
    }

    /// Where this computer keeps the games' controls.
    fn dir(&self) -> Option<PathBuf> {
        self.program.settings().map(|d| d.join("game-controls"))
    }

    /// The file of the game `pkg`, as it is now.
    fn file(&self, pkg: &str) -> Option<Layout> {
        layout::load(&self.dir()?, pkg)
    }

    /// The file of the game in the window.
    pub fn layout(&self) -> Option<Layout> {
        self.file(&self.app()?.pkg)
    }

    /// The shape of the window's picture now.
    pub fn shape(&self) -> Option<Shape> {
        let d = self.link()?.display();
        (d.w > 0 && d.h > 0).then(|| Shape::of(d.w, d.h))
    }

    /// Whether F8 and ⌘G are the controls' in this window: only once its game
    /// has a control set up, for either shape — or while they are on, so they
    /// still turn them off if the file went meanwhile. Otherwise both keys are
    /// the app's, and the editor is reached from More (☰).
    pub fn shortcut_is_ours(&self) -> bool {
        shortcut_is_ours(self.is_on(), self.layout().as_ref())
    }

    /// More's "Game controls", F8, ⌘G: on and off. With nothing set up for
    /// this game yet, the editor (More only: the keys are the app's then); set
    /// up for the other shape only, a note.
    pub fn toggle(&self) {
        if self.is_on() {
            self.set_on(false, true);
            return;
        }
        let (Some(_), Some(shape)) = (self.app(), self.shape()) else { return };
        match self.layout() {
            Some(l) if l.warned && l.controls(shape).is_some() => self.set_on(true, true),
            Some(l) if l.warned && l.controls(shape.other()).is_some() => self.note(&other_shape_note(shape.other(), self.screen)),
            _ => self.set_up(),
        }
    }

    /// More's "Set up game controls…": the editor, on a thread of its own.
    pub fn set_up(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let _ = std::thread::Builder::new().name("game-editor".into()).spawn(move || me.program.clone().edit_controls(me));
    }

    /// The controls on or off; `say` from a person's own asking, which this
    /// game remembers for its next window.
    pub fn set_on(&self, on: bool, say: bool) {
        {
            let _one = self.changing.lock().unwrap();
            self.switch(on, say);
        }
        self.game_mode();
    }

    /// The controls as they are to be on the phone's own screen: those of the
    /// app in front, if they are on for it and made for the way the phone is
    /// held, and else none. What the app remembers stays as it is. Heard on the
    /// link's thread, which waits for nobody: done on one of its own.
    pub fn follow(&self) {
        let Some(me) = self.me.upgrade().filter(|me| me.screen) else { return };
        let _ = std::thread::Builder::new().name("game-front".into()).spawn(move || {
            let _one = me.changing.lock().unwrap();
            let file = me.layout();
            let fit = me.shape().is_some_and(|shape| file.as_ref().is_some_and(|l| l.controls(shape).is_some()));
            let whose = me.running.lock().unwrap().as_ref().map(|r| r.pkg.clone());
            if me.is_on() && !(fit && whose == me.app().map(|app| app.pkg)) {
                me.stop();
                log::info!("game: {}: controls rest", whose.unwrap_or_default());
            }
            if !me.is_on() && me.live.load(Ordering::SeqCst) && fit && file.is_some_and(|l| l.on && l.warned) {
                me.switch(true, false);
            }
        });
    }

    /// Game mode, for the phone's own controller (apps/controller.rs): whether
    /// this window has its controls on now — its phone's notification offers
    /// the controller while one of its windows does. Not the phone's own screen's:
    /// the controller would be on that very screen.
    fn game_mode(&self) {
        if self.screen {
            return;
        }
        let on = self.is_on();
        super::controller::game_controls(self.id, if on { super::phone_of_window(self.id) } else { None }, on);
    }

    /// Under `changing`.
    fn switch(&self, on: bool, say: bool) {
        // Another app may have come to the phone's front since this was asked for: its own controls, then, or none.
        let app = self.app().unwrap_or_default();
        if on {
            // The controls there were go first, whatever comes of these: Done with
            // every control removed leaves none working.
            let was = self.is_on();
            self.stop();
            let (Some(link), Some(shell), Some(shape)) = (self.link(), self.shell(), self.shape()) else { return };
            let Some(controls) = self.layout().and_then(|l| l.controls(shape).cloned()) else {
                if was {
                    self.note("Game controls off.");
                    log::info!("game: {}: controls off, none set up for this shape", app.pkg);
                }
                return;
            };
            // Whatever the mouse held on the phone is let go: the fingers' stream is the display's now.
            link.send(wire::json(&json!({"t": "leave"})));
            let takes: Vec<String> = engine::mouse_keys(&controls).iter().map(|k| keys::label(k.name(), Session::is_mac())).collect();
            let many = controls.len();
            self.start(link, shell, &app.pkg, controls, shape);
            if say {
                self.remember(true);
            }
            self.note(&on_note(&takes, keys::has_key_under_escape()));
            log::info!("game: {}: controls on ({many} of them, {})", app.pkg, shape.name());
        } else {
            let was = self.is_on();
            self.stop();
            if say {
                self.remember(false);
            }
            if was && say {
                self.note("Game controls off.");
                log::info!("game: {}: controls off", app.pkg);
            }
        }
    }

    /// The editor's Done, for the `app` it was opened for: stored, on, and the
    /// window brought forward. While the phone's own screen shows another app
    /// they only wait for that one.
    pub fn apply(&self, app: &App, mut layout: Layout) -> Result<(), String> {
        let dir = self.dir().ok_or("no place for the controls on this computer")?;
        layout.pkg = app.pkg.clone();
        layout.warned = true;
        layout.on = true;
        self.store(&dir, &layout)?;
        {
            let _one = self.changing.lock().unwrap();
            if self.app().is_some_and(|there| there.pkg == app.pkg) {
                self.switch(true, false);
            }
        }
        self.game_mode();
        if let Some(s) = self.shell() {
            s.bring_forward();
        }
        Ok(())
    }

    /// The warning was read and accepted for the game `app`: remembered on this computer.
    pub fn warned(&self, app: &App) -> Result<(), String> {
        let dir = self.dir().ok_or("no place for the controls on this computer")?;
        let mut l = self.file(&app.pkg).unwrap_or_else(|| Layout { pkg: app.pkg.clone(), name: app.label.clone(), ..Layout::default() });
        l.warned = true;
        self.store(&dir, &l)
    }

    /// The game's file written; one there that did not read is kept aside, and the window says so.
    fn store(&self, dir: &std::path::Path, l: &Layout) -> Result<(), String> {
        let stored = layout::store(dir, l)?;
        if let Some(aside) = stored.set_aside {
            let name = aside.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            log::warn!("game: {}: the controls file there did not read; it is kept as {}", l.pkg, aside.display());
            self.note(&set_aside_note(&name));
        }
        Ok(())
    }

    /// `on` kept in the game's file for its next window.
    fn remember(&self, on: bool) {
        let (Some(dir), Some(mut l)) = (self.dir(), self.layout()) else { return };
        if l.on != on {
            l.on = on;
            if let Err(e) = self.store(&dir, &l) {
                log::warn!("game: {}: could not keep the controls' state: {e}", l.pkg);
            }
        }
    }

    /// The window lost the keyboard: everything let go, the mouse given back.
    pub fn blur(&self) {
        self.event(Event::Blur);
    }

    /// The window shows its app: the controls come back on if they were on for this game.
    pub fn live(&self) {
        if self.live.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.screen {
            self.follow();
            return;
        }
        let (Some(shape), Some(l)) = (self.shape(), self.layout()) else { return };
        if l.on && l.warned && l.controls(shape).is_some() {
            self.set_on(true, false);
        }
    }

    /// The window is gone.
    pub fn closed(&self) {
        {
            let _one = self.changing.lock().unwrap();
            self.stop();
            // From here on nothing starts them again.
            *self.window.lock().unwrap() = None;
        }
        if !self.screen {
            super::controller::game_controls(self.id, None, false);
        }
        self.program.controls_closed(self.id);
    }

    fn stop(&self) {
        let was = self.on.swap(false, Ordering::SeqCst);
        self.bound.lock().unwrap().clear();
        let Some(Running { pkg, engine }) = self.running.lock().unwrap().take() else { return };
        let (done_tx, done_rx) = mpsc::channel();
        // Its last fingers lifted and the mouse given back before anything starts again.
        let ended = engine.send(Msg::Stop(Some(done_tx))).is_ok() && done_rx.recv_timeout(Duration::from_millis(300)).is_ok();
        if !ended {
            // Its thread did not answer: the same here, so nothing stays held whatever it is doing.
            log::warn!("game: {pkg}: the controls' thread did not stop in time; their fingers are lifted and the mouse given back here");
            if let Some(link) = self.link() {
                link.send(wire::touch(&[]));
            }
            if let Some(shell) = self.shell() {
                self.captured.store(false, Ordering::SeqCst);
                shell.capture(false);
            }
        }
        if was {
            if let Some(shell) = self.shell() {
                shell.controls(false);
            }
        }
    }

    fn start(&self, link: Arc<Link>, shell: Arc<dyn Shell>, pkg: &str, controls: Vec<Control>, shape: Shape) {
        let (tx, rx) = mpsc::channel();
        let d = link.display();
        let engine = Engine::new(&controls, (d.w as u16, d.h as u16), d.dpi as u16);
        *self.bound.lock().unwrap() = engine.bound();
        self.on.store(true, Ordering::SeqCst);
        *self.running.lock().unwrap() = Some(Running { pkg: pkg.to_string(), engine: tx });
        shell.controls(true);
        let Some(me) = self.me.upgrade() else { return };
        let pkg = pkg.to_string();
        let _ = std::thread::Builder::new()
            .name(format!("game-{}", self.id))
            .spawn(move || me.run(engine, &pkg, link, shell, shape, rx));
    }

    /// The keys held as the controls' now.
    fn held(&self) -> HashSet<Input> {
        self.held.lock().unwrap().clone()
    }

    /// The engine's thread: events in, fingers out, the pointer taken and given back.
    fn run(&self, mut engine: Engine, pkg: &str, link: Arc<Link>, shell: Arc<dyn Shell>, mut shape: Shape, rx: Receiver<Msg>) {
        let origin = Instant::now();
        // A key held across F8 off and on is the new engine's at once.
        engine.press_again(&self.held(), origin.elapsed());
        let mut sent: Vec<Finger> = Vec::new();
        let mut captured = false;
        let mut size = link.display();
        let mut done: Option<Sender<()>> = None;
        // A new connection starts with nothing held on the phone: what is held is sent on it again, nothing included.
        let mut generation = link.generation();
        // Nothing held as the controls come on, said once: a mouse button held then is let go on the phone.
        let mut again = true;
        loop {
            let now = origin.elapsed();
            // Never less than a millisecond: a wake-up the engine has not cleared must not spin the thread.
            let wait = engine.deadline().map_or(SIZE_LOOK, |d| d.saturating_sub(now).clamp(Duration::from_millis(1), SIZE_LOOK));
            match rx.recv_timeout(wait) {
                Ok(Msg::Event(e, at)) => engine.handle(e, at.saturating_duration_since(origin)),
                Ok(Msg::Stop(ack)) => {
                    done = ack;
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            let now = origin.elapsed();
            engine.tick(now);
            let d = link.display();
            if d != size && d.w > 0 && d.h > 0 {
                size = d;
                let now_shape = Shape::of(d.w, d.h);
                if now_shape == shape {
                    // Everything let go for the new size; what is still held, held again.
                    engine.handle(Event::Size { w: d.w as u16, h: d.h as u16, dpi: d.dpi as u16 }, now);
                    engine.press_again(&self.held(), now);
                } else {
                    // Wide ↔ tall: the game's other set of controls, or off with a note.
                    match self.file(pkg).and_then(|l| l.controls(now_shape).cloned()) {
                        Some(controls) => {
                            engine = Engine::new(&controls, (d.w as u16, d.h as u16), d.dpi as u16);
                            *self.bound.lock().unwrap() = engine.bound();
                            engine.press_again(&self.held(), now);
                            shape = now_shape;
                        }
                        // The phone was turned, by the person or by the next app, and may be turned back:
                        // nothing is held or taken until `follow`, which hears of the turn as well, ends this.
                        None if self.screen => {
                            engine = Engine::new(&[], (d.w as u16, d.h as u16), d.dpi as u16);
                            self.bound.lock().unwrap().clear();
                            shape = now_shape;
                        }
                        None => {
                            self.on.store(false, Ordering::SeqCst);
                            self.bound.lock().unwrap().clear();
                            self.running.lock().unwrap().take();
                            shell.controls(false);
                            shell.game_note(Some(other_shape_note(shape, false)), false);
                            super::controller::game_controls(self.id, None, false);
                            break;
                        }
                    }
                }
            }
            let g = link.generation();
            if g != generation {
                generation = g;
                again = true;
            }
            let f = engine.fingers();
            if touch_due(&f, &sent, std::mem::take(&mut again)) {
                link.send(wire::touch(&f));
                sent = f;
            }
            let c = engine.captured();
            if c != captured {
                captured = c;
                self.captured.store(c, Ordering::SeqCst);
                shell.capture(c);
                if c && ESC_SAID.fetch_add(1, Ordering::SeqCst) < ESC_NOTES {
                    shell.game_note(Some("Press Esc to get your mouse back.".into()), false);
                }
            }
        }
        if !sent.is_empty() {
            link.send(wire::touch(&[]));
        }
        if captured {
            self.captured.store(false, Ordering::SeqCst);
            shell.capture(false);
        }
        if let Some(d) = done {
            let _ = d.send(());
        }
    }
}

/// Whether the fingers go to the phone now: they changed, or the connection
/// is a new one (`again`), which the phone starts with nothing held on — so
/// they go on it even when there are none.
fn touch_due(now: &[Finger], sent: &[Finger], again: bool) -> bool {
    again || now != sent
}

/// The keys held, as an event the window hands over says: a key's press and
/// let-go, and nothing once the window has lost the keyboard (`Blur`). Not a
/// mouse button: with the controls off, its let-go goes to the phone, not here.
fn hold(held: &mut HashSet<Input>, e: &Event) {
    match *e {
        Event::Input { input: input @ Input::Key(_), down: true } => {
            held.insert(input);
        }
        Event::Input { input: input @ Input::Key(_), down: false } => {
            held.remove(&input);
        }
        Event::Blur => held.clear(),
        _ => {}
    }
}

/// F8 and ⌘G are the controls' while they are `on`, and where the game has a control set up, for either shape.
fn shortcut_is_ours(on: bool, l: Option<&Layout>) -> bool {
    on || l.is_some_and(|l| l.controls(Shape::Wide).is_some() || l.controls(Shape::Tall).is_some())
}

/// The keys of `held` whose release never came: the system's own key state
/// says they are up, having said they were down since they were pressed. A key
/// it has never been seen down by is left alone — a system that cannot say
/// lets nothing go. `seen` is kept per key; the released ones are taken out.
///
/// What the windows run a few times a second while a control's key is held
/// (doc/game-mode.md, "When a key's release never comes").
pub fn released<K: Copy + Eq + Hash>(held: &mut HashMap<K, bool>, down: impl Fn(K) -> Option<bool>) -> Vec<K> {
    let mut up = Vec::new();
    for (k, seen) in held.iter_mut() {
        match down(*k) {
            Some(true) => *seen = true,
            Some(false) if *seen => up.push(*k),
            _ => {}
        }
    }
    for k in &up {
        held.remove(k);
    }
    up
}

/// The part of `picture` (left, top, right, bottom) on `screen`: where a taken
/// pointer is kept and put back in the middle of (Windows). A picture partly
/// off its screen keeps it to the part that is on; one wholly off, to the
/// screen. Never a middle the pointer cannot be put on.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn on_screen(picture: (i32, i32, i32, i32), screen: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (l, t) = (picture.0.max(screen.0), picture.1.max(screen.1));
    let (r, b) = (picture.2.min(screen.2), picture.3.min(screen.3));
    if l < r && t < b {
        (l, t, r, b)
    } else {
        screen
    }
}

/// How often the windows ask the system about the controls' held keys.
pub const RECONCILE_EVERY: Duration = Duration::from_millis(250);

/// The note as the controls come on: the keys that take the mouse, if an Aim
/// is "all the time" — each named once ("Press Q or E to aim.").
/// On a keyboard with no key under Esc (`under_esc` false, an Apple JIS one), a
/// look left on that key is said to need another, never to press a key that is
/// not there.
fn on_note(takes: &[String], under_esc: bool) -> String {
    let missing = keys::label(keys::UNDER_ESCAPE.0, Session::is_mac());
    if !under_esc && takes.contains(&missing) {
        let here: Vec<String> = takes.iter().filter(|k| **k != missing).cloned().collect();
        let rest = if here.is_empty() { String::new() } else { format!(" {}", on_note(&here, true).trim_start_matches("Game controls on. ")) };
        return format!("Game controls on.{rest} This keyboard has no key under Esc. Pick a key for Aim in More › Set up game controls.");
    }
    if let Some((last, rest)) = takes.split_last() {
        let keys = if rest.is_empty() { last.clone() } else { format!("{} or {last}", rest.join(", ")) };
        format!("Game controls on. Press {keys} to aim.")
    } else if Session::is_mac() {
        "Game controls on. Press ⌘G to turn them off.".into()
    } else {
        "Game controls on. Press F8 to turn them off.".into()
    }
}

/// The note for a controls file that did not read and was kept aside as `name`.
fn set_aside_note(name: &str) -> String {
    format!("Couldn't read this game's old controls. They were kept as “{name}”.")
}

/// What controls `made` for one shape are for, in words: a window of an app's, or the phone's own `screen`.
fn made_for(made: Shape, screen: bool) -> &'static str {
    match (made, screen) {
        (Shape::Wide, false) => "a wide window",
        (Shape::Tall, false) => "a tall window",
        (Shape::Wide, true) => "a phone held sideways",
        (Shape::Tall, true) => "a phone held upright",
    }
}

/// The note for controls set up for `made` only.
fn other_shape_note(made: Shape, screen: bool) -> String {
    let then = if screen { "Turn your phone".to_string() } else { format!("Make this window {}", made.name()) };
    format!("These controls are for {}. {then}, or set them up again.", made_for(made, screen))
}

/// The game's name as the editor's title says it.
pub fn editor_title(label: &str) -> String {
    format!("Controls for {label}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_say_what_the_plan_says() {
        assert_eq!(other_shape_note(Shape::Wide, false), "These controls are for a wide window. Make this window wide, or set them up again.");
        assert_eq!(other_shape_note(Shape::Tall, false), "These controls are for a tall window. Make this window tall, or set them up again.");
        assert_eq!(other_shape_note(Shape::Wide, true), "These controls are for a phone held sideways. Turn your phone, or set them up again.");
        let named = |keys: &[&str]| keys.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(on_note(&named(&["the key under Esc"]), true), "Game controls on. Press the key under Esc to aim.");
        assert_eq!(on_note(&named(&["Q"]), true), "Game controls on. Press Q to aim.");
        assert_eq!(on_note(&named(&["Q", "E"]), true), "Game controls on. Press Q or E to aim.");
        assert_eq!(on_note(&named(&["Q", "E", "the key under Esc"]), true), "Game controls on. Press Q, E or the key under Esc to aim.");
        assert!(on_note(&[], true).ends_with("to turn them off."));
        // An Apple JIS keyboard: never "press" a key that is not there.
        let none = "This keyboard has no key under Esc. Pick a key for Aim in More › Set up game controls.";
        assert_eq!(on_note(&named(&["the key under Esc"]), false), format!("Game controls on. {none}"));
        assert_eq!(on_note(&named(&["Q", "the key under Esc"]), false), format!("Game controls on. Press Q to aim. {none}"));
        assert_eq!(on_note(&named(&["Q"]), false), "Game controls on. Press Q to aim.");
        assert!(keys::is_jis(u32::from_be_bytes(*b"JIS ")) && !keys::is_jis(u32::from_be_bytes(*b"ANSI")) && !keys::is_jis(u32::from_be_bytes(*b"ISO ")));
        assert_eq!(set_aside_note("a.b.unreadable.json"), "Couldn't read this game's old controls. They were kept as “a.b.unreadable.json”.");
        assert_eq!(editor_title("Calculator"), "Controls for Calculator");
    }

    /// The small program around a window, with a settings folder of the test's own.
    struct Around(PathBuf);

    impl crate::apps::around::Around for Around {
        fn bin(&self) -> Result<PathBuf, String> {
            Err("none".into())
        }
        fn start_adb(&self) -> Result<(), String> {
            Ok(())
        }
        fn settings(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }
        fn sound(&self) -> (bool, bool) {
            (false, false)
        }
        fn set_sound(&self, _serial: &str, _forward: bool, _duplicate: bool) {}
        fn muted_changed(&self, _serial: &str) {}
        fn copied_text(&self, _phone: &str, _text: &str, _fresh: bool) {}
        fn copied_files(&self, _serial: &str, _phone: &str, _said: &serde_json::Value) {}
    }

    /// A window that only remembers its notes.
    #[derive(Default)]
    struct Window(Mutex<Vec<String>>);

    impl Shell for Window {
        fn capture(&self, _on: bool) {}
        fn game_note(&self, text: Option<String>, _busy: bool) {
            self.0.lock().unwrap().extend(text);
        }
        fn bring_forward(&self) {}
        fn picture_frame(&self) -> Option<Frame> {
            None
        }
    }

    #[test]
    fn on_the_phone_s_own_screen_they_rest_and_come_back_with_their_app() {
        use crate::apps::link::DisplaySize;
        let settings = std::env::temp_dir().join(format!("oadx-game-front-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&settings);
        let dir = settings.join("game-controls");
        let game = App { pkg: "org.game".into(), label: "A game".into() };
        let made = Layout { pkg: game.pkg.clone(), name: game.label.clone(), tall: Some(layout::starter(Shape::Tall, 1080.0, 2400.0)), on: true, warned: true, ..Layout::default() };
        layout::store(&dir, &made).unwrap();
        let (s, window) = (Session::of_screen(Program::new(Around(settings.clone())), 1), Arc::new(Window::default()));
        let (link, _heard) = crate::apps::link::alone();
        let (upright, turned) = (DisplaySize { w: 1080, h: 2400, dpi: 420 }, DisplaySize { w: 2400, h: 1080, dpi: 420 });
        link.ask_size(upright);
        s.attach(link.clone(), window.clone());
        // It works on a thread of its own. What is not to happen is waited for a moment, too.
        let comes_to = |on: bool| (0..100).any(|_| s.is_on() == on || { std::thread::sleep(Duration::from_millis(20)); false });
        let stays_off = || { std::thread::sleep(Duration::from_millis(80)); !s.is_on() };

        s.in_front(Some(game.clone()));
        assert!(stays_off(), "the window has no picture yet");
        s.live();
        assert!(comes_to(true));
        s.in_front(None);
        assert!(comes_to(false), "the home screen");
        assert!(!s.shortcut_is_ours(), "F8 is the phone's there");
        s.in_front(Some(App { pkg: "org.other".into(), label: "Another".into() }));
        assert!(stays_off(), "nothing is set up for this one");
        s.in_front(Some(game.clone()));
        assert!(comes_to(true));
        // Held the way they are not made for, and upright again.
        link.ask_size(turned);
        s.follow();
        assert!(comes_to(false));
        window.0.lock().unwrap().clear();
        s.toggle();
        assert!(stays_off());
        assert_eq!(window.0.lock().unwrap().as_slice(), [other_shape_note(Shape::Tall, true)]);
        link.ask_size(upright);
        s.follow();
        assert!(comes_to(true));
        assert!(layout::load(&dir, "org.game").unwrap().on, "resting is not turning off");
        // Turned off by the person they stay off, also when the game comes back.
        s.toggle();
        assert!(!s.is_on() && !layout::load(&dir, "org.game").unwrap().on);
        s.in_front(None);
        s.in_front(Some(game.clone()));
        assert!(stays_off());
        s.toggle();
        assert!(s.is_on());
        // Done for the game while another app is in front: kept, and on once it is back.
        s.in_front(Some(App { pkg: "org.other".into(), label: "Another".into() }));
        assert!(comes_to(false));
        s.apply(&game, made).unwrap();
        assert!(stays_off());
        s.in_front(Some(game.clone()));
        assert!(comes_to(true));
        s.closed();
        s.in_front(Some(game));
        assert!(stays_off(), "the window is gone");
        let _ = std::fs::remove_dir_all(&settings);
    }

    #[test]
    fn a_taken_pointer_is_kept_to_the_picture_s_part_on_its_screen() {
        let screen = (0, 0, 1920, 1080);
        assert_eq!(on_screen((100, 100, 900, 600), screen), (100, 100, 900, 600), "all on: the picture");
        // Half past the right edge: its middle would be off the screen, a move that never ends.
        let (l, t, r, b) = on_screen((1500, 100, 2300, 600), screen);
        assert_eq!((l, t, r, b), (1500, 100, 1920, 600));
        assert!((l + r) / 2 < 1920);
        // Wholly off (another screen gone): the screen itself.
        assert_eq!(on_screen((2000, 0, 2400, 300), screen), screen);
        // A screen left of the main one, at negative coordinates.
        assert_eq!(on_screen((-1000, 0, -200, 500), (-1280, 0, 0, 1024)), (-1000, 0, -200, 500));
    }

    #[test]
    fn the_keys_held_are_kept_as_the_window_says_them() {
        let w = Input::named("KeyW").unwrap();
        let mut held = HashSet::new();
        hold(&mut held, &Event::Input { input: w, down: true });
        hold(&mut held, &Event::Input { input: Input::Mouse(engine::MouseButton::Right), down: true });
        assert_eq!(held, [w].into(), "a key, never a mouse button");
        hold(&mut held, &Event::Delta { dx: 1.0, dy: 0.0 });
        assert_eq!(held.len(), 1);
        hold(&mut held, &Event::Input { input: w, down: false });
        assert!(held.is_empty());
        hold(&mut held, &Event::Input { input: w, down: true });
        hold(&mut held, &Event::Blur);
        assert!(held.is_empty(), "the window's keyboard gone: nothing held");
    }

    #[test]
    fn a_new_connection_is_sent_what_is_held_even_nothing() {
        let w = Finger { id: 1, x: 100, y: 200 };
        // As ever: only a change goes.
        assert!(!touch_due(&[w], &[w], false));
        assert!(touch_due(&[], &[w], false));
        // A new connection: the same fingers again, and "none" again — the lift that went into the old one.
        assert!(touch_due(&[w], &[w], true));
        assert!(touch_due(&[], &[], true));
        assert!(!touch_due(&[], &[], false));
    }

    #[test]
    fn the_key_that_takes_the_mouse_is_the_look_s_own_or_the_key_under_esc() {
        use layout::{Anchor, At, LookBy};
        use engine::mouse_keys;
        let look = |by, key: Option<&str>| Control::Look { at: At { from: Anchor::Center, dx: 0.0, dy: 0.0 }, w: 0.5, h: 0.5, by, key: key.and_then(Input::named), speed: 1.0 };
        assert_eq!(mouse_keys(&[look(LookBy::Always, None)]), [Input::Key(keys::UNDER_ESCAPE)]);
        assert_eq!(mouse_keys(&[look(LookBy::Always, Some("KeyQ"))]), [Input::named("KeyQ").unwrap()]);
        assert!(mouse_keys(&[look(LookBy::Hold, Some("MouseRight"))]).is_empty());
        assert_eq!(keys::label(mouse_keys(&[look(LookBy::Always, Some("KeyQ"))])[0].name(), true), "Q");
        // Two looks, two keys: both named, in their order; two on one key: it is named once.
        let both = [look(LookBy::Always, Some("KeyQ")), look(LookBy::Hold, Some("MouseRight")), look(LookBy::Always, Some("KeyE"))];
        assert_eq!(mouse_keys(&both), [Input::named("KeyQ").unwrap(), Input::named("KeyE").unwrap()]);
        assert_eq!(mouse_keys(&[look(LookBy::Always, None), look(LookBy::Always, None)]), [Input::Key(keys::UNDER_ESCAPE)]);
    }

    #[test]
    fn f8_and_cmd_g_are_the_controls_only_once_one_is_set_up() {
        let starter = |shape| layout::starter(shape, 1280.0, 720.0);
        assert!(!shortcut_is_ours(false, None), "no file: the app's");
        assert!(!shortcut_is_ours(false, Some(&Layout { warned: true, ..Layout::default() })), "only the warning read: the app's");
        assert!(shortcut_is_ours(false, Some(&Layout { wide: Some(starter(Shape::Wide)), ..Layout::default() })));
        assert!(shortcut_is_ours(false, Some(&Layout { tall: Some(starter(Shape::Tall)), ..Layout::default() })), "either shape");
        assert!(!shortcut_is_ours(false, Some(&Layout { wide: Some(vec![]), ..Layout::default() })), "every control removed");
        // On, and the file gone (or unreadable) meanwhile: the keys still turn them off.
        assert!(shortcut_is_ours(true, None));
    }

    #[test]
    fn a_held_key_is_let_go_once_the_system_says_it_is_up() {
        let mut held: HashMap<u16, bool> = HashMap::new();
        held.insert(0x0D, false); // W
        held.insert(0x38, false); // left Shift
        // Both down: nothing let go, both seen.
        assert!(released(&mut held, |_| Some(true)).is_empty());
        assert_eq!(held.len(), 2);
        // W up (its release went to the lock screen, or to a menu): let go; Shift still down.
        assert_eq!(released(&mut held, |k| Some(k != 0x0D)), [0x0D]);
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [0x38]);
        // A key the system has never said is down is never let go by it…
        let mut fresh: HashMap<u16, bool> = HashMap::from([(0x31, false)]);
        assert!(released(&mut fresh, |_| Some(false)).is_empty());
        assert!(fresh.contains_key(&0x31));
        // …and a system that cannot say lets nothing go.
        assert!(released(&mut held, |_| None).is_empty());
        assert_eq!(held.len(), 1);
    }
}
