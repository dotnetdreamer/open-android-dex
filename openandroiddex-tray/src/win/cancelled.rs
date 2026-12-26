//! "Cancel" in Explorer's own copy window: noticed from here, and pressed from here.
//!
//! Explorer asks for a file, waits until all of it is there (register.rs), and
//! only then looks whether it was cancelled: for a film that takes a minute,
//! "Canceling" stands in its window for as long. Windows tells the one who
//! brings the file nothing of it. But the window's title says it, "Canceling -
//! 43% complete", and the words for it lie in Windows' own shell32.dll, in the
//! person's language. So the title is looked at while a large file is on its
//! way, and once it says so, no more of the file is sent.
//!
//! The other way round, "Stop" on the small card presses Cancel there: else
//! that window would stay, with a question about a file that could not be read.
//!
//! Where the words are not what they are expected to be, in a Windows this was
//! not made for, nothing is concluded from them: the wait is as long as it was.

use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::wide;

/// "%d%% complete", what the title says otherwise.
const GOING: u32 = 32944;
/// "Paused - %1!s!"
const PAUSED: u32 = 33244;
/// "Canceling - %1!s!"
const CANCELLING: u32 = 33246;

/// What stands before and after the place that is filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Words {
    before: String,
    after: String,
}

impl Words {
    /// "Canceling - %1!s!" is "Canceling - " and nothing after it.
    fn of(text: &str) -> Option<Words> {
        let (before, rest) = text.split_once("%1")?;
        let after = rest.strip_prefix('!').and_then(|r| r.split_once('!')).map_or(rest, |(_, r)| r);
        Some(Words { before: before.into(), after: after.into() })
    }

    fn fit(&self, title: &str) -> bool {
        title.len() >= self.before.len() + self.after.len() && title.starts_with(&self.before) && title.ends_with(&self.after)
    }
}

/// What the titles of a copy say, when these three texts are what they are
/// thought to be: a copy that goes on, or that waits, must not be taken for one
/// that is being cancelled.
fn trusted(going: &str, paused: &str, cancelling: &str) -> Option<Titles> {
    let (p, c) = (Words::of(paused)?, Words::of(cancelling)?);
    let said = |w: &Words| w.before.trim().chars().count() + w.after.trim().chars().count() >= 3;
    let (before, after) = going.split_once("%d%%")?;
    if !said(&p) || !said(&c) {
        return None;
    }
    let going = going.replace("%d%%", "43%");
    let waiting = format!("{}{going}{}", p.before, p.after);
    (!c.fit(&going) && !c.fit(&waiting)).then(|| Titles { going: Words { before: before.into(), after: format!("%{after}") }, cancelling: c })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Titles {
    going: Words,
    cancelling: Words,
}

fn titles() -> &'static Option<Titles> {
    static TITLES: OnceLock<Option<Titles>> = OnceLock::new();
    TITLES.get_or_init(|| {
        // SAFETY: shell32 is loaded, the icon by the clock needs it; the buffer's size is given in letters.
        let text = |id| unsafe {
            let mut b = [0u16; 128];
            let n = LoadStringW(GetModuleHandleW(wide("shell32.dll").as_ptr()), id, b.as_mut_ptr(), b.len() as i32);
            String::from_utf16_lossy(&b[..n.max(0) as usize])
        };
        trusted(&text(GOING), &text(PAUSED), &text(CANCELLING))
    })
}

/// The copy windows of the program `by`, and what their titles say. Only those
/// that can be seen: Windows 10 hides one when its copy has ended and keeps it
/// for the next, "Cancelling" still in its title.
fn copies(by: u32) -> Vec<(HWND, String)> {
    let class = wide("OperationStatusWindow");
    let mut all = Vec::new();
    // SAFETY: looking for windows and reading their titles, which Windows
    // itself keeps for other programs' windows: nobody is asked, nobody waited for.
    unsafe {
        let mut w = FindWindowExW(null_mut(), null_mut(), class.as_ptr(), null());
        while !w.is_null() {
            let mut pid = 0;
            GetWindowThreadProcessId(w, &mut pid);
            if pid == by && IsWindowVisible(w) != 0 {
                let mut b = [0u16; 256];
                let n = GetWindowTextW(w, b.as_mut_ptr(), b.len() as i32);
                all.push((w, String::from_utf16_lossy(&b[..n.max(0) as usize])));
            }
            w = FindWindowExW(null_mut(), w, class.as_ptr(), null());
        }
    }
    all
}

/// Whether the program `by` is copying something, as far as a person can see.
pub fn copies_now(by: u32) -> bool {
    !copies(by).is_empty()
}

/// Whether the person has cancelled what the program `by` is copying. With
/// several copies at once nobody can say which of them a file belongs to:
/// then only when all of them are cancelled.
pub fn by_the_person(by: u32) -> bool {
    let Some(t) = titles() else { return false };
    let all = copies(by);
    !all.is_empty() && all.iter().all(|(_, title)| t.cancelling.fit(title))
}

/// Presses Cancel in the window of what `by` is copying, when that is one copy
/// and no more: with several, theirs is the question which. Answers whether it did.
pub fn press(by: u32) -> bool {
    let Some(t) = titles() else { return false };
    match &copies(by)[..] {
        // SAFETY: what a click on the window's own "x" sends it.
        [(w, title)] if t.going.fit(title) => unsafe { PostMessageW(*w, WM_CLOSE, 0, 0) != 0 },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_that_says_cancelled() {
        let english = trusted("%d%% complete", "Paused - %1!s!", "Canceling - %1!s!").unwrap();
        assert!(english.cancelling.fit("Canceling - 43% complete"));
        for other in ["43% complete", "Paused - 43% complete", "", "Canceling", "0% complete"] {
            assert!(!english.cancelling.fit(other), "{other}");
        }
        // One copy in it, and not a list of several.
        assert!(english.going.fit("0% complete") && english.going.fit("Paused - 43% complete"));
        assert!(!english.going.fit("2 running actions") && !english.going.fit("Replace or Skip Files"));
        // Where the word comes last.
        let last = trusted("%d%% fertig", "%1 (angehalten)", "%1 (wird abgebrochen)").unwrap();
        let c = &last.cancelling;
        assert!(c.fit("43% fertig (wird abgebrochen)") && !c.fit("43% fertig (angehalten)") && !c.fit("43% fertig"));
        assert!(last.going.fit("43% fertig"));
    }

    #[test]
    fn words_that_could_mean_something_else_are_not_used() {
        // Another text stands in its place.
        assert_eq!(trusted("%d%% complete", "Paused - %1!s!", "%1!s! complete"), None);
        assert_eq!(trusted("%d%% complete", "Paused - %1!s!", "%1!s!"), None);
        assert_eq!(trusted("%d%% complete", "Paused - %1!s!", ""), None);
        assert_eq!(trusted("Copy", "Paused - %1!s!", "Canceling - %1!s!"), None);
        assert_eq!(trusted("%d%% complete", "Canceling - %1!s!", "Canceling - %1!s!"), None);
    }

    /// The real ones, of the Windows this runs on.
    #[test]
    fn this_windows_has_them() {
        // SAFETY: the shell's own library, for its texts.
        unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide("shell32.dll").as_ptr()) };
        assert!(titles().is_some());
    }
}
