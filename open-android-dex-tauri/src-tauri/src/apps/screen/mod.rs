//! The program that shows a phone's own screen in a window, and is nothing
//! else (doc/phone-screen.md): no main window, no page, no Tauri. (On a Mac a
//! second run of it is the page to set up game controls: game/apart.rs.)
//!
//! The icon by the clock starts one of them for each phone it is asked to
//! show, so the app does not have to be open. The window and everything in it
//! is the app windows' (`native`, `link`), and so is the phone's half
//! (`host`); this is what is around them here: how the program is told what to
//! do and says how it goes, the way to the phone kept, and the end.
//!
//! What the two say to each other, a line each time:
//!
//! - the icon, on this program's stdin: `front`, `way <serial>` (the phone is
//!   reached by this now), `gone` (by nothing at the moment), `sound off` and
//!   `sound on` (the phone's desktop has its sound, or no longer), `close`.
//!   Its end is the icon's end: the window closes. Started with `--ready` it
//!   waits for `go` before any of that ([`asked_for`]).
//! - this program, on its stdout: `open x,y,w,h` (the first picture is there,
//!   and where), `moved x,y,w,h`, `lost`, `back`, `problem <a sentence>`. And
//!   where files were still on their way as the window was closed: `closed`, for
//!   the icon to open another one when it is asked, and once they have arrived
//!   `done <a sentence>` ([`carry_on`]). Everything for the log goes to stderr.
//!
//! It ends with one of [`End`]'s numbers, its last words on stderr saying why.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::around::{Around, Program};
use super::link::{self, Event, Refused, Route, ScreenSpec, Surface};
use super::place::At;
use super::{adbsock, clipboard, copied, drops, game, host, native, now_over, on_cable, sound, underway, via};

mod companion;
mod launcher;
#[cfg(target_os = "macos")]
mod mac;

/// How a run ends: what the icon goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// By the person, or by the icon.
    Closed = 0,
    /// The phone did not come back.
    Away = 2,
    /// It cannot show this phone: the icon tries scrcpy.
    NoPicture = 3,
    /// It was ready, and nobody asked for it in time; or it was not ready after all.
    Unready = 4,
}

/// One run is one phone: what its server is kept under (host.rs).
const PHONE: &str = "phone";
/// How long it is ready for somebody to ask for the window ([`asked_for`]).
const READY_FOR: Duration = Duration::from_secs(20);
/// From the start to the first picture, at the very most. A Redmi 9A takes a
/// few seconds to start the phone's half; past this it is not coming, and the
/// person is waiting for scrcpy's window instead.
const FIRST_PICTURE: Duration = Duration::from_secs(12);
/// What one that was ready gets from when it was asked, at the least: past this
/// it was not ready after all, and another one starts from the beginning. One
/// that was asked a moment after its own start has what is left of the time above.
const IF_READY: Duration = Duration::from_secs(6);
/// How long a phone whose way went has to come back by one: as long as its own
/// half of the app keeps everything for this window (`Screen` on the phone).
const AWAY: Duration = Duration::from_secs(30);
/// How often it is asked for meanwhile.
const AGAIN: Duration = Duration::from_millis(400);
/// How long a connection made again has to bring its picture before another is tried.
const ITS_PICTURE: Duration = Duration::from_secs(4);
/// How long a cable has to be there before a window that is fine over Wi-Fi
/// goes over to it. No longer than it takes to push the plug in: a Samsung
/// phone starts its adbd anew some seconds after that, but it ends what goes
/// over Wi-Fi as well, so there is nothing to wait for.
const CABLE_STAYS: Duration = Duration::from_secs(2);
/// A cable that is lost again sooner than this is a bad one ([`settles`]).
const CABLE_HOLDS: Duration = Duration::from_secs(30);
/// The longest a cable is waited for.
const CABLE_AT_MOST: Duration = Duration::from_secs(60);
/// How often the phone's server is asked for while only the window is there.
const UNHEARD: Duration = Duration::from_secs(2);
/// So many pictures that broke off on a phone that was there, this close
/// together, are a phone that cannot be shown so.
const BREAKS: usize = 3;
const BREAKS_WITHIN: Duration = Duration::from_secs(60);
/// What a window gets to close.
const CLOSES_IN: Duration = Duration::from_millis(1500);
/// What this program gets for whatever it is doing, over the limit that has:
/// adb, a phone or a driver of this computer can hold a thread for good, and
/// then nobody could close it, or get scrcpy's window in its place.
const AT_THE_LATEST: Duration = Duration::from_secs(3);
/// Files that were on their way as the window was closed are waited for as long as they move. A little longer than a file
/// waits for more of itself (fetch.rs, `READ_TIMEOUT`): what that says is about the file, and better than a word about all.
const STANDS_STILL: Duration = Duration::from_secs(40);

/// How it is started: the icon's `Screens::program` writes this line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Args {
    serial: String,
    /// What the phone is called.
    name: String,
    /// Where adb, scrcpy and the phone's half of the app lie.
    bin: PathBuf,
    /// Where the person's settings are kept.
    settings: Option<PathBuf>,
    /// Where the picture goes, when that is known: it comes back, or it stood there before.
    at: Option<At>,
    /// Else the free part of the computer's screen, and which place in it (place.rs).
    room: Option<At>,
    slot: u32,
    /// Its sound may come here.
    sound: bool,
    /// It comes back by itself: it leaves the keyboard where it is.
    behind: bool,
    /// Started by hand, with no icon to listen to: stdin's end is nothing then.
    alone: bool,
    /// Nobody has asked for the window yet, but may at any moment.
    ready: bool,
}

