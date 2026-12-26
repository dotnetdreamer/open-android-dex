//! The menu of the icon's right button: Windows' own, with everything the
//! panel can do, for those who know it is there. Each phone is one line with a
//! menu of its own, so its name stands there once and not in every line.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::look;
use super::sheet::{Card, Do, Note, Search, State, View, Way};
use super::wide;

/// What was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Do(Do),
    /// Whether this icon is here when the app's window is closed.
    Stay(bool),
}

/// One line of a menu.
enum Line {
    /// Drawn between two others.
    Between,
    /// Only says something, in grey.
    Says(String),
    /// Its words, what it does, and whether it has a tick.
    Does(&'static str, Choice, bool),
    /// A phone's name, and the menu that opens beside it.
    Phone(String, Vec<Line>),
}

/// The menu, top to bottom.
fn lines(view: &View, stays: bool) -> Vec<Line> {
    let mut out: Vec<Line> = view.cards.iter().map(phone).collect();
    if view.cards.is_empty() {
        let text = match view.search {
            Search::Looking => "Looking for phones…",
            Search::None => "No phone connected",
            Search::Failed => "Can't look for phones. Quit here and start again",
        };
        out.push(Line::Says(text.into()));
    }
    out.push(Line::Between);
    out.push(Line::Does("Open the app", Choice::Do(Do::App), false));
    out.push(Line::Does("Stay here when the app is closed", Choice::Stay(!stays), stays));
    out.push(Line::Between);
    out.push(Line::Does(view.quit(), Choice::Do(Do::Quit), false));
    out
}

/// A phone's line, and in its own menu what can be done with it right now.
fn phone(c: &Card) -> Line {
    let does = |text, what: fn(String) -> Do| Line::Does(text, Choice::Do(what(c.id.clone())), false);
    // When its files cannot be opened, their line says why.
    let mut menu = match c.state {
        State::Asking => vec![Line::Says("Tap Allow on its screen".into())],
        State::Away => vec![Line::Says("Not connected".into())],
        _ => vec![does("Open files", Do::Files), does("Open phone screen", Do::Screen)],
    };
    match c.note {
        Some(Note::Deleted(_)) => menu.push(does("Undo the delete", Do::Undo)),
        Some(Note::Problem(_, true)) => menu.push(does("Copy again", Do::Again)),
        _ => {}
    }
    // Each way has its own, and only then is there a need to say which.
    for copy in &c.copies {
        let text = match copy.way {
            _ if c.copies.len() == 1 => "Stop copying",
            Way::To => "Stop copying to it",
            Way::From => "Stop copying from it",
        };
        menu.push(Line::Does(text, Choice::Do(Do::Stop(c.id.clone(), copy.way)), false));
    }
    if c.open {
        menu.push(Line::Between);
        menu.push(does("Take out of Explorer", Do::Eject));
    }
    // A menu with nothing to do in it would only hide how the phone stands: its line says that instead.
    match c.state {
        State::Asking if menu.len() == 1 => Line::Says(format!("{}: tap Allow on its screen", c.name)),
        State::Away if menu.len() == 1 => Line::Says(format!("{} is not connected", c.name)),
        _ => Line::Phone(c.name.clone(), menu),
    }
}

/// The menu for Windows, with the phones' own in it. All that can be chosen
/// goes into `choices`, and a line's number is its place there: counted on from
/// menu to menu, so no two have the same, and from 1, for 0 is "nothing chosen".
fn build(lines: &[Line], choices: &mut Vec<Choice>) -> HMENU {
    // An "&" in a phone's name is one, and not the key for the line.
    let words = |text: &str| wide(text.replace('&', "&&"));
    // SAFETY: menus of our own, gone at the end of `show`; texts end with a 0.
    unsafe {
        let menu = CreatePopupMenu();
        for l in lines {
            match l {
                Line::Between => AppendMenuW(menu, MF_SEPARATOR, 0, null()),
                Line::Says(text) => AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, words(text).as_ptr()),
                Line::Does(text, what, ticked) => {
                    choices.push(what.clone());
                    AppendMenuW(menu, MF_STRING | if *ticked { MF_CHECKED } else { MF_UNCHECKED }, choices.len(), words(text).as_ptr())
                }
                Line::Phone(name, own) => AppendMenuW(menu, MF_STRING | MF_POPUP, build(own, choices) as usize, words(name).as_ptr()),
            };
        }
        // Its files are what a double click on a phone's name opens: in bold, as everywhere.
        if let Some(Line::Does(_, Choice::Do(Do::Files(_)), _)) = lines.first() {
            SetMenuDefaultItem(menu, 0, 1);
        }
        menu
    }
}

