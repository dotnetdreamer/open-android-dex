//! Closing the main window quits the app, and everything it has open goes
//! with it: every phone's desktop, every phone app's window here, every Linux
//! desktop. Its close button is one click, beside Minimize, and a person who
//! hit it by accident with a desktop and two apps open lost all three at once
//! (2026-10-31). So with something open the close waits for a word first: the
//! window asks (ClosePrompt.tsx), and the app quits only if told to.
//!
//! The question is the page's to draw, but this side holds the close. A page
//! that cannot answer, its webview hung, must not leave a window that will
//! never close: a question the page has not said it is showing within
//! [`SEEN_WITHIN`] is taken as unasked, and the app quits as it always did.
//! Every close asked for while the question is up asks again, so a page that
//! hangs after showing it still lets the next press of ✕ through.
//!
//! What is open is read off the main thread: the session map is held across
//! slow work elsewhere, and the main thread is the window's.
//!
//! All of that is for a close that ends the app. Where the icon by the clock
//! stays (tray.rs), a close loses nothing and asks nothing: with nothing open
//! the app ends and the icon is what is left, and with something open only the
//! window goes, and the app when that has ended too. Which of the two a close
//! is, the first one asks ([`Question::first`]).

use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::tray::{self, OnClose};

/// The window whose close is the app's.
const MAIN: &str = "main";

/// The event that puts the question up, with what would end.
const ASKED: &str = "app:close-asked";

/// How long the page has to say the question is up before the app quits
/// anyway. A webview answers an event in milliseconds; one that has not in
/// this long is not going to.
const SEEN_WITHIN: Duration = Duration::from_secs(3);

/// With its window gone and the icon there, the app ends once nothing has been
/// open for this long. A desktop that moves to Wi-Fi or starts again is not
/// open for some seconds, and one that was closed is still being taken off its
/// phone for as many. Nobody sees this wait.
const QUIET_FOR: Duration = Duration::from_secs(45);

/// How long the end waits for "Turn on text messages" to reach the phone. Until
/// it has, the phone has nothing to go on with by itself, and a close in that
/// time would leave it half done without a word. Not for ever: the phone may
/// have asked its owner something, and nobody is there.
const LET_THROUGH: Duration = Duration::from_secs(60);

/// What quitting now would end.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// Phones whose desktop is up or coming up, by adb serial: the page knows their names.
    pub desktops: Vec<String>,
    /// Phone apps in windows of their own here, by name.
    pub apps: Vec<String>,
    /// Linux desktops in windows of their own.
    pub linux_desktops: usize,
    /// The Internet tab's sharing, while one is on or on its way: its way,
    /// whose network, the phone's name and what the sharing is doing now. The
    /// page makes the question's words of it (model.ts, `closeRow`), so the
    /// question says which way this computer's apps go no more than the tab
    /// does: not "the internet through" the phone while another program's
    /// proxy carries the apps or the phone is away.
    pub internet: Option<crate::tether::Sharing>,
}

impl Open {
    fn is_empty(&self) -> bool {
        self.desktops.is_empty() && self.apps.is_empty() && self.linux_desktops == 0 && self.internet.is_none()
    }

    /// For the log.
    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.desktops.is_empty() {
            parts.push(format!("DeX on {}", self.desktops.join(", ")));
        }
        if !self.apps.is_empty() {
            parts.push(format!("{} app window(s): {}", self.apps.len(), self.apps.join(", ")));
        }
        if self.linux_desktops > 0 {
            parts.push(format!("{} Linux desktop(s)", self.linux_desktops));
        }
        if let Some(sharing) = &self.internet {
            parts.push(sharing.describe());
        }
        parts.join("; ")
    }
}

/// What the window asks before a close.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Question<'a> {
    #[serde(flatten)]
    open: &'a Open,
    /// Nobody has said yet whether the icon by the clock is to stay: that is the question then.
    first: bool,
}

/// Where the question stands.
#[derive(Debug, Default)]
struct Ask {
    /// Which asking this is, so a wait only acts on its own.
    round: u64,
    /// Asked, and not answered yet.
    open: bool,
    /// The page has said the question is up.
    seen: bool,
    /// Quitting: nothing holds a close any more.
    quitting: bool,
}

impl Ask {
    /// Asked (again): this asking's round, unseen until the page says.
    fn begin(&mut self) -> u64 {
        self.round += 1;
        self.open = true;
        self.seen = false;
        self.round
    }