impl Args {
    fn parse(line: impl IntoIterator<Item = String>) -> Result<Args, String> {
        let mut a = Args {
            serial: String::new(),
            name: "Your phone".into(),
            bin: PathBuf::new(),
            settings: None,
            at: None,
            room: None,
            slot: 0,
            sound: true,
            behind: false,
            alone: false,
            ready: false,
        };
        a.read(line)?;
        if a.serial.is_empty() || a.bin.as_os_str().is_empty() {
            return Err("--serial and --bin are needed".into());
        }
        Ok(a)
    }

    /// What stands in `line` too.
    fn read(&mut self, line: impl IntoIterator<Item = String>) -> Result<(), String> {
        let a = self;
        let mut line = line.into_iter();
        while let Some(key) = line.next() {
            let mut value = || line.next().ok_or_else(|| format!("{key} is followed by nothing"));
            let place = |v: String| At::parse(&v).ok_or_else(|| format!("{v} is no place"));
            match key.as_str() {
                "--serial" => a.serial = value()?,
                "--name" => a.name = value()?,
                "--bin" => a.bin = value()?.into(),
                "--settings" => a.settings = Some(value()?.into()),
                "--at" => a.at = Some(place(value()?)?),
                "--room" => a.room = Some(place(value()?)?),
                "--slot" => a.slot = value()?.parse().map_err(|_| "--slot takes a number")?,
                "--no-sound" => a.sound = false,
                "--behind" => a.behind = true,
                "--alone" => a.alone = true,
                "--ready" => a.ready = true,
                other => return Err(format!("{other} means nothing here")),
            }
        }
        Ok(())
    }
}

/// What the icon says.
#[derive(Debug, PartialEq, Eq)]
enum Told {
    Front,
    Way(String),
    Gone,
    Sound(bool),
    Close,
}

impl Told {
    fn parse(line: &str) -> Option<Told> {
        let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        Some(match (word, rest.trim()) {
            ("front", "") => Told::Front,
            ("way", serial) if !serial.is_empty() => Told::Way(serial.to_string()),
            ("gone", "") => Told::Gone,
            ("sound", "off") => Told::Sound(false),
            ("sound", "on") => Told::Sound(true),
            ("close", "") => Told::Close,
            _ => return None,
        })
    }
}

/// What the run waits for, from whichever thread it comes.
enum News {
    Told(Told),
    /// The window's own.
    Window(Event),
    Moved(At),
    /// The phone was asked for by this way, and how that went.
    Tried(String, Result<(), String>),
    /// Its server, which speaks for the phone as a whole, is spoken to again; or it is not.
    Heard(bool),
}

/// Everything this program says to the log, for the icon to write down.
struct Log;

/// What adb calls the phone: its number, or where it is on the network. That
/// stays out of the icon's log, which people send around when something does
/// not work: it says "USB" or "Wi-Fi" there.
static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn is_called(serial: &str) {
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    if !names.iter().any(|n| n == serial) {
        names.push(serial.to_string());
    }
}

fn without(names: &[String], line: String) -> String {
    names.iter().fold(line, |line, name| if line.contains(name.as_str()) { line.replace(name.as_str(), via(name)) } else { line })
}

impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }

    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let line = without(&NAMES.lock().unwrap_or_else(PoisonError::into_inner), format!("{}\n", r.args()));
            // One write a line, so that two threads' lines never mix.
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// A line for the icon. One that nobody reads any more is no matter: stdin says so too.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("{line}\n").as_bytes()).and_then(|()| out.flush());
}

/// The whole program: what it ends with.
pub fn main() -> i32 {
    let started = Instant::now();
    // A run that only ends one program with another (mac.rs) is no window.
    #[cfg(target_os = "macos")]
    if let Some(code) = mac::until() {
        return code;
    }
    // Nor is one that is the page to set up a game's controls.
    #[cfg(target_os = "macos")]
    if let Some(code) = crate::game_page() {
        return code;
    }
    if log::set_logger(&Log).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    // Kept in the Dock, it is started from there without a word: the app is what that person wants.
    #[cfg(target_os = "macos")]
    if std::env::args().len() < 2 {
        return mac::open_the_app();
    }
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            log::error!("{e}");
            return End::NoPicture as i32;
        }
    };
    #[cfg(windows)]
    {
        super::keep_our_pipes();
        come_first();
        // Before the first window: a window's pixels are the screen's own.
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        // SAFETY: no window has been made yet.
        let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        run(args, started) as i32
    }
    #[cfg(target_os = "macos")]
    {
        // The main thread is AppKit's.
        mac::around(move || run(args, started) as i32)
    }
}

/// This program before the others of a busy computer. The threads that carry the
/// picture and the hand ask for that themselves (`urgent` in win/mod.rs), but
/// Windows' decoder has threads of its own: behind the others they needed 8 ms
/// for a picture instead of 1 to 2.
#[cfg(windows)]
fn come_first() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS};
    // SAFETY: this process, which may.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) };
}

