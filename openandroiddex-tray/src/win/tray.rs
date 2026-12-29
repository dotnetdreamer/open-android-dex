//! The one that stays: the icon by the clock, what it is told, and what it
//! tells. Everything a person sees runs on this file's thread, and everything
//! that takes time on others.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, SetProcessWorkingSetSize, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, NIN_SELECT, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::files::{Lot, News};
use super::folders::{self, Folders, Standing};
use super::icon::{self, Icon};
use super::menu::{self, Choice};
use super::sheet::{self, Card, Copy, Do, Move, Note, View, Way};
use super::{child, clip, panel, wide, Handle, APP_ID};
use crate::json::Json;
use crate::log;
use crate::phones::{Known, Phones, Search};
use crate::screen::{self, Screens};

/// The window other runs of this program, and the app, find this one by.
const CLASS: &str = "OpenAndroidDeXTray";
/// The icon was chosen with the keyboard: `NIN_SELECT` with the key bit, which the bindings leave out.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// Something is new: posted by any thread, once until it is looked at.
const CHANGED: u32 = WM_APP + 2;
/// A sentence waits in [`App::say`].
const SAY: u32 = WM_APP + 3;
/// While something moves: the panel, the small card and the icon follow it.
const TICK: usize = 1;
/// A moment after the panel closed: its memory goes back.
const REST: usize = 2;

/// What this program can be told, by another run of it: `--files R5CT10TRY01`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verb {
    /// Be there, and say so: the app's window has just been closed.
    Stay,
    /// A phone's files in Explorer, by its serial number or its adb serial.
    Files(String),
    /// The same without a window: its folder is there, and in the list at Explorer's left.
    Folder(String),
    /// A phone's own screen in a window, by the same numbers. The app and the
    /// phone's desktop ask for it with this too, so there is one window of it.
    Screen(String),
    /// The desktop of a phone begins to send its sound: the window of its screen
    /// does without from now on. Nothing starts for this.
    Hush(String),
    /// That desktop has ended: the window has the phone's sound again.
    Unhush(String),
    /// Close them again.
    Close(String),
    Undo(String),
    Cancel(String),
    /// Opens the panel, as a click on the icon does.
    Panel,
    /// Gone as soon as nothing is being copied any more.
    Quit,
    /// Gone now, whatever is being copied: another version of this program
    /// takes its place. What a phone has not got yet it gets the next time.
    End,
    /// The app has started. An icon that still runs out of another copy of it, or
    /// from before it was built anew, makes room for this one: it would go on
    /// opening that copy's programs. Without such a one nothing starts.
    Renew,
}

impl Verb {
    pub fn parse(args: &[String]) -> Verb {
        let of = |i: usize| args.get(i + 1).cloned().unwrap_or_default();
        for (i, a) in args.iter().enumerate() {
            match a.as_str() {
                "--stay" => return Verb::Stay,
                "--files" => return Verb::Files(of(i)),
                "--folder" => return Verb::Folder(of(i)),
                "--screen" => return Verb::Screen(of(i)),
                "--hush" => return Verb::Hush(of(i)),
                "--unhush" => return Verb::Unhush(of(i)),
                "--close" => return Verb::Close(of(i)),
                "--undo" => return Verb::Undo(of(i)),
                "--cancel" => return Verb::Cancel(of(i)),
                "--panel" => return Verb::Panel,
                "--quit" => return Verb::Quit,
                "--end" => return Verb::End,
                "--renew" => return Verb::Renew,
                _ => {}
            }
        }
        Verb::Stay
    }
}

/// What happened with a phone, for its card.
#[derive(Default)]
struct Happened {
    copied: Option<(usize, Instant)>,
    deleted: Option<(usize, Instant)>,
    problem: Option<String>,
    /// Why its screen is not here, or cannot be used from here.
    screen: Option<(String, Instant)>,
    /// Of what goes to it, and of what comes from it.
    pace: [Pace; 2],
}

/// How a copy goes, as seen from here.
#[derive(Default)]
struct Pace {
    since: Option<Instant>,
    /// How much of it was done when, these last seconds.
    seen: VecDeque<(Instant, u64)>,
    /// Seconds left, once that can be said.
    left: Option<f64>,
}

/// The small card that comes by itself.
#[derive(Default)]
struct Small {
    /// What it shows, or showed last, and when each of them was last so.
    moves: Vec<(Move, Instant)>,
    /// Not for what is being copied now: the person sent it away, or has seen all of it in the panel.
    enough: bool,
    /// When anything was last on its way.
    moved: Option<Instant>,
}

struct App {
    phones: Arc<Phones>,
    folders: Arc<Folders>,
    screens: Arc<Screens>,
    /// How many wait for a phone that is not known yet (`with_phone`).
    waiting: AtomicUsize,
    window: isize,
    happened: Mutex<HashMap<String, Happened>>,
    /// With whether it is about something that went wrong.
    say: Mutex<Vec<(String, bool)>>,
    /// Phones that are read out once they are known, and asked for by `--files` before that.
    posted: AtomicBool,
    /// The app's own program, for "Open the app".
    app: Mutex<Option<PathBuf>>,
    /// It was told to quit and waits for the files on their way: since when none are.
    leaving: Mutex<Option<Instant>>,
}

static APP: OnceLock<App> = OnceLock::new();

thread_local! {
    static ICON: std::cell::RefCell<Option<Icon>> = const { std::cell::RefCell::new(None) };
    static SMALL: std::cell::RefCell<Small> = std::cell::RefCell::default();
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The files the app brings: adb, scrcpy and the phone's half, beside this program.
pub fn beside() -> PathBuf {
    std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default()
}

/// Where the app keeps its settings.
fn settings() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(APP_ID)
}

/// Said each time the app's window is closed and this icon is what is left of
/// it: without a word the app would seem to have gone, and to have been ended.
const STAYS: &str = "Still running. Click its icon by the clock for your phone's files and screen, to open the app, or to quit.";

