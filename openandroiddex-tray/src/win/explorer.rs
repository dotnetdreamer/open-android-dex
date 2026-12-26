//! Explorer's windows that show a phone. In short runs of this program
//! (shell.rs), because the calls load 12 MB of Windows' shell, which would
//! stay in the one that is there all day.

use windows::core::{Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::names::{from_url, within};

/// A window, or one tab of a window, that shows the phone.
struct Showing {
    tab: IWebBrowser2,
    window: HWND,
    /// The window has others beside it.
    more: bool,
}

/// Those that show `root` or a folder in it.
fn showing(root: &str) -> Result<Vec<Showing>> {
    // SAFETY: COM is running on this thread; every call is checked.
    unsafe {
        let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut every = Vec::new();
        for i in 0..all.Count()? {
            // One that closed meanwhile leaves its place empty.
            let Ok(tab) = all.Item(&VARIANT::from(i)).and_then(|d| d.cast::<IWebBrowser2>()) else { continue };
            let (Ok(url), Ok(h)) = (tab.LocationURL(), tab.HWND()) else { continue };
            every.push((tab, HWND(h.0 as *mut _), from_url(&url.to_string())));
        }
        let windows: Vec<HWND> = every.iter().map(|e| e.1).collect();
        let ours = |at: &Option<String>| at.as_ref().is_some_and(|at| within(at, root));
        Ok(every
            .into_iter()
            .filter(|(_, _, at)| ours(at))
            .map(|(tab, window, _)| Showing { tab, window, more: windows.iter().filter(|w| **w == window).count() > 1 })
            .collect())
    }
}

fn com() {
    // SAFETY: the first thing on this thread. Nothing here outlives the process, so nothing closes it.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// `--open`: the window that shows the phone already comes to the front,
/// wherever in the phone it is. Only when there is none, a new one opens.
pub fn show(what: &str, root: &str) -> Result<()> {
    com();
    // SAFETY: the structure says its size, and its texts live through the call.
    unsafe {
        if let Some(s) = showing(root).unwrap_or_default().first() {
            if IsIconic(s.window).as_bool() {
                let _ = ShowWindow(s.window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(s.window);
            return Ok(());
        }
        // By the Explorer that is running anyway. Starting explorer.exe would
        // be one more each time, of 90 MB, which stays when its window is closed.
        let (what, how) = (HSTRING::from(what), HSTRING::from("open"));
        let mut e = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // Otherwise it is not done when the call returns, and this process ends then.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: PCWSTR(how.as_ptr()),
            lpFile: PCWSTR(what.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut e)
    }
}

/// `--leave`: the phone is going, and the windows that show it go first, as
/// Windows closes those of a USB stick. A tab with others beside it goes to
/// "This PC" and leaves them where they are.
pub fn leave(root: &str) -> Result<()> {
    com();
    for s in showing(root)? {
        // SAFETY: as above. A window that will not is shown empty, and no more than that.
        let _ = unsafe {
            if s.more { s.tab.Navigate2(&VARIANT::from("shell:MyComputerFolder"), None, None, None, None) } else { s.tab.Quit() }
        };
    }
    Ok(())
}