    fn seen(&mut self) {
        if self.open {
            self.seen = true;
        }
    }

    /// Answered, either way: no wait left running acts.
    fn answered(&mut self) {
        self.open = false;
        self.seen = false;
        self.round += 1;
    }

    /// `round` is still the asking, and the page never said it was showing it.
    fn unseen(&self, round: u64) -> bool {
        self.open && !self.seen && self.round == round
    }
}

static ASK: Mutex<Ask> = Mutex::new(Ask { round: 0, open: false, seen: false, quitting: false });

fn ask() -> std::sync::MutexGuard<'static, Ask> {
    ASK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A window was asked to close. The main window's close is held, and what is
/// open decides it: nothing, and the app quits as before; something, and the
/// window asks.
pub fn close_requested(window: &tauri::Window, api: &tauri::CloseRequestApi) {
    if window.label() != MAIN || ask().quitting {
        return;
    }
    api.prevent_close();
    let app = window.app_handle().clone();
    thread::spawn(move || ask_or_quit(&app));
}

fn ask_or_quit(app: &AppHandle) {
    let how = tray::on_close(app);
    if how == OnClose::Tray {
        match tray::stay(app) {
            Ok(()) => return step_aside(app),
            // Then as if there were no such program: a close that does nothing would be worse.
            Err(e) => log::warn!("close: the icon by the clock is not there: {e}"),
        }
    }
    let open = open_now(app);
    let first = how == OnClose::Ask;
    if open.is_empty() && !first {
        log::info!("close: nothing open to lose; quitting");
        quit_all(app);
        return;
    }
    ask_the_window(app, &open, first);
}

/// "Quit" in the icon's menu is for this app too. The icon stays until it is
/// told to go, so that a "Cancel" here leaves both as they are.
pub fn asked_by_the_tray(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let open = open_now(&app);
        if open.is_empty() {
            log::info!("close: quit from the icon by the clock");
            quit_all(&app);
        } else {
            ask_the_window(&app, &open, false);
        }
    });
}

/// The icon is there, so this window can go: the app with it, or, with
/// something still open, once that has ended.
fn step_aside(app: &AppHandle) {
    let open = open_now(app);
    if open.is_empty() && !at_work() {
        log::info!("close: the icon by the clock stays; quitting");
        return quit(app);
    }
    log::info!("close: the window goes, and what is open stays ({})", if open.is_empty() { "files on their way".into() } else { open.describe() });
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
    }
    let mut quiet = Instant::now();
    loop {
        thread::sleep(Duration::from_secs(2));
        // Wanted again: from the icon's menu, or this app was started once more.
        if ask().quitting || app.get_webview_window(MAIN).is_none_or(|w| w.is_visible().unwrap_or(true)) {
            return;
        }
        if !open_now(app).is_empty() || at_work() {
            quiet = Instant::now();
        } else if quiet.elapsed() > QUIET_FOR {
            log::info!("close: nothing is open any more; quitting");
            return quit(app);
        }
    }
}

/// What this app does without a window of its own for it, and would cut short
/// by ending: files on their way from a phone, a phone app's window about to
/// open from the taskbar, or our app on its way to a phone for the texts in its
/// Linux. No question names these, as none did before.
fn at_work() -> bool {
    crate::send::busy() || crate::phonelink::busy() || !crate::apps::pin::pending_now().is_empty()
}

fn ask_the_window(app: &AppHandle, open: &Open, first: bool) {
    let round = ask().begin();
    // In front, wherever it was: minimized, hidden behind a phone app's
    // window, or closed from the taskbar without being looked at.
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    log::info!("close: asking {} ({})", if first { "for the first time" } else { "first" }, open.describe());
    if let Err(e) = app.emit_to(MAIN, ASKED, &Question { open, first }) {
        log::warn!("close: could not ask the window ({e}); quitting");
        quit_all(app);
        return;
    }
    thread::sleep(SEEN_WITHIN);
    if ask().unseen(round) {
        log::warn!("close: the window did not show the question in {}s; quitting anyway", SEEN_WITHIN.as_secs());
        quit_all(app);
    }
}