/// Ends this program with `code`, at once.
///
/// Windows' usual end takes the threads away first, wherever they are, and then
/// asks every DLL to tidy up. One of the graphics card's or the decoder's can
/// wait there for a thread that is gone, for good: no window any more, but a
/// program that the icon waits for. Nothing is left for a DLL to do here: what
/// was copied and what was changed in the settings is written as it happens.
pub fn leave(code: i32) -> ! {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        // SAFETY: this process, which may.
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    }
    std::process::exit(code)
}

/// Ends the program with `end` after `limit`, if it is `still` as it was. The
/// limit counts from when nothing is on its way any more.
fn at_the_latest(limit: Duration, end: End, still: impl Fn() -> bool + Send + 'static) {
    std::thread::spawn(move || {
        let mut at = Instant::now() + limit;
        while let Some(left) = at.checked_duration_since(Instant::now()) {
            std::thread::sleep(left.min(Duration::from_millis(500)));
            if underway::moves(STANDS_STILL) {
                at = Instant::now() + limit;
            }
        }
        if still() {
            log::warn!("something hangs: ended with {end:?}");
            leave(end as i32);
        }
    });
}

/// What the run, its window and the phone's half of it share.
struct Here {
    args: Args,
    news: Sender<News>,
    window: OnceLock<Arc<native::Window>>,
    companion: OnceLock<companion::Companion>,
    /// Its first picture has been there.
    live: AtomicBool,
    /// The window has gone.
    over: AtomicBool,
    /// How many connections were made again for the window ([`reach`]).
    made: AtomicU64,
}

impl Here {
    fn new(args: Args, news: mpsc::Sender<News>) -> Here {
        Here {
            args,
            news,
            window: OnceLock::new(),
            companion: OnceLock::new(),
            live: AtomicBool::new(false),
            over: AtomicBool::new(false),
            made: AtomicU64::new(0),
        }
    }

    /// The way the window reaches its phone now.
    fn serial(&self) -> String {
        self.window.get().map_or_else(|| self.args.serial.clone(), |w| w.serial())
    }

    fn look_at_the_sound(&self) {
        if let Some(c) = self.companion.get() {
            c.look();
        }
    }

    /// The phone's desktop is open on this computer, or on its way.
    fn hushed(&self) -> bool {
        self.companion.get().is_some_and(|c| c.hushed())
    }

    fn is_live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    fn is_over(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }

    fn has_a_window(&self) -> bool {
        self.window.get().is_some() && !self.is_over()
    }
}

/// This program, around its window.
struct Small(Arc<Here>);

impl Around for Small {
    fn bin(&self) -> Result<PathBuf, String> {
        Ok(self.0.args.bin.clone())
    }

    fn start_adb(&self) -> Result<(), String> {
        let adb = self.0.args.bin.join(crate::adb::exe_name("adb"));
        let mut cmd = std::process::Command::new(adb);
        // As the app starts it (adb.rs, adb_command): a leftover of these turns off finding phones over Wi-Fi.
        cmd.arg("start-server").env_remove("ADB_MDNS_OPENSCREEN").env_remove("ADB_MDNS");
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        crate::adb::hide_console(&mut cmd);
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("adb did not start ({s})")),
            Err(e) => Err(format!("adb did not start ({e})")),
        }
    }

    fn settings(&self) -> Option<PathBuf> {
        self.0.args.settings.clone()
    }

    fn sound(&self) -> (bool, bool) {
        crate::config::sound(&self.settings().map(|d| crate::config::load(&d)).unwrap_or_default())
    }

    fn set_sound(&self, _serial: &str, forward: bool, duplicate: bool) {
        if let Some(dir) = self.settings() {
            crate::config::set_sound(&dir, forward, duplicate);
        }
        self.0.look_at_the_sound();
    }

    fn muted_changed(&self, serial: &str) {
        if let Some(w) = self.0.window.get() {
            w.show_muted(host::sound_muted(serial));
        }
        self.0.look_at_the_sound();
    }

    fn left(&self) {
        let _ = self.0.news.send(News::Heard(false));
    }

    /// Nothing of the clipboard, either way, as long as nobody has asked for the window ([`asked_for`]), nor once it has
    /// gone: only what was on its way is brought to its end then.
    fn copied_text(&self, phone: &str, text: &str, fresh: bool) {
        if !self.0.has_a_window() {
            return;
        }
        if fresh {
            clipboard::set(text);
        }
        copied::text(phone, text);
    }

    fn copied_files(&self, serial: &str, phone: &str, said: &serde_json::Value) {
        if !self.0.has_a_window() {
            return;
        }
        copied::files(serial, phone, said, || {
            let w = self.0.window.get()?.clone();
            Some(Arc::new(move |text, busy| w.note(text, busy)))
        });
    }

    fn edit_controls(&self, session: Arc<game::Session>) {
        match page_program(&self.0.args.bin) {
            Some(program) => game::apart::open(&program, session),
            None => {
                log::warn!("the app is not where it was: no page to set up game controls");
                session.note(game::apart::NOT_OPEN);
            }
        }
    }

    fn controls_closed(&self, id: u64) {
        game::apart::closed(id);
    }
}