/// Whether this icon is here when the app's window is closed: it is until the
/// person says otherwise. The app keeps the answer in this file too (tray.rs there).
fn stays() -> bool {
    let text = std::fs::read_to_string(settings().join("tray.json")).unwrap_or_default();
    Json::parse(&text).and_then(|j| j.get("onClose").and_then(Json::text).map(|t| t != "quit")).unwrap_or(true)
}

fn set_stays(yes: bool) {
    let how = if yes { "tray" } else { "quit" };
    if let Err(e) = std::fs::create_dir_all(settings()).and_then(|()| std::fs::write(settings().join("tray.json"), format!("{{\n  \"onClose\": \"{how}\"\n}}"))) {
        log!("tray: the setting was not kept: {e}");
    }
}

/// The app's program: named by the app itself when it starts this one.
fn app_of(args: &[String]) -> Option<PathBuf> {
    let i = args.iter().position(|a| a == "--app")?;
    args.get(i + 1).map(PathBuf::from).filter(|p| p.is_file())
}

/// What a start of this program does about one that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    /// It stays: there is none.
    Stays,
    /// It ends, and nothing changes.
    Ends,
    /// It hands over what it was told, and ends.
    Tells,
    /// The other one ends, and this one stays.
    Takes,
    /// The other one is asked to go once it copies nothing. This one stays if that is at once.
    Asks,
}

/// `other`: whether one runs, and then whether it is this very program. Another version's, or that of a copy in another
/// folder, makes room: the one started last is the one that stays.
fn start(verb: &Verb, other: Option<bool>) -> Start {
    // For one that runs, whichever it is. These start none.
    let for_it = matches!(verb, Verb::Quit | Verb::End | Verb::Hush(_) | Verb::Unhush(_));
    match other {
        // Nobody asked for an icon here, nor for a copy to be given up.
        _ if *verb == Verb::Renew => if other == Some(false) { Start::Asks } else { Start::Ends },
        Some(this) => if for_it || this { Start::Tells } else { Start::Takes },
        None => if for_it { Start::Ends } else { Start::Stays },
    }
}

pub fn run(args: &[String]) -> i32 {
    // SAFETY: plain window calls on this thread; every text ends with a 0.
    unsafe {
        let class = wide(CLASS);
        let verb = Verb::parse(args);
        let other = FindWindowW(class.as_ptr(), null());
        let mut pid = 0;
        if !other.is_null() {
            GetWindowThreadProcessId(other, &mut pid);
        }
        match start(&verb, (!other.is_null()).then(|| is_this_program(pid))) {
            Start::Stays => {}
            Start::Ends => {
                if verb == Verb::End {
                    end_screens();
                }
                return 0;
            }
            Start::Tells => {
                // The click that started this run may bring a window to the front, and that one opens it.
                AllowSetForegroundWindow(pid);
                let told = tell(other, args);
                if verb == Verb::End {
                    gone(pid, FOR_ITS_END);
                    end_screens();
                }
                return if told { 0 } else { 1 };
            }
            Start::Takes => {
                log!("tray: takes the place of another copy of it");
                tell(other, &["--end".to_string()]);
                gone(pid, FOR_ITS_END);
            }
            Start::Asks => {
                tell(other, &["--quit".to_string()]);
                // One that copies goes when it is through, and the app's own icon comes when its window is closed.
                if !gone(pid, FOR_ROOM) {
                    return 0;
                }
                // In these seconds another start may have waited for the same: what was asked for goes first.
                std::thread::sleep(Duration::from_millis(300));
                if !FindWindowW(class.as_ptr(), null()).is_null() {
                    return 0;
                }
                log!("tray: takes the place of another copy of it, whose app has started");
            }
        }
        let instance = GetModuleHandleW(null());
        let c = WNDCLASSW { lpfnWndProc: Some(window), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&c);
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
        if hwnd.is_null() {
            return 1;
        }
        log!("tray: started ({})", env!("CARGO_PKG_VERSION"));
        let phones = Phones::new(beside().join("adb.exe"), settings().join("wireless-devices.json"), Box::new(changed));
        let folders = Folders::new(phones.clone(), beside().join("openandroiddex-wmd.dex"), Arc::new(told));
        let screens = Screens::new(phones.clone(), beside(), settings(), child::HANDS, Box::new(told_of_screen));
        let _ = APP.set(App {
            phones,
            folders,
            screens,
            waiting: AtomicUsize::new(0),
            window: hwnd as isize,
            happened: Mutex::default(),
            say: Mutex::default(),
            posted: AtomicBool::new(false),
            app: Mutex::new(app_of(args)),
            leaving: Mutex::default(),
        });
        std::thread::spawn(folders::tidy_up).join().ok();
        ICON.with(|i| *i.borrow_mut() = Some(Icon::new(hwnd)));
        obey(verb);
        rest_soon(hwnd);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if !panel::takes(&m) {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        panel::close();
        // Gone from the bar at once: what is left to do nobody waits for.
        ICON.with(|i| i.borrow_mut().take());
        if let Some(app) = APP.get() {
            app.phones.stop();
            app.screens.close_all();
            app.folders.close_all();
        }
        log!("tray: ended");
        0
    }
}

/// Tells the one that runs what this run was started with.
///
/// # Safety
/// `other` is that one's window.
unsafe fn tell(other: HWND, args: &[String]) -> bool {
    let mut line = args.join("\n").into_bytes();
    let data = COPYDATASTRUCT { dwData: 1, cbData: line.len() as u32, lpData: line.as_mut_ptr() as *mut _ };
    let mut r = 0;
    SendMessageTimeoutW(other, WM_COPYDATA, 0, &data as *const _ as LPARAM, SMTO_ABORTIFHUNG, 5000, &mut r) != 0
}

/// The program file of a running process.
fn program_of(pid: u32) -> Option<PathBuf> {
    // SAFETY: the text has room for as much as the call is told, and is cut to what came.
    unsafe {
        let p = Handle::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid))?;
        let (mut text, mut n) = (vec![0u16; 1024], 1024);
        (QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, text.as_mut_ptr(), &mut n) != 0).then(|| PathBuf::from(String::from_utf16_lossy(&text[..n as usize])))
    }
}