/// Everything that quitting now would end.
fn open_now(app: &AppHandle) -> Open {
    let (desktops, mut apps) = crate::scrcpy::running(app);
    apps.extend(crate::apps::app_windows().into_iter().map(|w| w.label));
    // A postmarketOS phone's desktop (pmos.rs) is a Linux desktop too.
    let linux_desktops = app
        .webview_windows()
        .keys()
        .filter(|label| label.starts_with("desktop-") || label.starts_with("pmos-"))
        .count();
    Open { desktops, apps, linux_desktops, internet: crate::tether::sharing() }
}

/// A close that leaves nothing behind: the icon by the clock goes too, if one
/// was there for a phone's files.
fn quit_all(app: &AppHandle) {
    if crate::phonelink::busy() {
        log::info!("close: the window goes, and the app once the phone has been told about its texts");
        let window = app.get_webview_window(MAIN);
        if let Some(w) = &window {
            let _ = w.hide();
        }
        // Wanted again: this app was started once more, or something else ends it already.
        let wanted = || ask().quitting || window.as_ref().is_some_and(|w| w.is_visible().unwrap_or(false));
        if !let_through(LET_THROUGH, crate::phonelink::busy, wanted) {
            return;
        }
    }
    tray::leave(app);
    quit(app);
}

/// Wait while it is `busy`, for so long at the most. False: it is `wanted` again.
fn let_through(longest: Duration, busy: impl Fn() -> bool, wanted: impl Fn() -> bool) -> bool {
    let end = Instant::now() + longest;
    while busy() && Instant::now() < end {
        // First of all, for a window takes a moment to be gone.
        thread::sleep(longest / 120);
        if wanted() {
            return false;
        }
    }
    true
}

/// Quit, with nothing holding the main window's close: also what a run a
/// pinned app started does once that app's window has gone (apps/pin.rs).
pub(crate) fn quit(app: &AppHandle) {
    ask().quitting = true;
    // Putting the phones back takes seconds, which nobody has to watch: a window
    // that stays after its X looks as if the click had been missed.
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
        // On Linux that goes out with the next turn of the app's loop, and after `exit` there is none.
        #[cfg(target_os = "linux")]
        thread::sleep(Duration::from_millis(100));
    }
    app.exit(0);
}

/// The end that is coming was decided here, and the icon has been told or is
/// meant to stay. Not so for ⌘Q, the Dock's Quit and the end of the session on
/// a Mac: they end the app without its window being closed.
#[cfg(target_os = "macos")]
pub fn decided() -> bool {
    ask().quitting
}

/// The page has the question up.
#[tauri::command]
pub fn app_close_seen() {
    ask().seen();
}