/// The program that shows the page to set up a game's controls. The app is two
/// folders above `bin`, where it keeps what it brings along: installed,
/// portable and in development alike.
#[cfg(windows)]
fn page_program(bin: &std::path::Path) -> Option<PathBuf> {
    bin.ancestors().skip(1).take(3).map(|d| d.join("open-android-dex-tauri.exe")).find(|p| p.is_file())
}

/// This one, once more: it may start itself where the sandbox does not let it start the app.
#[cfg(not(windows))]
fn page_program(_bin: &std::path::Path) -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// What the window asks of the program around it.
struct Room {
    here: Arc<Here>,
    program: Program,
    launcher: Arc<launcher::Launcher>,
}

impl Room {
    fn new(here: Arc<Here>, program: Program) -> Room {
        Room { launcher: launcher::Launcher::new(here.clone(), program.clone()), here, program }
    }
}

impl link::Host for Room {
    fn event(&self, e: Event) {
        let _ = self.here.news.send(News::Window(e));
    }

    fn clip(&self, why: clipboard::For) -> Result<Option<clipboard::Clip>, String> {
        copied::for_phone(&self.here.serial(), why)
    }

    fn sound_menu(&self) -> Vec<sound::Item> {
        sound::menu_for(&self.program, &self.here.serial())
    }

    fn pick_sound(&self, choice: sound::Choice, window: Arc<dyn Surface>) {
        sound::pick(&self.program, &self.here.serial(), choice, window);
    }

    /// Onto whatever the phone shows there, which has no name here.
    fn dropped(&self, paths: Vec<PathBuf>, on: Option<drops::On>, window: Arc<dyn Surface>) {
        let Some(route) = self.here.window.get().map(|w| w.route()) else { return };
        drops::send(route.serial, route.socket, paths, on, String::new(), self.launcher.tip(), move |n| {
            window.note(Some(n.text), n.busy)
        });
    }

    fn launcher(&self, state: link::Launcher, window: Arc<dyn Surface>) {
        self.launcher.stands(state, window);
    }

    fn set_up_files(&self, window: Arc<dyn Surface>) {
        self.launcher.set_up(window);
    }

    fn copying(&self, window: Arc<dyn Surface>) {
        copied::asked(PHONE, window);
    }

    fn moved(&self, at: At) {
        let _ = self.here.news.send(News::Moved(at));
    }

    /// Xiaomi's phones take the pictures' switch and the fingers' as two. In
    /// the icon's words for the same thing with scrcpy (its screen.rs).
    fn no_input(&self) {
        say(&format!(
            "problem {} shows its screen, but can't be clicked from here yet. On the phone, open Settings, then Developer options, and turn on “USB debugging (Security settings)”.",
            self.here.args.name
        ));
    }
}

/// How long the next cable has to be there before the window takes it: `last`
/// was that for the one that held for `held`. Three times as long after each
/// that broke, or a cable that comes and goes would take the window along.
fn settles(last: Duration, held: Duration) -> Duration {
    if held < CABLE_HOLDS {
        (last * 3).min(CABLE_AT_MOST)
    } else {
        CABLE_STAYS
    }
}

/// The phone's half is on its way, and the window waits to be asked for: most
/// of what a first picture takes is that half's start, so the icon has it
/// started while somebody still looks for the button. `go` brings the rest of
/// the command line, a tab between its words. Nobody asks for a while, or the
/// icon goes: that is the end.
fn asked_for(args: &mut Args) -> Result<(), End> {
    let settled = Arc::new(AtomicBool::new(false));
    let too_late = settled.clone();
    std::thread::spawn(move || {
        std::thread::sleep(READY_FOR);
        if !too_late.swap(true, Ordering::SeqCst) {
            host::stop_all();
            leave(End::Unready as i32);
        }
    });
    let mut line = String::new();
    let heard = std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0);
    if settled.swap(true, Ordering::SeqCst) {
        // Asked for in the moment of its end, which the icon sees: it starts another.
        loop {
            std::thread::park();
        }
    }
    let mut words = line.trim_end().split('\t').map(str::to_string);
    match words.next().as_deref() {
        Some("go") if heard => args.read(words).map_err(|e| {
            log::error!("{e}");
            End::NoPicture
        }),
        _ => Err(End::Closed),
    }
}