/// Whether that process is this very program file. One that does not say is taken for it.
fn is_this_program(pid: u32) -> bool {
    let Some(theirs) = program_of(pid) else { return true };
    // SAFETY: no arguments, no conditions.
    program_of(unsafe { GetCurrentProcessId() }).is_none_or(|ours| ours.as_os_str().eq_ignore_ascii_case(theirs.as_os_str()))
}

/// Ends each program for a phone's screen that runs out of this folder without an icon that knows it: its window is closed,
/// and it brings files to their end. Whoever says `--end` needs its file now.
fn end_screens() {
    // SAFETY: a number of our own process; the entry says its size, and the list is a handle of ours.
    unsafe {
        let ours = program_of(GetCurrentProcessId()).map(|p| p.with_file_name("openandroiddex-screen.exe"));
        let list = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        let (Some(ours), Some(list)) = (ours, list) else { return };
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut more = Process32FirstW(list.0, &mut one);
        while more != 0 {
            let pid = one.th32ProcessID;
            if program_of(pid).is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(ours.as_os_str())) {
                (child::HANDS.kill)(pid);
                gone(pid, FOR_ITS_END);
            }
            more = Process32NextW(list.0, &mut one);
        }
    }
}

/// How long one that was told to end may take: its folders go from Explorer first.
const FOR_ITS_END: u32 = 20_000;
/// And one that was only asked for room. With nothing to copy it goes within two seconds, and within five when a phone holds
/// up its window.
const FOR_ROOM: u32 = 10_000;

/// Waits for that process to end, so many milliseconds at most. Answers whether it has.
fn gone(pid: u32, wait: u32) -> bool {
    // SAFETY: a handle of our own; none means it has ended.
    unsafe { Handle::new(OpenProcess(PROCESS_SYNCHRONIZE, 0, pid)).is_none_or(|p| WaitForSingleObject(p.0, wait) == WAIT_OBJECT_0) }
}

// ── from the other threads ───────────────────────────────────────────────────

/// Has the window look at everything again, soon.
fn look_again() {
    let Some(app) = APP.get() else { return };
    if !app.posted.swap(true, Ordering::AcqRel) {
        // SAFETY: a message without anything in it, to our own window.
        unsafe { PostMessageW(app.window as HWND, CHANGED, 0, 0) };
    }
}

fn changed() {
    look_again();
    let Some(app) = APP.get() else { return };
    // Opening a folder takes seconds, and this is the thread that hears of phones.
    let folders = app.folders.clone();
    std::thread::spawn(move || folders.follow());
}

fn told(id: &str, news: News) {
    let Some(app) = APP.get() else { return };
    // The sentence of a problem can name a file: files.rs has a line about it without.
    if !matches!(news, News::Copying | News::Problem(_)) {
        log!("tray: {id}: {news:?}");
    }
    {
        let mut all = lock(&app.happened);
        let h = all.entry(id.to_string()).or_default();
        match &news {
            News::Copying | News::Away => {}
            News::Copied(n) => {
                h.copied = Some((*n, Instant::now()));
                h.problem = None;
            }
            News::Deleted(n) => h.deleted = Some((*n, Instant::now())),
            News::Problem(p) => h.problem = Some(p.clone()),
        }
    }
    if let News::Problem(p) = &news {
        say(p);
    }
    look_again();
    if news == News::Away {
        let (folders, id) = (app.folders.clone(), id.to_string());
        std::thread::spawn(move || {
            if folders.mount(&id).is_some_and(|m| !m.is_busy()) {
                folders.close(&id, true);
            }
        });
    }
}

/// The same about the window with its screen.
fn told_of_screen(id: &str, news: screen::News) {
    let Some(app) = APP.get() else { return };
    match news {
        screen::News::Changed => {}
        screen::News::Problem(p) => {
            lock(&app.happened).entry(id.to_string()).or_default().screen = Some((p.clone(), Instant::now()));
            say(&p);
        }
        screen::News::Done(how) => notice(how, false),
    }
    look_again();
}

/// A notice from the icon, for what went wrong.
fn say(text: &str) {
    notice(text.into(), true);
}

fn notice(text: String, wrong: bool) {
    let Some(app) = APP.get() else { return };
    lock(&app.say).push((text, wrong));
    // SAFETY: as above.
    unsafe { PostMessageW(app.window as HWND, SAY, 0, 0) };
}

// ── what is so now ───────────────────────────────────────────────────────────

impl Pace {
    /// How long it still takes, and how many bytes a second it makes, by how
    /// fast it went these last seconds.
    fn go(&mut self, lot: &Lot) -> u64 {
        let now = Instant::now();
        if self.seen.back().is_some_and(|(_, b)| *b > lot.bytes_done) {
            self.seen.clear(); // another file, or another copy
        }
        self.since.get_or_insert(now);
        if self.seen.back().is_none_or(|(t, _)| now - *t > Duration::from_millis(400)) {
            self.seen.push_back((now, lot.bytes_done));
        }
        while self.seen.len() > 2 && self.seen.front().is_some_and(|(t, _)| now - *t > Duration::from_secs(8)) {
            self.seen.pop_front();
        }
        self.left = None;
        let Some((since, then)) = self.seen.front() else { return 0 };
        let took = (now - *since).as_secs_f64();
        let went = lot.bytes_done.saturating_sub(*then) as f64;
        // The first moment says little, and a copy that stands still says nothing.
        if took < 1.5 || went <= 0.0 {
            return 0;
        }
        self.left = Some(lot.bytes.saturating_sub(lot.bytes_done) as f64 * took / went);
        (went / took) as u64
    }
}