/// The person's answer: the window stays as it is ("keep"), everything ends
/// ("quit"), or the icon by the clock stays ("tray"). `first`: it was the
/// question which of the two a close is, and the answer holds from now on.
#[tauri::command]
pub async fn app_close_answer(app: AppHandle, answer: String, first: bool) -> Result<(), String> {
    ask().answered();
    match answer.as_str() {
        "quit" => {
            log::info!("close: quitting, as asked");
            if first {
                tray::set_on_close(&app, OnClose::Quit);
            }
            thread::spawn(move || quit_all(&app));
        }
        "tray" => {
            // Kept only once it has worked: else every close from now on would fail the same way.
            tray::stay(&app)?;
            tray::set_on_close(&app, OnClose::Tray);
            thread::spawn(move || step_aside(&app));
        }
        _ => log::info!("close: kept open, as asked"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tether::{Mode, Sharing, Whose};

    /// The Internet tab's sharing through the Galaxy A13, doing `state`.
    fn sharing(state: &'static str) -> Sharing {
        Sharing { mode: Mode::Phone, whose: Whose::Phone, phone_name: "Galaxy A13".into(), state }
    }

    #[test]
    fn nothing_open_is_nothing_to_ask_about() {
        assert!(Open::default().is_empty());
        assert!(!Open { desktops: vec!["R58T51N3G2X".into()], ..Default::default() }.is_empty());
        assert!(!Open { apps: vec!["Clock".into()], ..Default::default() }.is_empty());
        assert!(!Open { linux_desktops: 1, ..Default::default() }.is_empty());
        // A sharing is asked about whatever the sharing is doing: quitting ends the sharing either way.
        for state in ["starting", "on", "unused", "waiting"] {
            assert!(!Open { internet: Some(sharing(state)), ..Default::default() }.is_empty(), "{state}");
        }
    }

    #[test]
    fn the_log_says_what_would_end() {
        let open = Open {
            desktops: vec!["R58T51N3G2X".into()],
            apps: vec!["Clock".into(), "Samsung Internet".into()],
            linux_desktops: 1,
            internet: Some(sharing("on")),
        };
        assert_eq!(
            open.describe(),
            "DeX on R58T51N3G2X; 2 app window(s): Clock, Samsung Internet; 1 Linux desktop(s); the internet through Galaxy A13 (on)"
        );
        // What the sharing is doing is in the log too, and a network no phone was asked about is not called a phone's.
        assert_eq!(Open { internet: Some(sharing("unused")), ..Default::default() }.describe(), "the internet through Galaxy A13 (unused)");
        let over_wifi = Sharing { mode: Mode::Hotspot, whose: Whose::Unchecked, phone_name: "Galaxy A13".into(), state: "waiting" };
        assert_eq!(Open { internet: Some(over_wifi), ..Default::default() }.describe(), "the internet over the Wi-Fi network (waiting)");
    }

    /// What the page gets of the sharing, in the page's own spelling: the
    /// question's words are made there (model.ts, `closeRow`).
    #[test]
    fn the_page_is_told_the_sharings_way_and_what_the_sharing_is_doing() {
        let open = Open { internet: Some(sharing("unused")), ..Default::default() };
        assert_eq!(
            serde_json::to_value(&open).unwrap()["internet"],
            serde_json::json!({ "mode": "phone", "whose": "phone", "phoneName": "Galaxy A13", "state": "unused" })
        );
        assert_eq!(serde_json::to_value(Open::default()).unwrap()["internet"], serde_json::Value::Null);
        // And beside what is open, whether it is the first close.
        let asked = serde_json::to_value(Question { open: &open, first: true }).unwrap();
        assert_eq!((&asked["first"], &asked["linuxDesktops"], &asked["internet"]["mode"]), (&true.into(), &0.into(), &"phone".into()));
    }

    /// A click on its way to the phone holds the end for a while, and no longer.
    #[test]
    fn the_end_waits_for_the_phone_to_be_told() {
        use std::cell::Cell;
        let looks = Cell::new(0);
        let busy_for = |n: u32| {
            looks.set(0);
            let looks = &looks;
            move || {
                looks.set(looks.get() + 1);
                looks.get() <= n
            }
        };
        let long = Duration::from_millis(1200);
        assert!(let_through(long, busy_for(0), || false));
        assert_eq!(looks.get(), 1, "nothing going on is not waited for");
        assert!(let_through(long, busy_for(5), || false));
        assert_eq!(looks.get(), 6);
        // It never ends, as with a question on the phone that nobody answers.
        let begun = Instant::now();
        assert!(let_through(long, || true, || false));
        assert!(begun.elapsed() >= long);
        // The app was opened again meanwhile: it stays.
        assert!(!let_through(long, busy_for(5), || true));
    }

    /// A question the page never showed quits; one it showed waits for the answer.
    #[test]
    fn only_an_unseen_question_quits_by_itself() {
        let mut a = Ask::default();
        let r = a.begin();
        assert!(a.unseen(r));
        a.seen();
        assert!(!a.unseen(r));
        a.answered();
        assert!(!a.unseen(r));
    }

    /// A wait from an earlier asking never acts on a later one.
    #[test]
    fn an_old_wait_leaves_a_new_question_alone() {
        let mut a = Ask::default();
        let first = a.begin();
        a.seen();
        a.answered(); // kept open
        let second = a.begin(); // ✕ again, a moment later
        assert!(!a.unseen(first), "the first wait ends with its own question");
        assert!(a.unseen(second));
    }

    /// ✕ pressed again while the question is up asks again, so a page that
    /// hung after showing it is caught by the new wait.
    #[test]
    fn asking_again_needs_the_page_again() {
        let mut a = Ask::default();
        let first = a.begin();
        a.seen();
        let second = a.begin();
        assert!(!a.unseen(first));
        assert!(a.unseen(second), "a page that no longer answers lets the close through");
        a.seen();
        assert!(!a.unseen(second));
    }

    #[test]
    fn a_seen_with_nothing_asked_changes_nothing() {
        let mut a = Ask::default();
        a.seen();
        assert!(!a.seen);
    }
}