/// From the start to the end of the window.
fn run(mut args: Args, mut started: Instant) -> End {
    is_called(&args.serial);
    let (news, heard) = mpsc::channel();
    let here = Arc::new(Here::new(args.clone(), news.clone()));
    let program = Program::new(Small(here.clone()));

    // The window is made while the phone's half starts, and waits for it at
    // its socket: the two take as long as the longer of them.
    let socket = host::new_socket();
    adbsock::expect(&socket);
    let failed = Arc::new(AtomicBool::new(false));
    {
        let (program, serial, socket, failed) = (program.clone(), here.args.serial.clone(), socket.clone(), failed.clone());
        std::thread::spawn(move || {
            if let Err(e) = host::start_at(&program, &serial, PHONE, socket) {
                log::warn!("{e}");
                failed.store(true, Ordering::SeqCst);
            }
        });
    }
    let (mut limit, no_picture) = (FIRST_PICTURE, if args.ready { End::Unready } else { End::NoPicture });
    if args.ready {
        let asked = asked_for(&mut args);
        // The phone may have been on its way still when this was started: another one tries it anew.
        let end = asked.err().or(failed.load(Ordering::SeqCst).then_some(End::Unready));
        if let Some(end) = end {
            host::stop_all();
            return end;
        }
        limit = IF_READY.max(FIRST_PICTURE.saturating_sub(started.elapsed()));
        started = Instant::now();
        // What was copied on the phone until now went nowhere: the same once more is news.
        if let Some(server) = host::of_phone(PHONE) {
            server.forget_clipboard();
        }
    }
    listen(news.clone(), args.alone);
    #[cfg(target_os = "macos")]
    {
        mac::tell(news);
        mac::into_the_dock();
    }
    {
        let here = here.clone();
        at_the_latest(limit + AT_THE_LATEST, no_picture, move || !here.is_live());
    }
    let _ = here.companion.set(companion::Companion::new(program.clone()));
    let spec = ScreenSpec {
        id: 1,
        serial: args.serial.clone(),
        socket,
        name: args.name.clone(),
        icon_png: icon(&args.bin),
        at: args.at,
        room: args.room,
        slot: args.slot,
        behind: args.behind,
        direct: on_cable(&args.serial),
        via: via(&args.serial),
        clicked: started,
        game: Some(game::Session::of_screen(&program, 1)),
    };
    let mut end = match native::open_screen(spec, Arc::new(Room::new(here.clone(), program.clone()))) {
        Ok(window) => {
            let _ = here.window.set(window.clone());
            // Where a game controller on this computer looks for the window in front (gamepad.rs).
            super::windows().lock().unwrap().insert(window.id, window.clone());
            Run {
                way: here.args.serial.clone(),
                here: here.clone(),
                program,
                window,
                sound: args.sound,
                started,
                limit,
                cable: Cable { since: started, settle: CABLE_STAYS },
                lost: None,
                trying: HashMap::new(),
                asked: started,
                again: started,
                why_not: String::new(),
                unheard: None,
                move_at: None,
                breaks: Vec::new(),
                closing: None,
            }
            .until_its_end(&heard)
        }
        Err(e) => {
            log::error!("no window: {e}");
            End::NoPicture
        }
    };
    if end == End::NoPicture && !here.is_live() {
        end = no_picture;
    }
    here.over.store(true, Ordering::SeqCst);
    // Nobody closes a window any more: a Mac's Quit from now on is the end itself.
    drop(heard);
    at_the_latest(AT_THE_LATEST, end, || true);
    // The sound first: it never outlives its picture.
    if let Some(c) = here.companion.get() {
        c.end();
    }
    if end == End::Closed {
        carry_on();
    } else if underway::moves(STANDS_STILL) {
        // The window went by itself, and scrcpy's may come next: nobody would know that a film did not arrive.
        not_through("The connection to your phone broke.");
    }
    host::stop_all();
    end
}

/// The window is closed. Files that are on their way still arrive: a film that
/// was half over would be lost without a word. The icon hears how it went, and
/// has a notice for it.
fn carry_on() {
    underway::tell(|how| say(&format!("done {how}")));
    if underway::moves(STANDS_STILL) {
        log::info!("the window is closed, and files are still on their way");
        say("closed");
        #[cfg(target_os = "macos")]
        mac::out_of_the_dock();
        if !underway::finish(STANDS_STILL) {
            not_through("Your phone stopped answering.");
        }
    }
}

fn not_through(why: &str) {
    say(&format!("done Not everything was copied. {why}"));
}

/// Our logo, for the window: beside what scrcpy's window has it from.
fn icon(bin: &std::path::Path) -> Option<Vec<u8>> {
    std::fs::read(bin.parent()?.join("icon").join("scrcpy.png")).ok()
}

/// What the icon says, line by line, to its end.
fn listen(news: Sender<News>, alone: bool) {
    let tell = move |told: Told| {
        if told == Told::Close {
            at_the_latest(CLOSES_IN + AT_THE_LATEST, End::Closed, || true);
        }
        let _ = news.send(News::Told(told));
    };
    let _ = std::thread::Builder::new().name("icon".into()).spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match Told::parse(&line) {
                Some(told) => tell(told),
                None => log::warn!("the icon said something else: {line}"),
            }
        }
        if !alone {
            tell(Told::Close);
        }
    });
}

/// How the phone's cable has held until now.
struct Cable {
    /// Since when the window has the connection it has, by whatever way.
    since: Instant,
    /// How long a cable has to be there before the window takes it.
    settle: Duration,
}

impl Cable {
    /// The window has another connection.
    fn begins(&mut self, now: Instant) {
        self.since = now;
    }

    /// The one it had was the cable's, and that broke.
    fn breaks(&mut self, now: Instant) {
        self.settle = settles(self.settle, now - self.since);
    }
}

