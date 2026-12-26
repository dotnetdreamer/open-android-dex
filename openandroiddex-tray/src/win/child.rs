//! Another program this one has started, and its window: brought to the front,
//! asked where it is, closed. What a phone's screen needs of Windows (screen.rs).

use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{wide, Handle};
use crate::log;
use crate::screen::{Hands, Place};

pub const HANDS: Hands = Hands { tie, allow, is_there, to_front, place, close, kill, plays };

/// It ends when this program does, however that ends: also when somebody ends
/// it in the Task Manager. What it starts itself is left alone, for that can be
/// the adb server, which others use too (as the app does it: adb.rs, `end_with_this_app`).
fn tie(child: &Child) {
    static JOB: OnceLock<isize> = OnceLock::new();
    // SAFETY: the structure is ours and its size is told with it; the handle of
    // the job is never closed, as its closing at this program's end is what it is for.
    unsafe {
        let job = *JOB.get_or_init(|| {
            let job = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, size);
            job as isize
        });
        if AssignProcessToJobObject(job as HANDLE, child.as_raw_handle() as HANDLE) == 0 {
            log!("screen: scrcpy is not tied to this program: error {}", super::last_error());
        }
    }
}

fn allow(pid: u32) {
    // SAFETY: a plain call. It says no when this program has no such right itself just now.
    unsafe { AllowSetForegroundWindow(pid) };
}

/// Its window on the screen, by the class SDL gives to all of its own, or by our
/// own program's (`CLASS` in the app's src/apps/win/mod.rs): Windows puts others
/// into the same program, for the language of the keyboard, and those can be on
/// the screen too.
fn window_of(pid: u32) -> Option<HWND> {
    struct Look {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        let look = &mut *(l as *mut Look);
        let (mut pid, mut class) = (0, [0u16; 32]);
        GetWindowThreadProcessId(w, &mut pid);
        if pid != look.pid || IsWindowVisible(w) == 0 {
            return 1;
        }
        GetClassNameW(w, class.as_mut_ptr(), class.len() as i32);
        if !["SDL_app", "OpenAndroidDeXAppWindow"].contains(&super::text_in(&class).as_str()) {
            return 1;
        }
        look.found = w;
        0
    }
    let mut look = Look { pid, found: std::ptr::null_mut() };
    // SAFETY: called back only before this returns, with the structure above.
    unsafe { EnumWindows(Some(each), &mut look as *mut Look as LPARAM) };
    (!look.found.is_null()).then_some(look.found)
}

fn is_there(pid: u32) -> bool {
    window_of(pid).is_some()
}

fn to_front(pid: u32) {
    let Some(w) = window_of(pid) else { return };
    // SAFETY: another program's window; none of these waits for that program.
    unsafe {
        if IsIconic(w) != 0 {
            ShowWindowAsync(w, SW_RESTORE);
        }
        SetForegroundWindow(w);
        let front = GetForegroundWindow();
        if front != w && is_ours(front) {
            // Asked for from the phone's desktop, whose window is another
            // program's: Windows lets a program take the keyboard from another
            // one only when the last thing a mouse or a keyboard did came
            // through it. So a mouse that moves by nothing comes first. Only
            // away from our own windows: in anybody else's a person may be typing.
            let nothing = INPUT { r#type: INPUT_MOUSE, ..std::mem::zeroed() };
            SendInput(1, &nothing, size_of::<INPUT>() as i32);
            SetForegroundWindow(w);
        }
        if GetForegroundWindow() != w {
            log!("screen: its window is on top, the keyboard stays where it was");
            // Windows lets it at least lay the window on top.
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            SetWindowPos(w, HWND_TOPMOST, 0, 0, 0, 0, how);
            SetWindowPos(w, HWND_NOTOPMOST, 0, 0, 0, 0, how);
        }
    }
}

/// Whether a window is one of ours: of a program beside this one, scrcpy, which
/// the phone's desktop has its window from, or the one with a phone's screen.
fn is_ours(w: HWND) -> bool {
    // SAFETY: the number of a window's program, and its file by that; both say so when they are gone.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        let Some(p) = Handle::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)) else { return false };
        let mut file = [0u16; 1024];
        let mut n = file.len() as u32;
        QueryFullProcessImageNameW(p.0, 0, file.as_mut_ptr(), &mut n) != 0
            && std::path::Path::new(&String::from_utf16_lossy(&file[..n as usize])).parent() == Some(super::tray::beside().as_path())
    }
}

/// Where the picture in it is, without its frame: that is what scrcpy counts by.
/// `None` for one that fills the screen or lies in the taskbar.
fn place(pid: u32) -> Option<Place> {
    let w = window_of(pid)?;
    // SAFETY: plain numbers for a window that may be gone by now, and then they say so.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        let mut at = POINT { x: 0, y: 0 };
        let has_bar = GetWindowLongPtrW(w, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
        let ok = has_bar && IsIconic(w) == 0 && IsZoomed(w) == 0 && GetClientRect(w, &mut r) != 0 && ClientToScreen(w, &mut at) != 0;
        ok.then_some(Place { x: at.x, y: at.y, w: r.right, h: r.bottom })
    }
}

fn close(pid: u32) {
    if let Some(w) = window_of(pid) {
        // SAFETY: a message, which is all it is asked with.
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
    }
}

fn kill(pid: u32) {
    // SAFETY: a handle of our own. The number is still its own: this program holds on to a child until it has ended.
    unsafe {
        if let Some(p) = Handle::new(OpenProcess(PROCESS_TERMINATE, 0, pid)) {
            TerminateProcess(p.0, 1);
        }
    }
}

/// What the main screen has for windows: all of it but the taskbar.
pub fn room() -> Option<Place> {
    // SAFETY: the setting is one RECT.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        let ok = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0) != 0;
        ok.then_some(Place { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top })
    }
}

/// Whether this computer has anything to play sound with: one of the outputs
/// Windows knows is there and switched on. Asked in the registry, as opening
/// Windows' sound costs this small program megabytes. In doubt it has.
fn plays() -> bool {
    use windows_sys::Win32::System::Registry::*;
    const ACTIVE: u32 = 1; // DEVICE_STATE_ACTIVE; what is above the lowest four bits means something else.
    let all = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render");
    // SAFETY: the key is closed again, and every buffer is ours and told with its size.
    unsafe {
        // Over Remote Desktop the sound goes to the other computer, whose outputs are not in this list.
        let mut key = null_mut();
        if GetSystemMetrics(SM_REMOTESESSION) != 0 || RegOpenKeyExW(HKEY_LOCAL_MACHINE, all.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return true;
        }
        let mut found = false;
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if found || RegEnumKeyExW(key, i, name.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            let (mut state, mut size) = (0u32, 4u32);
            let got = RegGetValueW(key, name.as_ptr(), wide("DeviceState").as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut state).cast(), &mut size);
            found = got == 0 && state & 0xf == ACTIVE;
        }
        RegCloseKey(key);
        found
    }
}