/// Shows it at `at` and waits for the choice.
pub fn show(window: HWND, at: POINT, view: &View, stays: bool) -> Option<Choice> {
    dark();
    let mut choices = Vec::new();
    let menu = build(&lines(view, stays), &mut choices);
    // SAFETY: a menu of our own, gone at the end, and the phones' menus with it.
    unsafe {
        // Without this the menu stays when something else is clicked.
        SetForegroundWindow(window);
        let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
        let n = TrackPopupMenuEx(menu, how, at.x, at.y, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        choices.into_iter().nth((n as usize).checked_sub(1)?)
    }
}

/// Has Windows draw this program's menus as dark as the taskbar. There is no
/// public way to ask; Explorer and Notepad use this one, by its number in
/// uxtheme.dll. Where it is missing the menu is light, and that is all.
fn dark() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    if !super::windows_is_at_least(18362) {
        return;
    }
    // SAFETY: both have been these functions since that build of Windows.
    unsafe {
        let dll = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if dll.is_null() {
            return;
        }
        let set = GetProcAddress(dll, SET_PREFERRED_APP_MODE as *const u8);
        let flush = GetProcAddress(dll, FLUSH_MENU_THEMES as *const u8);
        if let (Some(set), Some(flush)) = (set, flush) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            // 2: always dark, 3: always light.
            set(if look::is_dark() { 2 } else { 3 });
            flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sheet::Copy;
    use super::*;
    use crate::screen::Standing;

    fn copy(way: Way) -> Copy {
        Copy { way, what: "film.mp4".into(), bytes_done: 4, bytes: 10, speed: 0, left: "".into() }
    }

    fn card(id: &str, name: &str, state: State) -> Card {
        Card { id: id.into(), name: name.into(), state, wifi: false, battery: None, charging: false, free: 0, open: false, screen: Standing::Closed, copies: vec![], note: None }
    }

    /// A menu as Windows has it, read back with what each line does by its
    /// number. "~" is before a grey line, "*" a bold one, "+" a ticked one, ">"
    /// after a phone, whose own menu follows a step to the right.
    fn read(menu: HMENU, step: &str, choices: &[Choice], out: &mut Vec<(String, Option<Choice>)>) {
        // SAFETY: a menu of the test's own; the structure says its size, and the text's.
        unsafe {
            for i in 0..GetMenuItemCount(menu) {
                let mut text = [0u16; 100];
                let mut m: MENUITEMINFOW = std::mem::zeroed();
                m.cbSize = size_of::<MENUITEMINFOW>() as u32;
                m.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING;
                (m.dwTypeData, m.cch) = (text.as_mut_ptr(), text.len() as u32);
                assert_ne!(GetMenuItemInfoW(menu, i as u32, 1, &mut m), 0);
                let mark = |bit, sign| if m.fState & bit != 0 { sign } else { "" };
                let marks = [mark(MFS_GRAYED, "~"), mark(MFS_DEFAULT, "*"), mark(MFS_CHECKED, "+")].concat();
                let words = super::super::text_in(&text);
                if m.fType & MFT_SEPARATOR != 0 {
                    out.push((format!("{step}-"), None));
                } else if m.hSubMenu.is_null() {
                    // 0 is on no line that does something: Windows says it for "nothing chosen".
                    out.push((format!("{step}{marks}{words}"), (m.wID as usize).checked_sub(1).map(|n| choices[n].clone())));
                } else {
                    out.push((format!("{step}{marks}{words} >"), None));
                    read(m.hSubMenu, "  ", choices, out);
                }
            }
        }
    }

    fn menu_of(cards: Vec<Card>, search: Search, stays: bool) -> Vec<(String, Option<Choice>)> {
        let (mut choices, mut out) = (Vec::new(), Vec::new());
        let menu = build(&lines(&View { cards, search, moves: vec![], leaving: false }, stays), &mut choices);
        read(menu, "", &choices, &mut out);
        // SAFETY: made above, and used no more.
        unsafe { DestroyMenu(menu) };
        out
    }

    /// Only what is about the phones: down to the first line drawn across the main menu.
    fn phones(cards: Vec<Card>) -> Vec<String> {
        menu_of(cards, Search::None, true).into_iter().map(|l| l.0).take_while(|t| t != "-").collect()
    }

    #[test]
    fn a_line_for_everything_the_panel_does() {
        let cards = vec![
            Card { open: true, note: Some(Note::Deleted(2)), ..card("1", "Galaxy A13", State::Ready) },
            card("2", "Redmi 9A", State::Ready),
            card("3", "New", State::Asking),
        ];
        let id = |n: &str| n.to_string();
        let it = |d| Some(Choice::Do(d));
        let expected = [
            ("Galaxy A13 >", None),
            ("  *Open files", it(Do::Files(id("1")))),
            ("  Open phone screen", it(Do::Screen(id("1")))),
            ("  Undo the delete", it(Do::Undo(id("1")))),
            ("  -", None),
            ("  Take out of Explorer", it(Do::Eject(id("1")))),
            ("Redmi 9A >", None),
            ("  *Open files", it(Do::Files(id("2")))),
            ("  Open phone screen", it(Do::Screen(id("2")))),
            ("~New: tap Allow on its screen", None),
            ("-", None),
            ("Open the app", it(Do::App)),
            ("+Stay here when the app is closed", Some(Choice::Stay(false))),
            ("-", None),
            ("Quit", it(Do::Quit)),
        ];
        assert_eq!(menu_of(cards, Search::None, true), expected.map(|(t, c)| (t.to_string(), c)));
    }

    #[test]
    fn while_files_are_copied_and_when_some_did_not_go() {
        let copying = Card { open: true, copies: vec![copy(Way::To)], ..card("1", "Galaxy A13", State::Ready) };
        assert_eq!(phones(vec![copying]), ["Galaxy A13 >", "  *Open files", "  Open phone screen", "  Stop copying", "  -", "  Take out of Explorer"]);
        let problem = |again| Card { open: true, note: Some(Note::Problem("It is full.".into(), again)), ..card("1", "Galaxy A13", State::Ready) };
        assert_eq!(phones(vec![problem(true)]), ["Galaxy A13 >", "  *Open files", "  Open phone screen", "  Copy again", "  -", "  Take out of Explorer"]);
        assert_eq!(phones(vec![problem(false)]), ["Galaxy A13 >", "  *Open files", "  Open phone screen", "  -", "  Take out of Explorer"]);
    }

    #[test]
    fn a_phone_that_cannot_be_opened_keeps_what_else_it_has() {
        // Nothing to do: one grey line, and no menu to look for it in.
        assert_eq!(phones(vec![card("1", "Galaxy A13", State::Away)]), ["~Galaxy A13 is not connected"]);
        assert_eq!(phones(vec![card("1", "SM A135F", State::Asking)]), ["~SM A135F: tap Allow on its screen"]);
        // It went, and its folder is still in Explorer.
        let away = Card { open: true, ..card("1", "Galaxy A13", State::Away) };
        assert_eq!(phones(vec![away.clone()]), ["Galaxy A13 >", "  ~Not connected", "  -", "  Take out of Explorer"]);
        // In the middle of a copy.
        let copies = vec![copy(Way::From)];
        assert_eq!(phones(vec![Card { copies, ..away.clone() }]), ["Galaxy A13 >", "  ~Not connected", "  Stop copying", "  -", "  Take out of Explorer"]);
        // Both ways at once.
        let copies = vec![copy(Way::To), copy(Way::From)];
        assert_eq!(phones(vec![Card { copies, ..away }]), ["Galaxy A13 >", "  ~Not connected", "  Stop copying to it", "  Stop copying from it", "  -", "  Take out of Explorer"]);
        let asks = Card { note: Some(Note::Deleted(1)), ..card("1", "Galaxy A13", State::Asking) };
        assert_eq!(phones(vec![asks]), ["Galaxy A13 >", "  ~Tap Allow on its screen", "  Undo the delete"]);
    }

    #[test]
    fn with_no_phone() {
        for (search, says) in [
            (Search::Looking, "~Looking for phones…"),
            (Search::None, "~No phone connected"),
            (Search::Failed, "~Can't look for phones. Quit here and start again"),
        ] {
            let menu = menu_of(vec![], search, false);
            assert_eq!(menu[0], (says.to_string(), None));
            assert_eq!(menu[3], ("Stay here when the app is closed".to_string(), Some(Choice::Stay(true))), "off, and a click puts it on");
        }
    }

    #[test]
    fn an_and_sign_in_a_name_stays_one() {
        // Two of them are how Windows is told to draw one.
        assert_eq!(phones(vec![card("1", "Tom & Jerry", State::Ready)])[0], "Tom && Jerry >");
        assert_eq!(phones(vec![card("1", "Tom & Jerry", State::Away)])[0], "~Tom && Jerry is not connected");
    }
}