fn copy_of(lot: &Lot, way: Way, pace: &mut Pace) -> Option<Copy> {
    if lot.files_left == 0 {
        *pace = Pace::default();
        return None;
    }
    let speed = pace.go(lot);
    let what = match lot.files {
        1 => lot.name.clone(),
        // Nobody here knows of how many the program that copies has them.
        n if way == Way::From => format!("{n} files"),
        n => format!("{} of {n} files", (n - lot.files_left + 1).min(n)),
    };
    Some(Copy { way, what, bytes_done: lot.bytes_done, bytes: lot.bytes, speed, left: pace.left.map(sheet::left).unwrap_or_default() })
}

/// The panel and the menu as they are now.
fn view(app: &App) -> View {
    let mut happened = lock(&app.happened);
    let mut cards: Vec<Card> = Vec::new();
    let mut known = app.phones.list();
    // One that went while files for it are still here is no longer in adb's list.
    for m in app.folders.open_ones() {
        if !known.iter().any(|k| k.id == m.id) {
            known.push(Known::away(&m.id, &m.name));
        }
    }
    for k in known {
        let h = happened.entry(k.id.clone()).or_default();
        let standing = app.folders.standing(&k.id);
        let copying = if let Standing::Open(c) = &standing { Some(c.clone()) } else { None };
        let state = match (&standing, k.state) {
            (Standing::Opening, _) => sheet::State::Opening,
            (Standing::Closing, _) => sheet::State::Closing,
            (_, crate::adb::State::Unauthorized) => sheet::State::Asking,
            (_, crate::adb::State::Away) => sheet::State::Away,
            _ => sheet::State::Ready,
        };
        let [to, from] = &mut h.pace;
        let lots = copying.as_ref().map(|c| (c.to_phone.clone(), c.from_phone.clone())).unwrap_or_default();
        let copies: Vec<Copy> = [copy_of(&lots.0, Way::To, to), copy_of(&lots.1, Way::From, from)].into_iter().flatten().collect();
        let failed = copying.as_ref().map_or(0, |c| c.failed);
        let fresh = |t: &Instant, secs| t.elapsed() < Duration::from_secs(secs);
        let note = if copies.iter().any(|c| c.way == Way::To) {
            None
        } else if let Some(p) = &h.problem {
            Some(Note::Problem(p.clone(), failed > 0 && state != sheet::State::Away))
        } else if let Some((p, _)) = h.screen.as_ref().filter(|(_, t)| fresh(t, 60)) {
            Some(Note::Problem(p.clone(), false))
        } else if let Some((n, _)) = h.deleted.filter(|(_, t)| fresh(t, 600)) {
            Some(Note::Deleted(n))
        } else {
            h.copied.filter(|(_, t)| fresh(t, 60)).map(|(n, _)| Note::Copied(n))
        };
        let open = matches!(standing, Standing::Open(_));
        let screen = app.screens.standing(&k.id);
        cards.push(Card { id: k.id, name: k.name, state, wifi: k.wifi, battery: k.battery, charging: k.charging, free: k.free, open, screen, copies, note });
    }
    let search = match app.phones.search() {
        Search::Off | Search::Looking => sheet::Search::Looking,
        Search::On => sheet::Search::None,
        Search::Failed(_) => sheet::Search::Failed,
    };
    View { cards, search, moves: Vec::new(), leaving: lock(&app.leaving).is_some() }
}

/// The icon's words and its bar.
fn show_icon(v: &View) {
    let copying: Vec<(&Card, &Copy)> = v.cards.iter().flat_map(|c| c.copies.iter().map(move |copy| (c, copy))).collect();
    let (mut words, done) = match copying[..] {
        [] => ("Open Android DeX".to_string(), None),
        [(c, copy)] => {
            let left = if copy.left.is_empty() { String::new() } else { format!(", {}", copy.left) };
            let to = if copy.way == Way::To { "to" } else { "from" };
            (format!("Copying {to} {}: {:.0}%{left}", c.name, copy.done() * 100.0), Some(copy.done()))
        }
        [..] => {
            let done = copying.iter().map(|(_, copy)| copy.done()).sum::<f32>() / copying.len() as f32;
            (format!("{} copies are running: {:.0}%", copying.len(), done * 100.0), Some(done))
        }
    };
    if v.leaving {
        words.push_str(", then it quits");
    }
    ICON.with(|i| {
        if let Ok(mut i) = i.try_borrow_mut() {
            if let Some(i) = i.as_mut() {
                i.show(&words, done);
            }
        }
    });
}