/// A window from its making to its end.
struct Run {
    here: Arc<Here>,
    program: Program,
    window: Arc<native::Window>,
    /// Its sound may come here.
    sound: bool,
    started: Instant,
    /// How long after that the first picture may come.
    limit: Duration,
    /// The way to the phone, as the icon last said it.
    way: String,
    cable: Cable,
    /// When its connection went, until a picture comes again.
    lost: Option<Instant>,
    /// The ways being tried now, each on a thread of its own: one that hangs keeps no other waiting. With [`Here::made`] as
    /// it was before.
    trying: HashMap<String, u64>,
    /// When the phone was asked for last, and when it is again, while it is away.
    asked: Instant,
    again: Instant,
    /// Why it was not reached, as the log has it already.
    why_not: String,
    /// When its server is asked for, the window being there without it.
    unheard: Option<Instant>,
    /// When a window that is fine where it is moves to `way`.
    move_at: Option<Instant>,
    /// When its picture broke off on a phone that was there.
    breaks: Vec<Instant>,
    /// It was told to close, and what it ends with.
    closing: Option<(Instant, End)>,
}

impl Run {
    fn until_its_end(mut self, heard: &mpsc::Receiver<News>) -> End {
        loop {
            match heard.recv_timeout(self.next_look()) {
                Ok(news) => {
                    if let Some(end) = self.hear(news) {
                        return end;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return End::Closed,
            }
            if let Some(end) = self.look() {
                return end;
            }
        }
    }

    /// When there is something to do without any news.
    fn next_look(&self) -> Duration {
        let now = Instant::now();
        let mut at = now + Duration::from_secs(3600);
        if let Some((since, _)) = self.closing {
            at = at.min(since + CLOSES_IN);
        } else if !self.live() {
            at = at.min(self.started + self.limit);
        } else if let Some(lost) = self.lost {
            at = at.min(lost + AWAY).min(self.again);
        } else {
            at = [self.move_at, self.unheard].into_iter().flatten().fold(at, Instant::min);
        }
        at.saturating_duration_since(now)
    }

    fn hear(&mut self, news: News) -> Option<End> {
        match news {
            News::Told(told) => self.told(told),
            News::Moved(at) => say(&format!("moved {at}")),
            News::Tried(way, how) => {
                let alone = self.trying.remove(&way) == Some(self.here.made.load(Ordering::SeqCst));
                match how {
                    // Its picture says that it is back, a moment later.
                    Ok(()) => {
                        log::info!("over {} now", via(&way));
                        if let Some(server) = host::of_phone(PHONE) {
                            server.forget_clipboard();
                        }
                        self.again = Instant::now() + ITS_PICTURE;
                        self.why_not.clear();
                        // Also of a window that lost nothing and only went over: no picture says `Back` there.
                        self.cable.begins(Instant::now());
                        if self.lost.is_none() {
                            self.window.note(Some(now_over(&way).into()), false);
                        }
                        self.shows();
                        self.speak_to_it();
                        self.move_at = self.moves_at();
                    }
                    Err(e) => {
                        self.again = Instant::now() + AGAIN;
                        // A window that is fine where it is tries it once more later: the phone may not be ready yet.
                        if self.lost.is_none() && way == self.way && self.window.serial() != way {
                            // One that another was quicker than has not failed.
                            if alone {
                                self.cable.settle = settles(self.cable.settle, Duration::ZERO);
                            }
                            self.move_at = self.moves_at();
                        }
                        let why = format!("not over {}: {e}", via(&way));
                        if why != self.why_not {
                            log::info!("{why}");
                            self.why_not = why;
                        }
                    }
                }
            }
            // The windows' Mute is its to say, so there is no sound without it.
            News::Heard(true) => self.here.look_at_the_sound(),
            News::Heard(false) => self.unheard = Some(Instant::now() + UNHEARD),
            News::Window(e) => return self.window_said(e),
        }
        None
    }

    fn told(&mut self, told: Told) {
        match told {
            Told::Front => {
                self.window.focus();
                self.window.wake();
            }
            Told::Way(way) => {
                is_called(&way);
                // News of it: one that is away is asked for at once.
                (self.way, self.again) = (way, Instant::now());
                self.move_at = self.moves_at();
            }
            // The window's own connection says when it is over: the icon may know it sooner, never better.
            Told::Gone => self.move_at = None,
            Told::Sound(on) => {
                if let Some(c) = self.here.companion.get() {
                    c.hush(!on);
                }
            }
            Told::Close => self.close(End::Closed),
        }
    }

    fn window_said(&mut self, e: Event) -> Option<End> {
        match e {
            Event::Live(after) => {
                self.here.live.store(true, Ordering::Relaxed);
                self.cable.begins(Instant::now());
                log::info!("on the screen {} ms after the start", after.as_millis());
                match self.window.place() {
                    Some(at) => say(&format!("open {at}")),
                    None => say("open"),
                }
                self.window.show_muted(host::sound_muted(&self.window.serial()));
                self.shows();
                // The controls of the game that is in front there, if they are on for it.
                if let Some(g) = self.window.game() {
                    g.live();
                }
                let here = self.here.clone();
                copied::watch(move || if here.is_over() { Vec::new() } else { vec![here.serial()] });
            }
            Event::Lost => {
                log::info!("the connection went");
                self.lost_now();
            }
            Event::Back(after) => {
                log::info!("its picture is back over {}, after {} ms", via(&self.window.serial()), after.as_millis());
                self.lost = None;
                self.cable.begins(Instant::now());
                // It may have come by the other way while the one the icon named was tried too.
                self.move_at = self.moves_at();
                say("back");
                self.window.show_muted(host::sound_muted(&self.window.serial()));
                self.shows();
            }
            Event::Failed(why) => {
                log::warn!("the phone does not show its screen: {why}");
                if !self.live() {
                    return Some(End::NoPicture);
                }
                // It showed it before: opened anew, unless it keeps breaking.
                let now = Instant::now();
                self.breaks.retain(|b| now - *b < BREAKS_WITHIN);
                self.breaks.push(now);
                if self.breaks.len() >= BREAKS {
                    return Some(End::NoPicture);
                }
                self.lost_now();
            }
            Event::Closed => {
                if let Some(g) = self.window.game() {
                    g.closed();
                }
                return Some(self.closing.map_or(End::Closed, |(_, end)| end));
            }
        }
        None
    }

    /// Its first picture has been there.
    fn live(&self) -> bool {
        self.here.is_live()
    }

    fn lost_now(&mut self) {
        let now = Instant::now();
        // At once, also when a connection made again went before its picture came.
        self.again = now.max(self.asked + AGAIN);
        if self.lost.is_none() {
            self.lost = Some(now);
            if on_cable(&self.window.serial()) {
                self.cable.breaks(now);
            }
            say("lost");
            // Game controls let go of everything, and give the mouse back.
            if let Some(g) = self.window.game() {
                g.blur();
            }
            // Its sound came the same way.
            if let Some(c) = self.here.companion.get() {
                c.shows(None);
            }
        }
    }

    /// The phone is in the window, by the way it has: its sound comes the same one.
    fn shows(&self) {
        if let Some(c) = self.here.companion.get().filter(|_| self.sound) {
            c.shows(Some(self.window.serial()));
        }
    }

    /// When a window that is fine where it is goes to the way the icon named:
    /// once that one has shown that it stays. Never, when it is there already.
    fn moves_at(&self) -> Option<Instant> {
        (self.window.serial() != self.way).then(|| Instant::now() + if on_cable(&self.way) { self.cable.settle } else { Duration::from_secs(1) })
    }

    /// What is due.
    fn look(&mut self) -> Option<End> {
        let now = Instant::now();
        if let Some((since, end)) = self.closing {
            return (now >= since + CLOSES_IN).then_some(end);
        }
        if !self.live() {
            if now < self.started + self.limit {
                return None;
            }
            log::warn!("no picture in {} s", self.limit.as_secs());
            return Some(End::NoPicture);
        }
        if let Some(lost) = self.lost {
            if now >= lost + AWAY {
                log::info!("the phone did not come back in {} s", AWAY.as_secs());
                self.close(End::Away);
            } else if now >= self.again {
                self.again = now + AGAIN;
                self.ask_for_it();
            }
            return None;
        }
        if self.move_at.is_some_and(|at| now >= at) {
            self.move_at = None;
            if self.window.serial() != self.way {
                self.ask_for_it();
            }
        }
        if self.unheard.is_some_and(|at| now >= at) {
            self.speak_to_it();
        }
        None
    }

    /// The phone asked for by the way the icon said last.
    fn ask_for_it(&mut self) {
        if self.trying.contains_key(&self.way) {
            return;
        }
        self.trying.insert(self.way.clone(), self.here.made.load(Ordering::SeqCst));
        self.asked = Instant::now();
        let (way, here, program) = (self.way.clone(), self.here.clone(), self.program.clone());
        let lost = self.lost.is_some();
        std::thread::spawn(move || {
            let how = reach(&here, &program, &way, lost);
            let _ = here.news.send(News::Tried(way, how));
        });
    }

    /// Its server spoken to by the way the window has.
    fn speak_to_it(&mut self) {
        self.unheard = None;
        let (way, program, news) = (self.window.serial(), self.program.clone(), self.here.news.clone());
        std::thread::spawn(move || {
            let _ = news.send(News::Heard(host::along(&program, &way, PHONE)));
        });
    }

    fn close(&mut self, end: End) {
        if self.closing.is_some() {
            return;
        }
        self.closing = Some((Instant::now(), end));
        match end {
            // Nobody to tell.
            End::Away => self.window.gone(),
            _ => self.window.close(),
        }
    }
}

/// The window's connection made over `way`: to the same window on the phone,
/// whose server outlives the way it was reached by, or — `lost`, and that one
/// gone — opened in it anew. The window keeps its last picture meanwhile.
///
/// Two ways can be tried at once, and one can hang for a long time: whichever
/// comes second leaves the window to the first.
fn reach(here: &Here, program: &Program, way: &str, lost: bool) -> Result<(), String> {
    let window = here.window.get().ok_or("there is no window")?;
    if !adbsock::is_there(way) {
        return Err("the phone is not there".into());
    }
    let made = here.made.load(Ordering::SeqCst);
    let again = |socket: &str, anew: bool| {
        if here.made.load(Ordering::SeqCst) != made {
            return Err(Refused::Failed("it came by another way first".into()));
        }
        let to = Route { serial: way.to_string(), socket: socket.to_string(), direct: on_cable(way), via: via(way) };
        window.reconnect(to, anew).inspect(|()| {
            here.made.fetch_add(1, Ordering::SeqCst);
        })
    };
    let socket = window.route().socket;
    let gone = match again(&socket, false) {
        Ok(()) => return Ok(()),
        Err(Refused::Failed(e)) if !lost => return Err(e),
        Err(Refused::Failed(e)) => {
            log::info!("the window on the phone is not reached: {e}");
            false
        }
        // That server is up, without this window.
        Err(Refused::Unknown | Refused::Gone) => true,
    };
    if here.made.load(Ordering::SeqCst) != made {
        return Err("it came by another way first".into());
    }
    let server = host::ensure_for_window(program, way, PHONE)?;
    let said = |e| match e {
        Refused::Failed(e) => e,
        Refused::Unknown | Refused::Gone => "the phone does not take the window".to_string(),
    };
    if server.socket == socket && !gone {
        // It was only the way that failed, for a moment: the window waits there still.
        return again(&socket, false).map_err(said);
    }
    log::info!("opened anew on {} server", if server.socket == socket { "the same" } else { "a new" });
    again(&server.socket, true).map_err(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Args, String> {
        Args::parse(line.split('|').map(str::to_string))
    }

    #[test]
    fn it_reads_the_line_it_is_started_with() {
        let a = args("--serial|192.168.1.20:5555|--name|Galaxy S25|--bin|C:\\a b\\bin|--settings|C:\\s|--at|10,40,300,650|--behind").unwrap();
        assert_eq!((a.serial.as_str(), a.name.as_str()), ("192.168.1.20:5555", "Galaxy S25"));
        assert_eq!(a.at, Some(At { x: 10, y: 40, w: 300, h: 650 }));
        assert!(a.behind && a.sound && !a.alone && a.room.is_none());

        // Started before anybody asked: what it did not know then comes with `go`.
        let mut early = args("--serial|S|--bin|b|--ready").unwrap();
        assert!(early.ready && early.room.is_none());
        early.read(["--room", "0,0,1600,900", "--slot", "1", "--behind"].map(String::from)).unwrap();
        assert_eq!((early.serial.as_str(), early.room, early.slot, early.behind), ("S", Some(At { x: 0, y: 0, w: 1600, h: 900 }), 1, true));

        let a = args("--serial|S|--bin|b|--room|0,0,1920,1040|--slot|2|--no-sound").unwrap();
        assert_eq!((a.room, a.slot, a.sound), (Some(At { x: 0, y: 0, w: 1920, h: 1040 }), 2, false));

        assert!(args("--serial|S").is_err(), "without the folder of the programs");
        assert!(args("--serial|S|--bin|b|--at|here").is_err());
        assert!(args("--serial|S|--bin|b|--at").is_err());
        assert!(args("--serial|S|--bin|b|--please").is_err());
    }

    #[test]
    fn a_bad_cable_is_waited_for_longer_each_time() {
        let mut wait = CABLE_STAYS;
        let waits: Vec<u64> = std::iter::repeat_with(|| { wait = settles(wait, Duration::from_secs(4)); wait.as_secs() }).take(5).collect();
        assert_eq!(waits, [6, 18, 54, 60, 60]);
        assert_eq!(settles(wait, Duration::from_secs(600)), CABLE_STAYS, "one that held is a good one again");

        // Minutes over Wi-Fi, then over to the cable by itself: only what the cable held counts.
        let (began, s) = (Instant::now(), Duration::from_secs);
        let mut cable = Cable { since: began, settle: CABLE_STAYS };
        cable.begins(began + s(300));
        cable.breaks(began + s(303));
        assert_eq!(cable.settle, s(6), "a loose plug");
        cable.begins(began + s(304));
        cable.begins(began + s(310));
        cable.breaks(began + s(350));
        assert_eq!(cable.settle, CABLE_STAYS);
    }

    #[test]
    fn the_log_does_not_name_the_phone() {
        let names = ["R5CT10".to_string(), "192.168.1.23:5555".into(), "adb-R5CT10-x._adb-tls-connect._tcp".into()];
        let line = without(&names, "apps [192.168.1.23:5555] app server up in 300ms\n".into());
        assert_eq!(line, "apps [Wi\u{2011}Fi] app server up in 300ms\n");
        assert_eq!(without(&names, "ERROR: Device R5CT10 is gone".into()), "ERROR: Device USB is gone");
        assert!(!without(&names, "over adb-R5CT10-x._adb-tls-connect._tcp".into()).contains("R5CT10"));
    }

    #[test]
    fn it_understands_the_icon() {
        assert_eq!(Told::parse("front"), Some(Told::Front));
        assert_eq!(Told::parse("way adb-X._adb-tls-connect._tcp\r"), Some(Told::Way("adb-X._adb-tls-connect._tcp".into())));
        assert_eq!(Told::parse("way"), None);
        assert_eq!(Told::parse("gone"), Some(Told::Gone));
        assert_eq!((Told::parse("sound off"), Told::parse("sound on")), (Some(Told::Sound(false)), Some(Told::Sound(true))));
        assert_eq!(Told::parse("close"), Some(Told::Close));
        assert_eq!(Told::parse("sound"), None);
        assert_eq!(Told::parse(""), None);
    }
}