impl Small {
    /// What the small card shows from now on; nothing is no card. `there`: it is
    /// on the screen now, and for how long its last words stay. `long`: which
    /// copies are worth one.
    fn next(&mut self, v: &View, there: Option<Duration>, long: impl Fn(&str, Way) -> bool, copied: impl Fn(&str) -> Option<(usize, Instant)>) -> Vec<Move> {
        let now = Instant::now();
        let moving: Vec<Move> = v
            .cards
            .iter()
            .flat_map(|c| c.copies.iter().map(|copy| Move { id: c.id.clone(), phone: c.name.clone(), copy: copy.clone(), over: false }))
            .collect();
        // Between two files of one copy it is quiet for a moment; after longer than that it is another copy.
        if self.moved.is_none_or(|t| now - t > Duration::from_secs(3)) {
            self.enough = false;
        }
        if !moving.is_empty() {
            self.moved = Some(now);
        }
        if self.enough || there.is_none() && !moving.iter().any(|m| long(&m.id, m.copy.way)) {
            self.moves.clear();
            return Vec::new();
        }
        let same = |a: &Move, b: &Move| a.id == b.id && a.copy.way == b.copy.way;
        for (m, t) in &mut self.moves {
            if moving.iter().any(|n| same(m, n)) || m.over {
                continue;
            }
            // Explorer is through with a file for the phone long before the phone
            // has it: this is where a person learns that it does.
            if let Some((n, when)) = copied(&m.id).filter(|_| m.copy.way == Way::To).filter(|(_, when)| when.elapsed() < Duration::from_secs(2)) {
                m.over = true;
                m.copy.bytes_done = m.copy.bytes;
                m.copy.left.clear();
                if n > 1 {
                    m.copy.what = format!("{n} files");
                }
                *t = when;
            }
        }
        // One that came says so for a moment. After one from the phone the next may be about to begin.
        let stays = |m: &Move| if m.over { there.unwrap_or_default() } else { Duration::from_millis(900) };
        self.moves.retain(|(m, t)| moving.iter().any(|n| same(m, n)) || t.elapsed() < stays(m));
        for m in moving {
            match self.moves.iter_mut().find(|(o, _)| same(o, &m)) {
                Some(old) => *old = (m, now),
                None => self.moves.push((m, now)),
            }
        }
        self.moves.iter().map(|(m, _)| m.clone()).collect()
    }
}

/// The small card comes, follows, and goes. Answers whether it is there.
fn show_small(app: &App, v: &View) -> bool {
    // Not from under the mouse, at least not soon.
    let there = panel::is_card().then(|| Duration::from_secs(if panel::is_under_mouse() { 12 } else { 3 }));
    let happened = lock(&app.happened);
    let long = |id: &str, way: Way| {
        let Some(p) = happened.get(id).map(|h| &h.pace[way as usize]) else { return false };
        // What comes from the phone has taken its time already when it is told of (files.rs).
        let since = way == Way::From || p.since.is_some_and(|t| t.elapsed() > Duration::from_secs(1));
        since && p.left.is_none_or(|s| s > 1.5)
    };
    let copied = |id: &str| happened.get(id).and_then(|h| h.copied);
    let moves = SMALL.with(|s| s.borrow_mut().next(v, there, long, copied));
    drop(happened);
    if moves.is_empty() {
        panel::close();
        return false;
    }
    if there.is_none() && is_busy_screen() {
        return false;
    }
    let view = View { moves, ..v.clone() };
    if there.is_some() {
        panel::update(view);
    } else {
        panel::open(panel::corner(), view, false, press);
    }
    true
}

/// A film, a game or a talk fills the screen: nothing comes up over that.
fn is_busy_screen() -> bool {
    let mut how = 0;
    // SAFETY: a number for a number.
    let ok = unsafe { SHQueryUserNotificationState(&mut how) } == 0;
    ok && matches!(how, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

/// The panel, the small card and the icon follow what is so. Again in a moment while something moves.
fn follow(window: HWND) {
    let Some(app) = APP.get() else { return };
    let v = view(app);
    show_icon(&v);
    clip::listen(window, !app.folders.open_ones().is_empty());
    let moves = v.cards.iter().any(|c| !c.copies.is_empty());
    let open = panel::is_open();
    let small = if open {
        // What is copied now has been seen: the small card does not come when the panel goes.
        SMALL.with(|s| s.borrow_mut().enough |= moves);
        panel::update(v);
        false
    } else {
        show_small(app, &v)
    };
    let leaving = leave_when_quiet(app);
    let again = if small { 100 } else if open { 250 } else { 500 };
    // SAFETY: a timer of our own window, one however often it is set.
    unsafe {
        if moves || open || small || leaving {
            SetTimer(window, TICK, again, None);
        } else {
            KillTimer(window, TICK);
        }
    }
    // Nobody looks or waits, and no folder and no window needs them: no longer told of phones, which leaves nothing running at all.
    if !open && !app.folders.in_use() && !app.screens.in_use() && app.waiting.load(Ordering::Acquire) == 0 {
        app.phones.stop();
    }
}

// ── what a person does ───────────────────────────────────────────────────────

fn open_panel(keys: bool) {
    let Some(app) = APP.get() else { return };
    if panel::is_open() {
        return panel::close();
    }
    app.phones.start();
    app.phones.refresh();
    app.screens.looked_at();
    let at = ICON.with(|i| i.borrow().as_ref().map(Icon::place));
    let Some(at) = at else { return };
    panel::open(at, view(app), keys, press);
    follow(app.window as HWND);
}

fn open_menu(at: POINT) {
    let Some(app) = APP.get() else { return };
    panel::close();
    app.phones.start();
    // The list is there within a few milliseconds when adb runs already. A menu cannot fill itself later.
    let t = Instant::now();
    while app.phones.search() == Search::Looking && t.elapsed() < Duration::from_millis(250) {
        std::thread::sleep(Duration::from_millis(15));
    }
    app.screens.looked_at();
    let stay = stays();
    match menu::show(app.window as HWND, at, &view(app), stay) {
        Some(Choice::Do(d)) => press(d),
        Some(Choice::Stay(s)) => set_stays(s),
        None => {}
    }
    follow(app.window as HWND);
}

/// Something in the panel or the menu was chosen.
fn press(what: Do) {
    let Some(app) = APP.get() else { return };
    let folders = app.folders.clone();
    let forget = |id: &str, f: fn(&mut Happened)| {
        if let Some(h) = lock(&app.happened).get_mut(id) {
            f(h);
        }
    };
    match what {
        Do::Files(id) => {
            panel::close();
            forget(&id, |h| h.copied = None);
            obey(Verb::Files(id));
        }
        // The panel stays and says "Opening…", until the window comes to the front and closes it.
        Do::Screen(id) => {
            forget(&id, |h| h.screen = None);
            obey(Verb::Screen(id));
        }
        Do::Eject(id) => obey(Verb::Close(id)),
        Do::Stop(id, way) => {
            // What it stopped needs no card that says so.
            SMALL.with(|s| s.borrow_mut().enough = true);
            std::thread::spawn(move || {
                let Some(m) = folders.mount(&id) else { return };
                match way {
                    Way::To => m.cancel(),
                    Way::From => m.cancel_coming(),
                }
            });
        }
        Do::Hide => {
            SMALL.with(|s| s.borrow_mut().enough = true);
            panel::close();
        }
        Do::More => {
            panel::close();
            open_panel(false);
        }
        Do::Undo(id) => {
            forget(&id, |h| h.deleted = None);
            obey(Verb::Undo(id));
        }
        Do::Again(id) => {
            forget(&id, |h| h.problem = None);
            std::thread::spawn(move || folders.mount(&id).map(|m| m.try_again()));
        }
        Do::Search => {
            app.phones.stop();
            app.phones.start();
        }
        Do::App => {
            panel::close();
            open_app(app);
        }
        Do::Quit => {
            panel::close();
            quit(app);
        }
    }
    look_again();
}

/// The app's window. It is started once more: the one that runs hears of that and shows itself.
fn open_app(app: &App) {
    let named = lock(&app.app).clone();
    let Some(exe) = named.or_else(find_app) else {
        return say("The app was not found. It may have been moved: start it once from its new place.");
    };
    match std::process::Command::new(&exe).current_dir(exe.parent().unwrap_or(&exe)).spawn() {
        // SAFETY: a number. Its window may come to the front, as this click asked for it.
        Ok(p) => drop(unsafe { AllowSetForegroundWindow(p.id()) }),
        Err(e) => {
            log!("tray: the app did not start: {e}");
            say("The app did not start.");
        }
    }
}

/// The app is two folders above this program, where it keeps what it brings
/// along (`resources\bin`): installed and portable have the same shape.
fn find_app() -> Option<PathBuf> {
    beside().ancestors().skip(1).take(3).map(|d| d.join("open-android-dex-tauri.exe")).find(|p| p.is_file())
}

/// "Quit" is for all of Open Android DeX. With the app running it is the app's
/// to do: it asks when something is open (quit.rs there), and tells this one to
/// go once it really ends. So a "Cancel" there leaves everything as it was, the
/// phones' folders too.
fn quit(app: &App) {
    // Told before, and files are on their way: "Quit now".
    let waits = lock(&app.leaving).is_some();
    if waits {
        return obey(Verb::End);
    }
    // SAFETY: two texts that end with a 0. This is what the app finds itself by
    // when it is started twice (tauri-plugin-single-instance). One that hangs
    // answers nothing within the time, and is not waited for.
    let runs = unsafe {
        let w = FindWindowW(wide(format!("{APP_ID}-sic")).as_ptr(), wide(format!("{APP_ID}-siw")).as_ptr());
        let mut said = 0usize;
        !w.is_null() && SendMessageTimeoutW(w, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 1500, &mut said) != 0
    };
    if runs {
        let named = lock(&app.app).clone();
        if let Some(exe) = named.or_else(find_app) {
            match std::process::Command::new(&exe).arg("--quit").current_dir(exe.parent().unwrap_or(&exe)).spawn() {
                Ok(p) => {
                    // SAFETY: a number. It may have to ask, and then its window comes to the front.
                    unsafe { AllowSetForegroundWindow(p.id()) };
                    return;
                }
                Err(e) => log!("tray: the app was not told to quit: {e}"),
            }
        }
    }
    obey(Verb::Quit);
}

/// Told to quit, it goes once nothing has been on its way for a moment: the
/// next file of a copy takes that long to begin. Answers whether it still waits.
fn leave_when_quiet(app: &App) -> bool {
    let mut leaving = lock(&app.leaving);
    let Some(quiet) = leaving.as_mut() else { return false };
    if app.folders.open_ones().iter().any(|m| m.is_moving()) {
        *quiet = Instant::now();
    } else if quiet.elapsed() > Duration::from_millis(1500) {
        obey(Verb::End);
    }
    true
}

/// Does something with a phone, by its own number or by adb's. Right after this
/// program was started none is known yet: they are a moment later, and one over
/// Wi-Fi a few seconds later.
fn with_phone(app: &'static App, id: String, ready: fn(&Known) -> bool, then: impl FnOnce(Known) + Send + 'static) {
    // Phones are looked for as long as somebody waits here, or `follow` would put an end to it.
    app.waiting.fetch_add(1, Ordering::AcqRel);
    app.phones.start();
    std::thread::spawn(move || {
        let mut found = None;
        for i in 0..200 {
            found = app.phones.find(&id).filter(ready);
            if found.is_some() {
                break;
            }
            if i == 20 {
                app.phones.call_back(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        match found {
            Some(k) => then(k),
            None => {
                log!("tray: no such phone");
                say("The phone is not connected.");
            }
        }
        // What was opened needs them from here on, if anything was.
        app.waiting.fetch_sub(1, Ordering::AcqRel);
        look_again();
    });
}

fn obey(verb: Verb) {
    let Some(app) = APP.get() else { return };
    let folders = app.folders.clone();
    if matches!(verb, Verb::Stay | Verb::Files(_) | Verb::Folder(_) | Verb::Screen(_)) {
        // Wanted again.
        *lock(&app.leaving) = None;
    }
    match verb {
        Verb::Stay => {
            icon::beside_the_clock();
            notice(STAYS.into(), false);
        }
        Verb::Renew => icon::beside_the_clock(),
        Verb::Panel => open_panel(false),
        Verb::Files(ref id) | Verb::Folder(ref id) => {
            let (id, window) = (id.clone(), matches!(verb, Verb::Files(_)));
            // Its own number, not only adb's: the folder goes by it.
            with_phone(app, id, |k| k.total > 0, move |k| {
                if let Err(e) = folders.show(&k, window) {
                    say(&e);
                }
            });
        }
        Verb::Screen(id) => {
            let (screens, room) = (app.screens.clone(), child::room());
            with_phone(app, id, |k| k.state == crate::adb::State::Ready, move |k| screens.show(&k.id, &k.name, room));
        }
        Verb::Hush(phone) => app.screens.hush(&phone),
        Verb::Unhush(phone) => app.screens.unhush(&phone),
        Verb::Close(id) => {
            std::thread::spawn(move || {
                folders.close(&id, false);
                look_again();
            });
        }
        Verb::Undo(id) => {
            std::thread::spawn(move || folders.mount(&id).map(|m| m.undo()));
        }
        Verb::Cancel(id) => {
            std::thread::spawn(move || {
                folders.mount(&id).map(|m| {
                    m.cancel_coming();
                    m.cancel();
                })
            });
        }
        // Files on their way: it goes when they are there (`leave_when_quiet`).
        Verb::Quit if app.folders.open_ones().iter().any(|m| m.is_moving() || m.is_looking()) => {
            let what: Vec<String> = app.folders.open_ones().iter().map(|m| m.what_moves()).collect();
            log!("tray: told to quit, and files are on their way ({})", what.join("; "));
            let first = lock(&app.leaving).replace(Instant::now()).is_none();
            if first && app.folders.open_ones().iter().any(|m| m.is_moving()) {
                say("Files are still being copied. Open Android DeX quits when they are done.");
            }
            look_again();
        }
        // SAFETY: a message to our own window's thread.
        Verb::Quit | Verb::End => unsafe {
            PostMessageW(app.window as HWND, WM_CLOSE, 0, 0);
        },
    }
}

/// Gives back what opening something took, once it is quiet.
fn rest_soon(window: HWND) {
    // SAFETY: a timer of our own window.
    unsafe { SetTimer(window, REST, 3000, None) };
}

unsafe extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static BAR: OnceLock<u32> = OnceLock::new();
    match message {
        WM_COPYDATA => {
            let d = &*(l as *const COPYDATASTRUCT);
            if d.dwData == 1 && d.cbData < 8192 && !d.lpData.is_null() {
                let b = std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize);
                let args: Vec<String> = String::from_utf8_lossy(b).split('\n').map(String::from).collect();
                if let (Some(exe), Some(app)) = (app_of(&args), APP.get()) {
                    *lock(&app.app) = Some(exe);
                }
                obey(Verb::parse(&args));
            }
            1
        }
        icon::NEWS => {
            match l as u32 & 0xFFFF {
                NIN_SELECT if !panel::just_closed_by_icon() => open_panel(false),
                NIN_KEYSELECT => open_panel(true),
                WM_CONTEXTMENU => open_menu(POINT { x: (w & 0xFFFF) as i16 as i32, y: (w >> 16 & 0xFFFF) as i16 as i32 }),
                _ => {}
            }
            0
        }
        CHANGED => {
            if let Some(app) = APP.get() {
                app.posted.store(false, Ordering::Release);
            }
            follow(hwnd);
            rest_soon(hwnd);
            0
        }
        SAY => {
            let all = APP.get().map(|a| std::mem::take(&mut *lock(&a.say))).unwrap_or_default();
            for (text, wrong) in all {
                // What went wrong the panel says already, right where it is about.
                if !wrong || !panel::is_open() {
                    ICON.with(|i| i.borrow().as_ref().map(|i| i.say(&text, wrong)));
                }
            }
            0
        }
        WM_CLIPBOARDUPDATE => {
            clip::changed();
            0
        }
        WM_TIMER if w == TICK => {
            follow(hwnd);
            0
        }
        WM_TIMER if w == REST => {
            KillTimer(hwnd, REST);
            if !panel::is_open() && !panel::is_card() {
                SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            }
            0
        }
        WM_SETTINGCHANGE | WM_DPICHANGED | WM_DISPLAYCHANGE => {
            panel::close();
            ICON.with(|i| i.try_borrow_mut().ok().and_then(|mut i| i.as_mut().map(Icon::renew)));
            0
        }
        // The person signs out or the computer is switched off: the folders go, properly.
        WM_CLOSE | WM_ENDSESSION if message == WM_CLOSE || w != 0 => {
            PostQuitMessage(0);
            0
        }
        m => {
            // The taskbar was started anew and has forgotten everyone.
            if m == *BAR.get_or_init(|| RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())) {
                ICON.with(|i| i.try_borrow_mut().ok().and_then(|mut i| i.as_mut().map(Icon::add)));
            }
            DefWindowProcW(hwnd, message, w, l)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(files: usize, left: usize, done: u64, bytes: u64) -> Lot {
        Lot { files, files_left: left, bytes_done: done, bytes, name: "film.mp4".into() }
    }

    fn pace(seen: Vec<(Instant, u64)>) -> Pace {
        Pace { seen: seen.into(), ..Default::default() }
    }

    #[test]
    fn the_one_started_last_stays_and_none_starts_that_nobody_asked_for() {
        let screen = Verb::Screen("1".into());
        let hush = Verb::Hush("1".into());
        // None runs.
        assert_eq!([&Verb::Stay, &screen, &Verb::Panel].map(|v| start(v, None)), [Start::Stays; 3]);
        assert_eq!([&Verb::Quit, &Verb::End, &hush, &Verb::Renew].map(|v| start(v, None)), [Start::Ends; 4]);
        // This very program.
        assert_eq!([&Verb::Stay, &screen, &Verb::Quit, &Verb::End, &hush].map(|v| start(v, Some(true))), [Start::Tells; 5]);
        assert_eq!(start(&Verb::Renew, Some(true)), Start::Ends);
        // Another copy's. What it copies is given up for something that was asked for here, and not for an app that starts.
        assert_eq!([&Verb::Stay, &screen, &Verb::Panel].map(|v| start(v, Some(false))), [Start::Takes; 3]);
        assert_eq!([&Verb::Quit, &Verb::End, &hush].map(|v| start(v, Some(false))), [Start::Tells; 3]);
        assert_eq!(start(&Verb::Renew, Some(false)), Start::Asks);
    }

    #[test]
    fn a_copy_in_words() {
        let mut p = Pace::default();
        assert_eq!(copy_of(&lot(0, 0, 0, 0), Way::To, &mut p), None);
        let c = copy_of(&lot(1, 1, 100 << 20, 400 << 20), Way::To, &mut p).unwrap();
        assert_eq!(c, Copy { way: Way::To, what: "film.mp4".into(), bytes_done: 100 << 20, bytes: 400 << 20, speed: 0, left: "".into() });
        assert_eq!(copy_of(&lot(12, 10, 50, 100), Way::To, &mut p).unwrap().what, "3 of 12 files");
        assert_eq!(copy_of(&lot(2, 2, 50, 100), Way::From, &mut p).unwrap().what, "2 files");
        // 10 MB in the last 5 seconds, 100 MB to go.
        let ago = Instant::now() - Duration::from_secs(5);
        let c = copy_of(&lot(1, 1, 10 << 20, 110 << 20), Way::To, &mut pace(vec![(ago, 0)])).unwrap();
        assert_eq!((c.left.as_str(), sheet::size(c.speed).as_str()), ("about 50 s left", "2.0 MB"));
        // It stands still: nothing is said rather than something wrong.
        let c = copy_of(&lot(1, 1, 10 << 20, 110 << 20), Way::To, &mut pace(vec![(ago, 10 << 20)])).unwrap();
        assert_eq!((c.left.as_str(), c.speed), ("", 0));
        // A new copy forgets the pace of the one before.
        assert_eq!(copy_of(&lot(1, 1, 1 << 20, 110 << 20), Way::To, &mut pace(vec![(ago, 90 << 20)])).unwrap().left, "");
    }

    /// A phone's card with these on their way.
    fn moving(ways: &[Way]) -> View {
        let copies = ways.iter().map(|w| copy_of(&lot(1, 1, 1 << 20, 400 << 20), *w, &mut Pace::default()).unwrap()).collect();
        let card = Card {
            id: "1".into(),
            name: "Galaxy A13".into(),
            state: sheet::State::Ready,
            wifi: false,
            battery: None,
            charging: false,
            free: 0,
            open: true,
            screen: screen::Standing::Closed,
            copies,
            note: None,
        };
        View { cards: vec![card], search: sheet::Search::None, moves: vec![], leaving: false }
    }

    #[test]
    fn the_small_card_comes_for_what_takes_a_while() {
        let (yes, no, none) = (|_: &str, _| true, |_: &str, _| false, |_: &str| None);
        let there = Some(Duration::from_secs(3));
        let mut s = Small::default();
        assert!(s.next(&moving(&[Way::To]), None, no, none).is_empty(), "soon done");
        assert_eq!(s.next(&moving(&[Way::To]), None, yes, none).len(), 1);
        // Once it is there it shows all that moves, and stays for the end of it.
        assert_eq!(s.next(&moving(&[Way::To, Way::From]), there, no, none).len(), 2);
        // From the phone: the next file may be about to begin.
        let left = s.next(&moving(&[Way::To]), there, no, none);
        assert_eq!(left.iter().map(|m| (m.copy.way, m.over)).collect::<Vec<_>>(), [(Way::To, false), (Way::From, false)]);
        for (_, t) in &mut s.moves {
            *t -= Duration::from_secs(1);
        }
        assert_eq!(s.next(&moving(&[Way::To]), there, no, none).len(), 1, "and then it is over");
        // To the phone: it says that it is there.
        let end = s.next(&moving(&[]), there, no, |_| Some((12, Instant::now())));
        assert!(end.len() == 1 && end[0].over && end[0].copy.what == "12 files" && end[0].copy.done() == 1.0);
        s.moves[0].1 -= Duration::from_secs(4);
        assert!(s.next(&moving(&[]), there, no, |_| Some((12, Instant::now() - Duration::from_secs(4)))).is_empty());
    }

    #[test]
    fn sent_away_it_does_not_come_again_for_the_same_copy() {
        let (yes, none) = (|_: &str, _| true, |_: &str| None);
        let mut s = Small::default();
        assert_eq!(s.next(&moving(&[Way::From]), None, yes, none).len(), 1);
        s.enough = true;
        assert!(s.next(&moving(&[Way::From]), None, yes, none).is_empty());
        // The next file of it, half a second later.
        assert!(s.next(&moving(&[]), None, yes, none).is_empty());
        assert!(s.next(&moving(&[Way::From]), None, yes, none).is_empty());
        // Another one, a while after: nobody has looked here in between.
        s.moved = Some(Instant::now() - Duration::from_secs(5));
        assert_eq!(s.next(&moving(&[Way::From]), None, yes, none).len(), 1);
    }

    #[test]
    fn what_it_is_told() {
        let v = |a: &[&str]| Verb::parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(v(&[]), Verb::Stay);
        assert_eq!(v(&["--app", "C:\\x.exe", "--stay"]), Verb::Stay);
        assert_eq!(v(&["--app", "C:\\x.exe", "--files", "R5"]), Verb::Files("R5".into()));
        assert_eq!(v(&["--app", "C:\\x.exe", "--hush", "R5"]), Verb::Hush("R5".into()));
        assert_eq!(v(&["--app", "C:\\x.exe", "--unhush", "R5"]), Verb::Unhush("R5".into()));
        assert_eq!(v(&["--quit"]), Verb::Quit);
        assert_eq!(v(&["--end"]), Verb::End);
        assert_eq!(v(&["--files"]), Verb::Files("".into()));
        assert_eq!(v(&["--app", "C:\\x.exe", "--screen", "R5"]), Verb::Screen("R5".into()));
    }
}
