//! One phone app in a window of its own on Windows (doc/apps-on-pc.md, "The
//! window").
//!
//! A real Win32 window, not a webview: its own thread and message loop, its
//! own D3D11 device and swap chain (render.rs), and its own link to the phone
//! (link.rs: a socket, with a reader, a writer and a clock of its own). The
//! window adds two threads, so nothing waits on anything it does not need to:
//!
//! - the window's (messages, the mouse and keyboard, the title bar's buttons);
//! - the picture's (decode and present — never stopped by Windows' modal loops
//!   while the window is dragged or resized, which a picture drawn from the
//!   message loop would be).
//!
//! The title bar is ours, drawn into the same surface as the picture so the
//! two can never separate. Windows keeps everything else it gives a window:
//! the resize borders, Snap and its layouts on the maximize button (that
//! button answers HTMAXBUTTON), the shadow and rounded corners, the system
//! menu, Alt+Tab, and a taskbar button of its own with the app's icon — the
//! window has an AppUserModelID per app, so WhatsApp and Gmail are two
//! buttons, either of which can be pinned.
//!
//! The bar's Sound button opens a menu of where the phone's sound plays
//! (sound.rs), Windows' own popup menu, with Mute at its top — the button's
//! speaker is crossed out while it is on; a file dropped from Explorer goes to
//! the phone (drops.rs). How either went is a note in a strip under the bar,
//! for a few seconds.
//!
//! A drag the app lets go of goes the other way: when the pointer leaves the
//! window with one held, the phone drops it on the launcher's pixel and says
//! what it carried (doc/apps-on-pc.md, "Dragging out"); its files come here
//! first, then Windows' own drag carries them on from where the pointer is —
//! the shell's data object, as Explorer drags files.
//!
//! The bar's More (☰) is the window's own menu: Copy and Paste, a phone's or
//! a tablet's size for the app (the window made that shape, shape.rs), full screen
//! (F11 as well), the phone as the touchpad. Full screen, the window covers its screen with no frame and no
//! title bar, and a smaller bar comes down from the top of the screen while
//! the pointer is up there, in the middle, drawn into the same surface as the
//! picture — Remote Desktop's connection bar's shape — and while it is up, a
//! small tab with an arrow pointing down shows where it is. Esc leaves.

mod frame;
pub mod pads;
mod render;
mod screen;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use windows::core::{w, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, ScreenToClient, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::Com::{
    CoInitializeEx, IDataObject, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, DVASPECT_CONTENT, FORMATETC, STGMEDIUM,
    STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{IDropSource, OleInitialize, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, SetThreadPriority, ThreadPowerThrottling, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, GetSystemMetricsForDpi, SetThreadDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::Ime::{
    ImmAssociateContext, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_RESULTSTR, HIMC,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, GetDoubleClickTime, GetKeyState, MapVirtualKeyW, ReleaseCapture, SendInput, SetCapture,
    TrackMouseEvent, INPUT,
    INPUT_0, INPUT_MOUSE, MAPVK_VK_TO_CHAR, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, MOUSE_EVENT_FLAGS, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, VK_CAPITAL, VK_CONTROL, VK_ESCAPE,
    VK_F11, VK_F4, VK_LBUTTON, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_RBUTTON, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, SHCreateDataObject, SHDoDragDrop, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::drops;
use super::fetch::{self, Offer, Taking};
use super::game::{self, engine::Event as GameEvent, engine::Input as GameInput, engine::MouseButton, engine::WheelWay};
use super::gamepad;
use super::keys::{self, Mods, Press};
use super::link::{self, DisplaySize, Event, Host, Link, NetSpec, Refused, Route, ScreenSpec, Spec, Surface};
use super::place::At;
use super::shape;
use super::sound;
use super::wire;
use frame::Hit;

/// A window, from outside.
pub struct Window {
    pub id: u64,
    pub pkg: String,
    pub label: String,
    pub linux: Option<i32>,
    shared: Arc<Shared>,
}

impl Window {
    /// Bring it to the front, restored if it was minimised.
    pub fn focus(&self) {
        let hwnd = self.shared.hwnd();
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            if self.shared.phone.is_some() {
                screen::to_front(hwnd);
            } else {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// Close it from this app, as it quits: the app goes back to the phone and
    /// nothing is asked. (Its ✕ asks first, and closes the app there too.)
    pub fn close(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.shared.hwnd()), WM_APP_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    /// More's "Use phone as game controller" (apps/controller.rs), as its menu item does it: the debug hook's.
    #[cfg(debug_assertions)]
    pub fn use_phone_controller(&self) {
        self.shared.link.host().controller(self.shared.clone());
    }

    /// Maximised if it is not, back if it is: a gesture on the phone's touchpad.
    pub fn toggle_maximized(&self) {
        let hwnd = self.shared.hwnd();
        unsafe {
            let _ = ShowWindowAsync(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
        }
    }

    /// The phone says what it shows is gone (a Linux window closed): the window goes too.
    pub fn gone(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.shared.hwnd()), WM_APP_GONE, WPARAM(0), LPARAM(0));
        }
    }

    /// A new title: a Linux window's, as its app changes it.
    pub fn set_title(&self, title: &str) {
        self.shared.retitle(title);
    }

    /// The adb serial its connection goes by now.
    pub fn serial(&self) -> String {
        self.shared.link.route().serial
    }

    /// What the phone's server calls it: a notification of its app opens in it by this.
    pub fn key(&self) -> String {
        self.shared.link.key().to_string()
    }

    /// It is the window the person is using: the one Windows has in front, once
    /// its phone has been told so (WM_ACTIVATE) — Windows changes the foreground
    /// window before the window hears of it.
    pub fn is_front(&self) -> bool {
        unsafe { GetForegroundWindow() == self.shared.hwnd() && self.shared.front.load(Ordering::SeqCst) }
    }

    /// The way it reaches its phone now: the serial, the server, USB or Wi‑Fi.
    pub fn route(&self) -> Route {
        self.shared.link.route()
    }

    /// Its connection made again over `route` (link::reconnect).
    pub fn reconnect(&self, route: Route, reopen: bool) -> Result<(), Refused> {
        link::reconnect(&self.shared.link, route, reopen)
    }

    /// Its app handed back to the phone over `route`, for a window closed while its connection was gone.
    /// False if the phone could not be told that way (link::hand_back).
    pub fn hand_back(&self, route: &Route) -> bool {
        link::hand_back(&self.shared.link, route)
    }

    /// A short note in the strip under its title bar (Surface::note).
    pub fn note(&self, text: Option<String>, busy: bool) {
        Surface::note(&*self.shared, text, busy);
    }

    /// Its phone's Mute on or off (sound.rs): the bar's speaker crossed out, or not.
    pub fn show_muted(&self, on: bool) {
        if self.shared.muted.swap(on, Ordering::SeqCst) != on {
            self.shared.repaint();
        }
    }

    /// A line in the middle of the window while it has no picture; None takes it away.
    pub fn say(&self, text: Option<String>) {
        Shared::say(&self.shared, text);
    }

    /// A message on its connection to the phone (a game controller's state).
    pub fn send(&self, bytes: Vec<u8>) {
        self.shared.link.send(bytes);
    }

    /// Which of its connections that goes on (link::Link::generation).
    pub fn generation(&self) -> u64 {
        self.shared.link.generation()
    }

    /// Its game controls, an Android app's window's.
    pub fn game(&self) -> Option<Arc<game::Session>> {
        self.shared.game.clone()
    }

    /// Where its picture is on this computer's screen, in a window of the
    /// phone's screen: what the next one opens at (ScreenSpec::at). None while
    /// it is minimised, maximised or full screen.
    pub fn place(&self) -> Option<At> {
        self.shared.place()
    }

    /// Wake the phone, if it sleeps.
    pub fn wake(&self) {
        self.shared.link.wake();
    }
}

/// The scale of the screen the pointer is on — the one a click just opened something from.
pub fn screen_scale() -> f32 {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        dx.max(96) as f32 / 96.0
    }
}

// ── the phone's touchpad (apps/pad.rs) ──

/// What the phone's touchpad holds down here, and what its moves still owe.
#[derive(Default)]
struct Pad {
    /// The buttons the pad holds, as MotionEvent.BUTTON_* bits.
    buttons: u8,
    /// Those of them pressed here — over one of the phone's windows: only these are let go.
    sent: u8,
    /// The primary, held on the pad but not yet pressed here (see [`pad`]).
    held: u8,
    /// When and where the primary last went down here.
    last_down: Option<(Instant, POINT)>,
    /// The part of a pixel rounding has left over, so a slow finger still moves.
    rest: (f64, f64),
}

impl Pad {
    /// `bits` down where the pointer is, `at`.
    fn press(&mut self, bits: u8, at: POINT) {
        send_buttons(bits, true);
        self.sent |= bits;
        if bits & 1 != 0 {
            self.last_down = Some((Instant::now(), at));
        }
    }

    /// Whether the primary going down at `at` now could be the second click
    /// of a double-click: soon enough after the last, and near it — taken as
    /// twice as near as Windows takes it, so a press sent once it is not is
    /// surely a click of its own.
    fn second_click(&self, at: POINT) -> bool {
        let Some((when, p)) = self.last_down else { return false };
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXDOUBLECLK), GetSystemMetrics(SM_CYDOUBLECLK)) };
        when.elapsed() < Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
            && (at.x - p.x).abs() <= w
            && (at.y - p.y).abs() <= h
    }
}

fn pad_state() -> &'static Mutex<Pad> {
    static P: std::sync::OnceLock<Mutex<Pad>> = std::sync::OnceLock::new();
    P.get_or_init(Default::default)
}

/// What the phone's touchpad did: this computer's pointer moved, and the
/// phone's window under it pressed, dragged or scrolled. A press and the wheel
/// go in as a real mouse's would (SendInput), so a window's title bar, its
/// capture and its hover all work as they do for the mouse — and only over one
/// of the phone's windows, so nothing else on this computer is ever clicked
/// from the phone. A drag that started there is let go wherever it ends.
///
/// One press is held back: a double-tap-and-slide's, on a title bar. The pad
/// presses where its tap clicked a moment before, and Windows takes the two
/// for a double-click there — and maximises the window it was to move. It
/// goes in once the pointer is out of a double-click's reach, a few pixels
/// along the bar, and the drag starts there; let go first, it was the
/// double-click.
pub fn pad(input: super::pad::Input) {
    use super::pad::Input;
    let mut pad = pad_state().lock().unwrap();
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
    }
    match input {
        Input::Move { dx, dy } => {
            // The pad's points, at the scale of the screen the pointer is on.
            let scale = screen_scale() as f64;
            let (fx, fy) = (dx * scale + pad.rest.0, dy * scale + pad.rest.1);
            let (ix, iy) = (fx.round(), fy.round());
            pad.rest = (fx - ix, fy - iy);
            let to = on_a_monitor(POINT { x: at.x + ix as i32, y: at.y + iy as i32 }, at);
            unsafe {
                let _ = SetCursorPos(to.x, to.y);
            }
            if pad.held != 0 && !pad.second_click(to) {
                // Out of the double-click's reach: the drag starts here — on one of
                // the phone's windows still, or nowhere.
                let held = std::mem::take(&mut pad.held);
                if phone_window_at(to).is_some() {
                    pad.press(held, to);
                }
            }
        }
        Input::Buttons(b) => {
            let (pressed, released) = (b & !pad.buttons, pad.buttons & !b);
            pad.buttons = b;
            let late = released & pad.held;
            if late != 0 {
                // Let go before it went anywhere: the double-click it was, after all.
                pad.held &= !late;
                if phone_window_at(at).is_some() {
                    pad.press(late, at);
                }
            }
            let up = released & pad.sent;
            if up != 0 {
                send_buttons(up, false);
                pad.sent &= !up;
            }
            if pressed != 0 {
                if let Some(w) = phone_window_at(at) {
                    let held =
                        u8::from(pressed & 1 != 0 && pad.second_click(at) && on_the_title_bar(w.shared.hwnd(), at));
                    pad.held |= held;
                    if pressed & !held != 0 {
                        pad.press(pressed & !held, at);
                    }
                }
            }
        }
        Input::Wheel { h, v } => {
            if phone_window_at(at).is_some() {
                if v != 0.0 {
                    send_wheel(MOUSEEVENTF_WHEEL, v);
                }
                if h != 0.0 {
                    send_wheel(MOUSEEVENTF_HWHEEL, h);
                }
            }
        }
        Input::Back => {
            let w = phone_window_at(at).or_else(|| phone_window(unsafe { GetForegroundWindow() }));
            if let Some(w) = w {
                w.shared.send(wire::key(true, 0, keys::code::BACK, 0));
                w.shared.send(wire::key(false, 0, keys::code::BACK, 0));
            }
        }
        Input::Gone => {
            if pad.sent != 0 {
                send_buttons(pad.sent, false);
            }
            *pad = Pad::default();
        }
    }
}

/// The phone's window that is the top-level window at `at` on screen, if one is.
fn phone_window_at(at: POINT) -> Option<Arc<Window>> {
    phone_window(unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT) })
}

/// Whether `at` is on `hwnd`'s title bar — where a double-click is Windows'
/// own, and maximises — as the window itself says.
fn on_the_title_bar(hwnd: HWND, at: POINT) -> bool {
    let mut hit = 0usize;
    let lp = LPARAM(((at.y as u16 as isize) << 16) | at.x as u16 as isize);
    let answered =
        unsafe { SendMessageTimeoutW(hwnd, WM_NCHITTEST, WPARAM(0), lp, SMTO_ABORTIFHUNG, 100, Some(&mut hit)) };
    answered.0 != 0 && hit as u32 == HTCAPTION
}

/// The phone's window `hwnd` is, if it is one.
fn phone_window(hwnd: HWND) -> Option<Arc<Window>> {
    if hwnd.0.is_null() {
        return None;
    }
    super::windows().lock().unwrap().values().find(|w| w.shared.hwnd() == hwnd).cloned()
}

/// `p` if a monitor has it; else as near as the monitor `from` is on lets it be.
fn on_a_monitor(p: POINT, from: POINT) -> POINT {
    unsafe {
        if !MonitorFromPoint(p, MONITOR_DEFAULTTONULL).is_invalid() {
            return p;
        }
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromPoint(from, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return from;
        }
        let r = info.rcMonitor;
        POINT { x: p.x.clamp(r.left, r.right - 1), y: p.y.clamp(r.top, r.bottom - 1) }
    }
}

/// `bits` (MotionEvent.BUTTON_*) pressed, or let go, where the pointer is.
fn send_buttons(bits: u8, down: bool) {
    let flags = [
        (1u8, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (2, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        (4, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    ];
    let inputs: Vec<INPUT> = flags
        .iter()
        .filter(|(bit, _, _)| bits & bit != 0)
        .map(|(_, d, u)| mouse_input(if down { *d } else { *u }, 0))
        .collect();
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// The wheel turned `notches`, where the pointer is: up or right positive, as Windows has them.
fn send_wheel(flag: MOUSE_EVENT_FLAGS, notches: f64) {
    let data = (notches * WHEEL_DELTA as f64).round() as i32 as u32;
    unsafe {
        let _ = SendInput(&[mouse_input(flag, data)], std::mem::size_of::<INPUT>() as i32);
    }
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// State the window's threads share.
struct Shared {
    link: Arc<Link>,
    hwnd: AtomicIsize,
    client: Mutex<(u32, u32)>,
    /// The window's DPI over 96, ×1000.
    scale_milli: AtomicU32,
    hover: AtomicU8,
    pressed: AtomicU8,
    active: AtomicBool,
    maximized: AtomicBool,
    dark: AtomicBool,
    /// The app's name: what it opened with, then the phone's own word for it.
    label: Mutex<String>,
    /// The phone's name, and the title bar's "USB · Galaxy S25" made of it and the way there now.
    phone_name: String,
    device: Mutex<String>,
    message: Mutex<Option<String>>,
    render: Mutex<Option<Sender<RenderMsg>>>,
    /// A Linux window: its ✕ asks the app, and the window goes when the X window does.
    linux: bool,
    /// When the ✕ last asked a Linux app to close its window; a second ✕ soon after closes it here.
    asked_close: Mutex<Option<Instant>>,
    /// The ✕'s question is up (Ui::ask_to_close).
    asking: AtomicBool,
    /// What would destroy the window while it is inside a loop of Windows' own
    /// — that question, a menu, a drag carried out of it — is never done from
    /// under it: WM_APP_GONE, WM_APP_CLOSE or WM_CLOSE waits here until the
    /// loop has ended (Ui::hold).
    held: AtomicU32,
    /// Said under the bar for a while: where the sound went, how a drop goes.
    note: Mutex<Option<String>>,
    /// Counts the notes, so a note's fading never takes the next one with it.
    note_seq: AtomicU64,
    /// Full screen: no frame and no title bar, the picture the whole screen.
    /// Set before the frame changes, which asks the window about it.
    full_screen: AtomicBool,
    /// While full screen: the window as it was, to go back to.
    windowed: Mutex<Option<Windowed>>,
    /// The full-screen bar: how far down it is (0 to 100), whether it is
    /// coming down or going up, and whether it is due to go up (HIDE_TIMER).
    top_bar: AtomicU8,
    top_bar_down: AtomicBool,
    top_bar_leaving: AtomicBool,
    /// More's menu or the sound menu is open: the full-screen bar stays until it closes.
    menu_open: AtomicBool,
    /// Its phone's Mute is on (sound.rs): the bar's speaker is crossed out.
    muted: AtomicBool,
    /// The app has a drag under way that may leave the window (link.rs, `dragging`).
    phone_drag: AtomicBool,
    /// What the phone says a drag it handed over carries, for the window's own thread.
    dragged: Mutex<Option<Option<Offer>>>,
    /// Its game controls (apps/game): an Android app's, or those of whichever
    /// app is in front on the phone's own screen.
    game: Option<Arc<game::Session>>,
    /// The phone was told the window is in front (its focus), and no blur since:
    /// set after the focus goes, so no controller's report reaches the phone ahead of it.
    front: AtomicBool,
    /// What a window of the phone's own screen has besides (screen.rs); None in an app's.
    phone: Option<screen::Shown>,
}

/// A full-screen window as it was before: its style, where it was, and
/// whether it was maximised (it is restored first, and maximised again after).
struct Windowed {
    style: isize,
    rect: RECT,
    maximized: bool,
}

impl Shared {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd.load(Ordering::SeqCst) as *mut core::ffi::c_void)
    }

    fn scale(&self) -> f32 {
        self.scale_milli.load(Ordering::SeqCst) as f32 / 1000.0
    }

    fn send(&self, bytes: Vec<u8>) {
        self.link.send(bytes);
    }

    /// It shows its app: it has, and says nothing in its place. One whose
    /// phone stopped answering says so instead, and the phone has the app back.
    fn shows_app(&self) -> bool {
        self.link.is_live() && self.message.lock().unwrap().is_none()
    }

    fn repaint(&self) {
        if let Some(tx) = self.render.lock().unwrap().as_ref() {
            let _ = tx.send(RenderMsg::Repaint);
        }
    }

    /// The window's own thread gives it the shape the phone's screen has (Ui::take_shape).
    fn take_shape(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), screen::WM_APP_SCREEN, WPARAM(0), LPARAM(0));
        }
    }

    fn say(&self, text: Option<String>) {
        *self.message.lock().unwrap() = text;
        self.repaint();
    }

    /// The window's name, in its title bar and on its taskbar button.
    fn retitle(&self, name: &str) {
        if name.is_empty() {
            return;
        }
        {
            let mut label = self.label.lock().unwrap();
            if *label == name {
                return;
            }
            *label = name.to_string();
        }
        // In a window of the phone's own screen the name is the phone's, not its game's.
        if let Some(g) = self.game.as_ref().filter(|_| self.phone.is_none()) {
            g.named(name);
        }
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = SetWindowTextW(self.hwnd(), PCWSTR(wide.as_ptr()));
            // The taskbar's properties are the window thread's to change.
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_NAMED, WPARAM(0), LPARAM(0));
        }
        self.repaint();
    }

    /// The title bar's height: none, full screen.
    fn bar_height(&self) -> i32 {
        if self.full_screen.load(Ordering::SeqCst) {
            0
        } else {
            frame::height(self.scale())
        }
    }

    /// The part of the window the phone's display fills: the client area under the bar.
    fn area(&self) -> (u32, u32) {
        let (w, h) = *self.client.lock().unwrap();
        (w, h.saturating_sub(self.bar_height() as u32))
    }

    /// What the display should be for the window as it is now: for an
    /// Android app, at the density that makes a wide one a tablet's size.
    fn wanted(&self) -> DisplaySize {
        let (w, h) = self.area();
        if self.linux {
            DisplaySize::for_area(w, h, self.scale())
        } else {
            DisplaySize::for_app(w, h, self.scale())
        }
    }

    /// Ask the phone for the display the window wants, if it is not that already.
    fn ask_size(&self) {
        self.link.ask_size(self.wanted());
    }

    /// The picture's place on this computer's screen: the client area under
    /// the bar. None while the window is minimised, maximised or full screen.
    fn place(&self) -> Option<At> {
        let hwnd = self.hwnd();
        unsafe {
            if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() || self.full_screen.load(Ordering::SeqCst) {
                return None;
            }
            let mut at = POINT { x: 0, y: self.bar_height() };
            let (w, h) = self.area();
            (ClientToScreen(hwnd, &mut at).as_bool() && w > 0 && h > 0).then_some(At { x: at.x, y: at.y, w: w as i32, h: h as i32 })
        }
    }

    /// The phone hears the window again: the window's thread is told (WM_APP_BACK).
    fn is_back(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_BACK, WPARAM(0), LPARAM(0));
        }
    }

    /// Whether something is held in the window, or read for it, that has to end
    /// as the screen locks and to begin again after: Windows says so to those
    /// that ask, and a computer that slept wakes up at its lock screen.
    fn hears_of_the_lock(&self) -> bool {
        self.game.is_some() || self.phone.is_some()
    }

    /// The shape of the phone's own screen, once the phone has said it. An app has none.
    fn screen_shape(&self) -> Option<(u32, u32)> {
        self.phone.as_ref().and_then(|_| self.link.screen()).map(|s| s.shape())
    }

    /// Where the picture is in the client area: under the bar, and all of that
    /// for an app, whose display has the window's size — for the phone's own
    /// screen as much of it as its shape takes.
    fn picture_rect(&self) -> RECT {
        let ((w, h), bar) = (self.area(), self.bar_height());
        let (cw, ch) = self.phone.as_ref().map_or((0, 0), |p| *p.picture.lock().unwrap());
        let (x, y, pw, ph) = match self.screen_shape() {
            Some(shape) => shape::place_screen(shape, (cw, ch), w, h),
            None => shape::place(cw, ch, w, h),
        };
        RECT { left: x, top: bar + y, right: x + pw as i32, bottom: bar + y + ph as i32 }
    }

    /// A point in the window's client area as a point on the phone's display.
    fn to_display(&self, x: i32, y: i32) -> (u16, u16) {
        let r = self.picture_rect();
        self.link.to_display((x - r.left) as f64, (y - r.top) as f64, ((r.right - r.left) as u32, (r.bottom - r.top) as u32))
    }
}

/// What the link to the phone needs of the window, from the link's threads.
impl Surface for Shared {
    fn label(&self) -> String {
        self.label.lock().unwrap().clone()
    }

    fn wanted(&self) -> DisplaySize {
        Shared::wanted(self)
    }

    fn video(&self, flags: u8, pts: u64, data: Vec<u8>) {
        if let Some(tx) = self.render.lock().unwrap().as_ref() {
            let _ = tx.send(RenderMsg::Video(flags, pts, data, Instant::now()));
        }
    }

    fn format(&self, coded: (u32, u32), content: (u32, u32)) {
        if let Some(tx) = self.render.lock().unwrap().as_ref() {
            let _ = tx.send(RenderMsg::Format(coded, content));
        }
    }

    fn named(&self, name: &str) {
        // A window of the phone's own screen is called what this computer calls the phone.
        if self.phone.is_none() {
            self.retitle(name);
        }
    }

    fn say(&self, text: Option<String>) {
        Shared::say(self, text);
    }

    /// A new way to the phone: "Wi‑Fi · Galaxy S25" in the title bar.
    fn way(&self, via: &str) {
        *self.device.lock().unwrap() = link::way_line(&self.phone_name, via);
        self.repaint();
    }

    fn note(&self, text: Option<String>, busy: bool) {
        let seq = self.note_seq.fetch_add(1, Ordering::SeqCst) + 1;
        *self.note.lock().unwrap() = text;
        self.repaint();
        // Its fading is the window's own thread's timer.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_NOTE, WPARAM(busy as usize), LPARAM(seq as isize));
        }
    }

    fn gone(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_GONE, WPARAM(0), LPARAM(0));
        }
    }

    fn dragging(&self, on: bool) {
        self.phone_drag.store(on, Ordering::SeqCst);
    }

    fn dragged(&self, offer: Option<Offer>) {
        *self.dragged.lock().unwrap() = Some(offer);
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_DRAGGED, WPARAM(0), LPARAM(0));
        }
    }

    /// The phone's screen has this shape now. Before the first picture the
    /// window takes it at once. After that the picture's thread says when: with
    /// the first picture of the new shape in its hand, so that the window and
    /// what is in it turn together.
    fn screen(&self, screen: link::Screen) {
        let Some(p) = &self.phone else { return };
        let shown = *p.picture.lock().unwrap();
        if shown.0 == 0 {
            self.take_shape();
        } else if p.turning.load(Ordering::SeqCst) || !shape::shows(screen.shape(), shown) {
            p.turning.store(true, Ordering::SeqCst);
            if let Some(tx) = self.render.lock().unwrap().as_ref() {
                let _ = tx.send(RenderMsg::Turn);
            }
        }
        // Turned, its game has its other set of controls, or none (apps/game).
        if let Some(g) = &self.game {
            g.follow();
        }
    }

    fn front(&self, app: Option<link::App>) {
        if let Some(g) = &self.game {
            g.in_front(app);
        }
    }

    fn room(&self) -> link::Room {
        self.phone.as_ref().map(|p| *p.room.lock().unwrap()).unwrap_or_default()
    }

    fn dark(&self, on: bool, can: bool) {
        if let Some(p) = &self.phone {
            p.dark(on, can);
        }
    }

    fn launcher(&self, state: link::Launcher) {
        if let Some(p) = &self.phone {
            p.no_files.store(state == link::Launcher::Missing, Ordering::SeqCst);
        }
    }

    /// The last picture darkened, and a line on it (render_thread, by Link::is_lost).
    fn lost(&self) {
        if self.phone.is_some() {
            self.repaint();
        }
    }

    fn heard(&self) {
        self.repaint();
        self.is_back();
    }
}

/// What the window's game controls ask of it (apps/game), from their own threads.
impl game::Shell for Shared {
    /// The window's own thread takes the pointer and gives it back (WM_APP_GAME).
    fn capture(&self, on: bool) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_GAME, WPARAM(on as usize), LPARAM(0));
        }
    }

    fn game_note(&self, text: Option<String>, busy: bool) {
        Surface::note(self, text, busy);
    }

    /// The window's own thread puts the input method aside, or back (WM_APP_GAME_ON).
    fn controls(&self, on: bool) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_APP_GAME_ON, WPARAM(on as usize), LPARAM(0));
        }
    }

    fn bring_forward(&self) {
        let hwnd = self.hwnd();
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            if self.phone.is_some() {
                // Asked for from the editor, which is another program's (apps/game/apart.rs).
                screen::to_front(hwnd);
            } else {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// The picture, and its monitor's work area, in screen pixels.
    fn picture_frame(&self) -> Option<game::Frame> {
        let hwnd = self.hwnd();
        let r = self.picture_rect();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut at = POINT { x: r.left, y: r.top };
        unsafe {
            if !ClientToScreen(hwnd, &mut at).as_bool() {
                return None;
            }
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
                return None;
            }
            let r = info.rcWork;
            Some(game::Frame {
                x: at.x as f64,
                y: at.y as f64,
                w: w as f64,
                h: h as f64,
                screen: (r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64),
                scale: self.scale() as f64,
            })
        }
    }
}

enum RenderMsg {
    /// A piece of the picture, as the link has it, and when it came.
    Video(u8, u64, Vec<u8>, Instant),
    Format((u32, u32), (u32, u32)),
    /// The phone's own screen was turned: what comes from now on has its new shape.
    Turn,
    Repaint,
    Quit,
}

const CLASS: PCWSTR = w!("OpenAndroidDeXAppWindow");
/// WinUser.h's, which the windows crate files under its Controls module.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The phone said the app has gone; the window follows.
const WM_APP_GONE: u32 = WM_APP + 1;
/// A note was put up (wparam: busy, lparam: its number): the window times its fading.
const WM_APP_NOTE: u32 = WM_APP + 2;
/// The phone said what a drag handed over carries (Shared::dragged).
const WM_APP_DRAGGED: u32 = WM_APP + 3;
/// Its files are here, or failed: Windows' own drag carries them on.
const WM_APP_TAKEN: u32 = WM_APP + 4;
/// This app closes the window (Window::close), as it quits: nothing is asked, and the app goes back to the phone.
const WM_APP_CLOSE: u32 = WM_APP + 5;
/// The phone named the app (Shared::retitle): what a pin of the window is called follows.
const WM_APP_NAMED: u32 = WM_APP + 6;
/// Game controls want the pointer taken (wParam 1) or given back (0): from their thread (apps/game).
const WM_APP_GAME: u32 = WM_APP + 7;
/// Game controls came on (wParam 1) or went off (0): the input method is put aside meanwhile.
const WM_APP_GAME_ON: u32 = WM_APP + 8;
/// The phone answers again, or its connection is made again and the first picture on it is shown.
const WM_APP_BACK: u32 = WM_APP + 11;
/// While a game control's key is held, Windows' key state is asked about it this often (game::released).
const GAME_KEYS_TIMER: usize = 5;
/// After the screen is unlocked or the computer wakes: whether the window is in front is
/// looked at every 250 ms, this many times, until it is — Windows may give it the
/// foreground a moment after it says so, and send no WM_ACTIVATE for it.
const FRONT_TIMER: usize = 6;
const FRONT_TRIES: u8 = 20;
/// The window of the phone's own screen: Windows says several times that some
/// device came or went as one does, and this long after the last of them it is
/// in the list, or out of it, that is looked at for a controller (pads.rs).
const PADS_TIMER: usize = 8;
const PADS_SETTLE_MS: u32 = 1000;
/// The session is locked (WM_WTSSESSION_CHANGE): no window of this app is in front of anyone.
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
/// WinUser.h's: a session's change (WTSRegisterSessionNotification), and the screen locking and unlocking.
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
/// WinUser.h's: the computer going to sleep, and waking.
const PBT_APMSUSPEND: usize = 0x4;
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;

#[link(name = "wtsapi32")]
extern "system" {
    /// The window hears of the session locking (WM_WTSSESSION_CHANGE); `flags` 0 is this session only.
    fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(hwnd: HWND) -> i32;
}
const RESIZE_TIMER: usize = 1;
const NOTE_TIMER: usize = 2;
/// How long a resize must hold before the phone is asked for it: the phone
/// makes a new encoder for each size, and a drag passes through dozens.
const RESIZE_SETTLE_MS: u32 = 120;
/// …and the phone's own screen's window, where nobody pulls at it: maximised, snapped, moved with the keys.
const SETTLE_AT_ONCE_MS: u32 = 40;
/// WinUser.h's: the global data a file drop carries, which the windows crate has no name for.
const WM_COPYGLOBALDATA: u32 = 0x0049;
/// The full-screen bar slides a step each tick, and goes up when this one fires.
const SLIDE_TIMER: usize = 3;
const HIDE_TIMER: usize = 4;
const SLIDE_MS: u32 = 15;
const SLIDE_STEP: u8 = 20;
/// How near the top of the screen the pointer must come to bring the bar
/// down, in pixels; how far off it the pointer may stray before it goes back
/// up, in device-independent pixels; how long it stays once the pointer has
/// left it, and when the window has just gone full screen, to show where it is.
const TOP_EDGE_PX: i32 = 2;
const BAR_NEAR_DIP: f32 = 24.0;
const BAR_STAYS_MS: u32 = 600;
const BAR_ON_ARRIVAL_MS: u32 = 2000;
/// More's menu.
const MENU_FULL_SCREEN: usize = 1;
/// More's "Use phone as touchpad" (apps/pad.rs).
const MENU_TOUCHPAD: usize = 2;
/// More's Copy and Paste: the app's own keys for them.
const MENU_COPY: usize = 3;
const MENU_PASTE: usize = 4;
/// More's Phone size and Tablet size (shape.rs): one after the other, a radio pair.
const MENU_PHONE: usize = 5;
const MENU_TABLET: usize = 6;
/// Game controls on and off (F8), and their editor (apps/game).
const MENU_GAME: usize = 7;
const MENU_GAME_SETUP: usize = 8;
/// More's "Use phone as game controller" (apps/controller.rs).
const MENU_CONTROLLER: usize = 9;
/// VK_F8: game controls on and off.
const VK_F8_CODE: u32 = 0x77;

/// Open a window for `spec`; it runs until it is closed. The window shows
/// at once, with the app's icon and name, and the picture follows.
pub fn open(spec: Spec, host: Arc<dyn Host>) -> Result<Arc<Window>, String> {
    make(spec, None, host)
}

/// Open a window of the phone's own screen (screen.rs); it runs until it is
/// closed, and closing it closes nothing on the phone.
pub fn open_screen(screen: ScreenSpec, host: Arc<dyn Host>) -> Result<Arc<Window>, String> {
    let spec = Spec {
        id: screen.id,
        serial: screen.serial.clone(),
        socket: screen.socket.clone(),
        pkg: String::new(),
        activity: None,
        label: if screen.name.is_empty() { "Phone".into() } else { screen.name.clone() },
        device: String::new(),
        icon_png: screen.icon_png.clone(),
        relaunch: None,
        relaunch_icon: None,
        cascade: 0,
        linux: None,
        size: None,
        shape: None,
        direct: screen.direct,
        via: screen.via,
        clicked: screen.clicked,
        notif: None,
        game: screen.game.clone(),
    };
    make(spec, Some(screen), host)
}

/// The window for `spec`: an app's, or the phone's own `screen`.
fn make(spec: Spec, screen: Option<ScreenSpec>, host: Arc<dyn Host>) -> Result<Arc<Window>, String> {
    let (tx, rx) = mpsc::channel::<Result<Arc<Window>, String>>();
    let name = if screen.is_some() { "phone-window".to_string() } else { format!("app-window-{}", spec.pkg) };
    // Whichever comes first: the window's thread starting on it, or this
    // giving up on it. One made after would be no one's, and the open asked
    // for again beside it.
    let begun = Arc::new(AtomicBool::new(false));
    let starting = begun.clone();
    thread::Builder::new()
        .name(name)
        .spawn(move || {
            if !starting.swap(true, Ordering::SeqCst) {
                ui_thread(spec, screen, host, tx);
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(opened) => opened,
        Err(_) if !begun.swap(true, Ordering::SeqCst) => Err("the window did not open".to_string()),
        // Being made as this gave up: it is moments away.
        Err(_) => rx.recv().map_err(|_| "the window did not open".to_string())?,
    }
}

struct Geometry {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
    client: (u32, u32),
    /// It opens maximised: its app's last window closed so, or was a tablet's
    /// size that this screen would make a phone's (shape::opening).
    max: bool,
}

/// A window on the screen the pointer is on — the one the click that opened
/// it was made on — at that screen's scale, cascaded from the windows already
/// open: as its app's last window closed (shape.rs), a phone's shape the
/// first time, or the size a Linux window asked for.
fn geometry(cascade: u32, size: Option<(u32, u32)>, kept: Option<shape::Shape>) -> Geometry {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let dpi = dx.max(96);
        let scale = dpi as f32 / 96.0;
        let bar = frame::height(scale);
        // In points: the screen's free part, and the picture.
        let s = scale as f64;
        let room = ((work.right - work.left) as f64 / s, (work.bottom - work.top) as f64 / s);
        let (vw, vh, max) = match size {
            // A Linux window asked for its size, in pixels.
            Some((w, h)) => {
                let (w, h) = shape::fit((w.max(160) as f64 / s, h.max(120) as f64 / s), room, frame::HEIGHT_DIP as f64);
                (w, h, false)
            }
            None => shape::opening(kept, room, frame::HEIGHT_DIP as f64),
        };
        let client_w = ((vw * s).round() as i32) & !1;
        let client_h = (((vh * s).round() as i32) & !1) + bar;
        let (side, bottom) = borders(dpi);
        let w = client_w + 2 * side;
        let h = client_h + bottom;
        let step = ((28.0 * scale) as i32) * (cascade % 8) as i32;
        let x = work.left + ((work.right - work.left) - w) / 2 + step;
        let y = work.top + ((work.bottom - work.top) - h) / 2 + step / 2;
        // Cascaded, but kept on the screen: a window as large as it, kept so, is where it fits.
        let x = x.min(work.right - w).max(work.left);
        let y = y.min(work.bottom - h).max(work.top);
        Geometry { x, y, w, h, scale, client: (client_w as u32, client_h as u32), max }
    }
}

/// The borders Windows adds around a window's client area at `dpi`: each
/// side's and the bottom's. The bar replaces its caption and top edge
/// (`WM_NCCALCSIZE`), so there is none at the top.
fn borders(dpi: u32) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 100, bottom: 100 };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW, dpi);
    }
    (-r.left, r.bottom - 100)
}

fn dark_mode() -> bool {
    unsafe {
        let mut value = 1u32;
        let mut size = 4u32;
        let ok = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        );
        ok.is_ok() && value == 0
    }
}

/// The window's popup menus dark when the system is. Windows has no public
/// switch for it: uxtheme's AllowDarkModeForWindow and FlushMenuThemes are
/// exported by ordinal only (133 and 136, the same since Windows 10 1809),
/// and the process-wide half is already done — tao allows dark menus for the
/// app's own windows. Where either is missing the menu is simply light.
fn dark_menus(hwnd: HWND, dark: bool) {
    type Allow = unsafe extern "system" fn(HWND, bool) -> bool;
    type Flush = unsafe extern "system" fn();
    static UXTHEME: std::sync::OnceLock<(Option<Allow>, Option<Flush>)> = std::sync::OnceLock::new();
    let (allow, flush) = *UXTHEME.get_or_init(|| unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return (None, None) };
        let allow = GetProcAddress(uxtheme, PCSTR(133 as *const u8)).map(|f| std::mem::transmute::<_, Allow>(f));
        let flush = GetProcAddress(uxtheme, PCSTR(136 as *const u8)).map(|f| std::mem::transmute::<_, Flush>(f));
        (allow, flush)
    });
    unsafe {
        if let Some(allow) = allow {
            allow(hwnd, dark);
        }
        if let Some(flush) = flush {
            flush();
        }
    }
}

fn register_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: HINSTANCE(instance.0),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

/// A thread that carries the phone's screen here, or the hand on it: before
/// whatever else this computer is busy with (link.rs), and at the processor's
/// full speed. Windows would run it slowly to save power while the person
/// works in another window, and the phone's picture is watched then too.
pub fn urgent() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let full_speed = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let size = std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32;
        let _ = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, &full_speed as *const _ as *const _, size);
    }
}

/// The window's own thread: makes it, then runs its message loop until it is destroyed.
fn ui_thread(spec: Spec, screen: Option<ScreenSpec>, host: Arc<dyn Host>, opened: Sender<Result<Arc<Window>, String>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // OLE as well: a drag carried out of the window is Windows' own drag, from this thread.
        let _ = OleInitialize(None);
        if screen.is_some() {
            // Its program may have no other window, and then nobody has said
            // either of these: that the window looks after its own size on each
            // screen, and that its menus may be dark.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            screen::allow_dark_menus();
        }
    }
    register_class();
    let geo = match &screen {
        Some(screen) => screen::geometry(screen),
        None => geometry(spec.cascade, spec.size, spec.shape),
    };
    let (link, out_rx) = Link::new(spec.clicked, host);
    let shared = Arc::new(Shared {
        link,
        hwnd: AtomicIsize::new(0),
        client: Mutex::new(geo.client),
        scale_milli: AtomicU32::new((geo.scale * 1000.0) as u32),
        hover: AtomicU8::new(0),
        pressed: AtomicU8::new(0),
        active: AtomicBool::new(true),
        maximized: AtomicBool::new(false),
        dark: AtomicBool::new(dark_mode()),
        label: Mutex::new(spec.label.clone()),
        // How this window reaches the phone, and the phone: "USB · Galaxy S25".
        phone_name: spec.device.clone(),
        device: Mutex::new(link::way_line(&spec.device, spec.via)),
        message: Mutex::new(Some(match &screen {
            // The phone's name stands above it.
            Some(_) => "Opening…".to_string(),
            None => format!("Opening on {}…", if spec.device.is_empty() { "your phone" } else { &spec.device }),
        })),
        render: Mutex::new(None),
        linux: spec.linux.is_some(),
        asked_close: Mutex::new(None),
        asking: AtomicBool::new(false),
        held: AtomicU32::new(0),
        note: Mutex::new(None),
        note_seq: AtomicU64::new(0),
        full_screen: AtomicBool::new(false),
        windowed: Mutex::new(None),
        top_bar: AtomicU8::new(0),
        top_bar_down: AtomicBool::new(false),
        top_bar_leaving: AtomicBool::new(false),
        menu_open: AtomicBool::new(false),
        muted: AtomicBool::new(false),
        phone_drag: AtomicBool::new(false),
        dragged: Mutex::new(None),
        game: spec.game.clone(),
        front: AtomicBool::new(false),
        phone: screen.as_ref().map(|_| screen::Shown::new(&geo)),
    });
    if let Some(g) = &shared.game {
        g.attach(shared.link.clone(), shared.clone());
    }
    let state = Box::new(Ui {
        shared: shared.clone(),
        buttons: 0,
        tracking: false,
        nc_tracking: false,
        keys_down: HashSet::new(),
        swallow_char: false,
        high_surrogate: None,
        last_y: 0,
        esc_held: false,
        render_thread: None,
        props: None,
        pinnable: false,
        note_fades: 0,
        out: Out::No,
        taking: None,
        game_keys: HashMap::new(),
        game_vks: HashMap::new(),
        xbuttons: 0,
        front_tries: 0,
        ime_aside: None,
        captured: false,
        captured_from: POINT::default(),
        wheel: 0.0,
        phone: screen.as_ref().map(|s| screen::Phone::new(s, &geo)),
    });
    let state_ptr = Box::into_raw(state);
    let title: Vec<u16> = spec.label.encode_utf16().chain(std::iter::once(0)).collect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            geo.x,
            geo.y,
            geo.w,
            geo.h,
            None,
            None,
            None,
            Some(state_ptr as *const core::ffi::c_void),
        )
    };
    let hwnd = match hwnd {
        Ok(h) => h,
        Err(e) => {
            unsafe { drop(Box::from_raw(state_ptr)) };
            let _ = opened.send(Err(format!("the window could not be made: {e}")));
            return;
        }
    };
    shared.hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        let dark: i32 = shared.dark.load(Ordering::SeqCst) as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const _, 4);
        // The client area becomes the whole window less its side and bottom borders (WM_NCCALCSIZE).
        // Without taking the keyboard: that is for when it is shown.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        *shared.client.lock().unwrap() = ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        shared.scale_milli.store((scale * 1000.0) as u32, Ordering::SeqCst);
        if let Some(png) = &spec.icon_png {
            set_icons(hwnd, png);
        }
        (*state_ptr).props = if screen.is_some() { screen::taskbar_identity(hwnd) } else { taskbar_identity(hwnd, &spec) };
        (*state_ptr).pinnable = spec.relaunch.is_some();
        // The screen locking is as the window losing the keyboard (game controls, and a controller).
        if shared.hears_of_the_lock() {
            WTSRegisterSessionNotification(hwnd, 0);
        }
        // Files from Explorer go to the phone. Let through even to an app run
        // as administrator, which Windows would otherwise keep Explorer's drop from.
        DragAcceptFiles(hwnd, true);
        for m in [WM_DROPFILES, WM_COPYDATA, WM_COPYGLOBALDATA] {
            let _ = ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, None);
        }
    }

    // the picture
    let (render_tx, render_rx) = mpsc::channel::<RenderMsg>();
    *shared.render.lock().unwrap() = Some(render_tx);
    {
        let shared = shared.clone();
        let icon = spec.icon_png.clone();
        let t = thread::Builder::new()
            .name(if screen.is_some() { "phone-picture".to_string() } else { format!("app-picture-{}", spec.pkg) })
            .spawn(move || render_thread(shared, render_rx, icon));
        unsafe { (*state_ptr).render_thread = t.ok() };
    }

    // Maximised before the phone is asked for its display, which is then the
    // maximised window's: one display, not a phone's shape and a resize after.
    if geo.max {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
    }

    // the phone
    if let Some(screen) = &screen {
        link::start_screen(shared.link.clone(), shared.clone(), screen, out_rx);
    } else {
        let net = NetSpec {
            serial: spec.serial.clone(),
            socket: spec.socket.clone(),
            pkg: spec.pkg.clone(),
            activity: spec.activity.clone(),
            linux: spec.linux,
            direct: spec.direct,
            via: spec.via,
            notif: spec.notif.clone(),
        };
        link::start(shared.link.clone(), shared.clone(), net, out_rx);
    }

    unsafe {
        if screen.is_some() {
            (*state_ptr).phone_opened(hwnd);
        } else {
            if !geo.max {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    let window = Arc::new(Window {
        id: spec.id,
        pkg: spec.pkg.clone(),
        label: spec.label.clone(),
        linux: spec.linux,
        shared: shared.clone(),
    });
    let _ = opened.send(Ok(window));

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // AltGr's left Ctrl (scan 0x1D, not extended, right Alt at its time next), seen here
            // rather than in the window's procedure: a look at the queue delivers messages sent to
            // the window, which must never come into it while it is handling a key.
            let altgr = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) && (msg.lParam.0 >> 16) & 0x1FF == 0x1D && altgr_follows(msg.time);
            ALTGR_CTRL.set(altgr);
            // A key game controls take is never translated: no character typed
            // into the app (repeats included), no dead key left waiting for the next.
            let game_key = !altgr
                && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                && msg.hwnd == hwnd
                && shared.game.as_ref().is_some_and(|g| {
                    let (scan, extended) = (((msg.lParam.0 >> 16) & 0xFF) as u16, (msg.lParam.0 >> 24) & 1 == 1);
                    g.is_on() && game::keys::from_windows(scan, extended).is_some_and(|k| g.takes(GameInput::Key(k)))
                });
            if !game_key {
                let _ = TranslateMessage(&msg);
            }
            DispatchMessageW(&msg);
            ALTGR_CTRL.set(false);
        }
    }
    shared.link.event(Event::Closed);
}

/// A QueryPerformanceCounter time as this computer's clock has it (link::now_us).
fn qpc_to_us(qpc: i64) -> i64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut now, mut freq) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    let here = link::now_us();
    here - ((now - qpc) as i128 * 1_000_000 / freq.max(1) as i128) as i64
}

/// The window's icon, big and small, from the app's own.
fn set_icons(hwnd: HWND, png: &[u8]) {
    unsafe {
        for (which, px) in [(ICON_BIG, 0), (ICON_SMALL, 0)] {
            if let Ok(icon) = CreateIconFromResourceEx(png, true, 0x0003_0000, px, px, LR_DEFAULTCOLOR) {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}

/// A taskbar button of its own for the app, and what pinning it starts again.
fn taskbar_identity(hwnd: HWND, spec: &Spec) -> Option<IPropertyStore> {
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
        PKEY_AppUserModel_RelaunchIconResource,
    };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let id = app_user_model_id(&spec.pkg);
        store.SetValue(&PKEY_AppUserModel_ID, &lpwstr(&id)).ok()?;
        if let Some(cmd) = &spec.relaunch {
            let _ = store.SetValue(&PKEY_AppUserModel_RelaunchCommand, &lpwstr(cmd));
            let _ = store.SetValue(&PKEY_AppUserModel_RelaunchDisplayNameResource, &lpwstr(&spec.label));
            if let Some(icon) = &spec.relaunch_icon {
                let _ = store.SetValue(&PKEY_AppUserModel_RelaunchIconResource, &lpwstr(icon));
            }
        }
        let _ = store.Commit();
        Some(store)
    }
}

/// What a pin of the window is called: the app's name, once its phone has said it.
fn set_relaunch_name(store: &IPropertyStore, label: &str) {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_RelaunchDisplayNameResource;
    unsafe {
        let _ = store.SetValue(&PKEY_AppUserModel_RelaunchDisplayNameResource, &lpwstr(label));
        let _ = store.Commit();
    }
}

/// Windows asks that a window's AppUserModel properties be cleared before it goes.
fn clear_identity(store: &IPropertyStore) {
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_PreventPinning, PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    unsafe {
        let empty = PROPVARIANT::default();
        for key in [
            &PKEY_AppUserModel_ID,
            &PKEY_AppUserModel_PreventPinning,
            &PKEY_AppUserModel_RelaunchCommand,
            &PKEY_AppUserModel_RelaunchDisplayNameResource,
            &PKEY_AppUserModel_RelaunchIconResource,
        ] {
            let _ = store.SetValue(key, &empty);
        }
        let _ = store.Commit();
    }
}

/// One phone app's id on the taskbar: the same app from any phone is one button.
pub fn app_user_model_id(pkg: &str) -> String {
    let clean: String = pkg.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let id = format!("CCRSTech.OpenAndroidDeX.App.{clean}");
    id.chars().take(128).collect()
}

/// A VT_LPWSTR PROPVARIANT, which the AppUserModel keys require (a BSTR is refused).
fn lpwstr(s: &str) -> windows::Win32::System::Com::StructuredStorage::PROPVARIANT {
    use windows::Win32::System::Com::CoTaskMemAlloc;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Variant::VT_LPWSTR;
    let wide: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mem = CoTaskMemAlloc(wide.len() * 2) as *mut u16;
        if mem.is_null() {
            return PROPVARIANT::default();
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), mem, wide.len());
        let mut pv = PROPVARIANT::default();
        let inner = &mut pv.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(mem);
        pv
    }
}

// ── the window's messages ──

struct Ui {
    shared: Arc<Shared>,
    /// Mouse buttons held in the picture, as MotionEvent.BUTTON_* bits.
    buttons: u8,
    tracking: bool,
    nc_tracking: bool,
    /// Keys sent to the phone as keys, so their release goes too.
    keys_down: HashSet<u32>,
    /// The key just sent as a key also makes a WM_CHAR, which is not text.
    swallow_char: bool,
    high_surrogate: Option<u16>,
    /// Where the pointer last was, down the client area: leaving a full-screen
    /// window over its top (onto a screen above) brings the bar down.
    last_y: i32,
    /// Esc took the window out of full screen: its repeats go nowhere either.
    esc_held: bool,
    render_thread: Option<thread::JoinHandle<()>>,
    props: Option<IPropertyStore>,
    /// It can be pinned (it has a relaunch command): its relaunch name follows the app's.
    pinnable: bool,
    /// The note the fade timer is running for, by its number.
    note_fades: u64,
    /// A drag of the app's carried out of the window, as far as it has got.
    out: Out,
    /// …and its files, on their way here before Windows' drag can carry them.
    taking: Option<(Offer, Arc<Taking>)>,
    /// Keys handed to the game controls, by scan code (0xE0nn extended): their
    /// let-go goes there too. With each, whether Windows' key state has said it
    /// is down (game::released), and the virtual key to ask it by.
    game_keys: HashMap<u16, bool>,
    game_vks: HashMap<u16, u32>,
    /// Side buttons held for the controls: the capture is the window's until both are let go.
    xbuttons: u8,
    /// FRONT_TIMER's looks so far.
    front_tries: u8,
    /// The input method's context, put aside while game controls are on (WM_APP_GAME_ON).
    ime_aside: Option<HIMC>,
    /// The pointer is taken for a look area (game controls), and where it was before.
    captured: bool,
    captured_from: POINT,
    /// The wheel, added up into notches for a control bound to it.
    wheel: f32,
    /// What a window of the phone's own screen keeps besides (screen.rs); None in an app's.
    phone: Option<screen::Phone>,
}

/// A drag of the app's carried out of the window, as far as it has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Out {
    No,
    /// The pointer left with it: the phone is asked what it carries, the button still held.
    Asked,
    /// Its files are coming here, the button still held.
    Taking,
    /// The button was let go before the phone had answered: its files go to Downloads.
    LetGo,
    /// Windows' own drag has it.
    Dragging,
    /// The phone had nothing to hand over: not asked again until the next press.
    Refused,
}

/// What the ✕'s question came to (Ui::ask_to_close).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answered {
    /// The app went on the phone meanwhile: the window goes, telling the phone nothing.
    Gone,
    /// This app is quitting: the window goes, its app back on the phone.
    HandBack,
    /// OK: the window goes, and the app closes on the phone with it.
    End,
    /// Cancel: the window stays, its app with it.
    Keep,
}

/// What was `held` while the question was up has its way, whatever the
/// answer (Ui::hold); else the answer does, `ok` or not.
fn answered(held: u32, ok: bool) -> Answered {
    match held {
        WM_APP_GONE => Answered::Gone,
        WM_APP_CLOSE => Answered::HandBack,
        _ if ok => Answered::End,
        _ => Answered::Keep,
    }
}

/// Of two that would destroy the window, the one that has its way: the app gone
/// on the phone, then this app closing its windows, then a person's ✕.
fn weightier(held: u32, msg: u32) -> u32 {
    [WM_APP_GONE, WM_APP_CLOSE].into_iter().find(|m| [held, msg].contains(m)).unwrap_or(msg)
}

fn lo(l: LPARAM) -> i32 {
    (l.0 & 0xFFFF) as i16 as i32
}

fn hi(l: LPARAM) -> i32 {
    ((l.0 >> 16) & 0xFFFF) as i16 as i32
}

fn mods() -> Mods {
    unsafe {
        let down = |vk: u16| (GetKeyState(vk as i32) as u16 & 0x8000) != 0;
        let toggled = |vk: u16| (GetKeyState(vk as i32) & 1) != 0;
        let ctrl = down(VK_CONTROL.0);
        let alt = down(VK_MENU.0);
        Mods {
            shift: down(VK_SHIFT.0),
            ctrl,
            alt,
            altgr: ctrl && down(VK_RMENU.0),
            win: down(VK_LWIN.0) || down(VK_RWIN.0),
            caps: toggled(VK_CAPITAL.0),
            num: toggled(VK_NUMLOCK.0),
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ui;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        if msg == WM_NCDESTROY {
            let ui = &*ptr;
            if ui.shared.hears_of_the_lock() {
                WTSUnRegisterSessionNotification(hwnd);
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            return LRESULT(0);
        }
        (*ptr).handle(hwnd, msg, wp, lp)
    }
}

/// Whether a key is down now, as Windows' own key state has it — not as the
/// window's messages say, which miss a release that went to the lock screen,
/// a menu, or the other Shift.
fn key_is_down(vk: u32) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

thread_local! {
    /// The key message being handled is AltGr's left Ctrl, as the window's loop saw it.
    static ALTGR_CTRL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the message waiting after one sent at `time` is right Alt's, sent
/// at that time too: that left Ctrl is AltGr's (game::keys::altgr_ctrl). Only
/// from the window's loop, never its procedure (a look delivers sent messages).
fn altgr_follows(time: u32) -> bool {
    unsafe {
        let mut next = MSG::default();
        PeekMessageW(&mut next, None, 0, 0, PM_NOREMOVE).as_bool()
            && game::keys::altgr_ctrl(next.message, next.wParam.0 as u32, next.lParam.0 as i64, next.time, time)
    }
}

/// The primary button is down now: Windows' drag starts only from a press.
fn left_button_down() -> bool {
    unsafe {
        // The physical button, which may be the right one for a left-handed mouse.
        let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0
    }
}

/// Windows' own drag of `paths` — the shell's data object for them, as
/// Explorer drags files — or of `text`, from where the pointer is, until it
/// is dropped. The shell's own drop source: the button let go drops, Esc cancels.
/// The window it came from takes no files meanwhile: let go of there again, a
/// drag is called off, and is not one more copy on the phone.
unsafe fn drag_out(hwnd: HWND, paths: &[PathBuf], text: Option<&str>) -> windows::core::Result<DROPEFFECT> {
    unsafe {
        let data: IDataObject = if paths.is_empty() {
            SHCreateDataObject(None, None, None::<&IDataObject>)?
        } else {
            super::clipboard::shell_data_object(paths)?
        };
        if let Some(text) = text {
            put_text(&data, text)?;
        }
        DragAcceptFiles(hwnd, false);
        let dropped = SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY);
        DragAcceptFiles(hwnd, true);
        dropped
    }
}

/// `text` on `data`, as the text a drop takes.
unsafe fn put_text(data: &IDataObject, text: &str) -> windows::core::Result<()> {
    unsafe {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(h);
        let format = FORMATETC {
            cfFormat: CF_UNICODETEXT.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: h },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        // The data object owns the memory from here.
        data.SetData(&format, &medium, true)
    }
}

/// Where the phone's sound can play, as the lines of `menu`: each choice by its
/// place in `items`, counted from `first`.
unsafe fn fill_sound_menu(menu: HMENU, items: &[sound::Item], first: usize) {
    for (i, item) in items.iter().enumerate() {
        match item {
            sound::Item::Separator => {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
            sound::Item::Choice { label, checked, enabled, .. } => {
                let mut flags = MF_STRING;
                if *checked {
                    flags |= MF_CHECKED;
                }
                if !*enabled {
                    flags |= MF_GRAYED;
                }
                // The menu keeps a copy of the text.
                let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = unsafe { AppendMenuW(menu, flags, first + i, PCWSTR(wide.as_ptr())) };
            }
        }
    }
}

/// A drag let go of before Windows' could carry it: its files into
/// Downloads, off the window's thread, and the window says where.
fn into_downloads(taking: Arc<Taking>, offer: Offer, say: fetch::Note) {
    thread::spawn(move || {
        let said = fetch::into_downloads(&taking, &offer);
        say(Some(said), false);
    });
}

/// One of DWM's window attributes that is a number.
fn set_dwm(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, value: i32) {
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, attribute, &value as *const i32 as *const _, 4);
    }
}

/// The window over the whole of a screen: the one `near` (a rectangle Windows
/// suggests) is mostly on, else the one the window is on.
fn fill_screen(hwnd: HWND, near: Option<&RECT>) {
    unsafe {
        let monitor = match near {
            Some(r) => MonitorFromRect(r, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
        };
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let m = info.rcMonitor;
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), m.left, m.top, m.right - m.left, m.bottom - m.top,
            SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
    }
}

impl Ui {
    fn bar_height(&self) -> i32 {
        self.shared.bar_height()
    }

    fn full_screen(&self) -> bool {
        self.shared.full_screen.load(Ordering::SeqCst)
    }

    fn width(&self) -> i32 {
        self.shared.client.lock().unwrap().0 as i32
    }

    /// How long its size and place must hold before they count: a person who
    /// pulls at it goes through dozens, anything else that changes them is done
    /// in a few steps right after each other.
    fn settle_ms(&self) -> u32 {
        if self.phone.as_ref().is_some_and(|p| !p.held()) {
            SETTLE_AT_ONCE_MS
        } else {
            RESIZE_SETTLE_MS
        }
    }

    fn set_hover(&self, h: Hit) {
        if self.shared.hover.swap(h.code(), Ordering::SeqCst) != h.code() {
            self.shared.repaint();
        }
    }

    fn set_pressed(&self, h: Hit) {
        if self.shared.pressed.swap(h.code(), Ordering::SeqCst) != h.code() {
            self.shared.repaint();
        }
    }

    fn pointer(&self, x: i32, y: i32) {
        let (dx, dy) = self.shared.to_display(x, y);
        // Game controls: where the free pointer is; the phone hears no mouse.
        if let Some(g) = self.game_on() {
            if !self.captured {
                g.event(GameEvent::Pointer { x: dx, y: dy });
            }
            return;
        }
        self.shared.send(wire::pointer(self.buttons, dx, dy, mods().meta()));
    }

    // ── game controls (apps/game) ──

    /// The window's game controls, while they are on.
    fn game_on(&self) -> Option<Arc<game::Session>> {
        self.shared.game.as_ref().filter(|g| g.is_on()).cloned()
    }

    fn game_button_of(msg: u32) -> MouseButton {
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => MouseButton::Left,
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => MouseButton::Right,
            _ => MouseButton::Middle,
        }
    }

    /// A mouse button for game controls: a left click with the pointer free is
    /// a finger where it is (its Pointer went first); any other button, or any
    /// while the pointer is taken, its control's if it has one, else nothing.
    fn game_button(&self, g: &game::Session, button: MouseButton, down: bool) {
        let input = GameInput::Mouse(button);
        if (button == MouseButton::Left && !g.captured()) || g.captured() || g.takes(input) {
            g.event(GameEvent::Input { input, down });
        }
    }

    /// The wheel, `notches` up, while game controls are on: a control's tap for
    /// each whole notch, if one has the wheel; nothing reaches the app either way.
    fn game_wheel(&mut self, notches: f32) {
        let Some(g) = self.game_on() else { return };
        self.wheel += notches;
        while self.wheel.abs() >= 1.0 {
            let input = GameInput::Wheel(if self.wheel > 0.0 { WheelWay::Up } else { WheelWay::Down });
            self.wheel -= self.wheel.signum();
            if g.takes(input) {
                g.event(GameEvent::Input { input, down: true });
                g.event(GameEvent::Input { input, down: false });
            }
        }
    }

    /// A key down for game controls: F8 alone turns them on and off; while
    /// they are on, Esc gives back a taken mouse, and a key a control has is
    /// that control's — by its scan code, the key's place — once however long
    /// it is held. True if it was theirs.
    fn game_key_down(&mut self, hwnd: HWND, vk: u32, lp: LPARAM) -> bool {
        let Some(g) = self.shared.game.clone() else { return false };
        let scan = ((lp.0 >> 16) & 0xFF) as u16;
        let extended = (lp.0 >> 24) & 1 == 1;
        let repeat = (lp.0 >> 30) & 1 == 1;
        let code = if extended { 0xE000 | scan } else { scan };
        if self.game_keys.contains_key(&code) {
            return true; // its repeat
        }
        let m = mods();
        if m.win {
            return false; // the Windows key's shortcuts are Windows'
        }
        // F8 is the controls' only where this game has them set up (else the app's), and then never reaches the app.
        if vk == VK_F8_CODE && g.shortcut_is_ours() {
            if !repeat {
                g.toggle();
            }
            return true;
        }
        // A key that went to the phone before the controls came on lets go there too.
        if !g.is_on() || self.keys_down.contains(&vk) {
            return false;
        }
        // AltGr comes as left Ctrl and then right Alt, at one time: that left Ctrl is nobody's press.
        if scan == 0x1D && !extended && ALTGR_CTRL.get() {
            return false;
        }
        let Some(k) = game::keys::from_windows(scan, extended) else { return false };
        let input = GameInput::Key(k);
        if (k == game::keys::ESCAPE && g.captured()) || g.takes(input) {
            // Started with the first key held only: setting it again would start it over,
            // and keys coming one after another would keep it from ever firing.
            if self.game_keys.is_empty() {
                unsafe {
                    let _ = SetTimer(Some(hwnd), GAME_KEYS_TIMER, game::RECONCILE_EVERY.as_millis() as u32, None);
                }
            }
            // A key whose virtual key another shares is never asked about (keys.rs): only its own release lets it go.
            let state_vk = game::keys::windows_state_vk(scan, extended, vk);
            self.game_keys.insert(code, state_vk.is_some_and(key_is_down));
            if let Some(v) = state_vk {
                self.game_vks.insert(code, v);
            }
            if !repeat {
                g.event(GameEvent::Input { input, down: true });
            }
            return true;
        }
        false
    }

    /// A key's let-go: the game controls', if its press was (AltGr's left Ctrl never was).
    fn game_key_up(&mut self, lp: LPARAM) -> bool {
        let scan = ((lp.0 >> 16) & 0xFF) as u16;
        let extended = (lp.0 >> 24) & 1 == 1;
        let code = if extended { 0xE000 | scan } else { scan };
        if self.game_keys.remove(&code).is_none() {
            return false;
        }
        self.game_vks.remove(&code);
        self.game_let_go(code);
        true
    }

    /// A game key's let-go, to the controls, by its scan code (0xE0nn extended).
    fn game_let_go(&self, code: u16) {
        if let (Some(g), Some(k)) = (&self.shared.game, game::keys::from_windows(code & 0xFF, (code & 0xE000) != 0)) {
            g.event(GameEvent::Input { input: GameInput::Key(k), down: false });
        }
    }

    /// The controls' held keys checked against Windows' own key state, a few
    /// times a second while any is held (GAME_KEYS_TIMER): a key whose release
    /// went elsewhere — the lock screen, a menu, the other Shift — is let go.
    /// `all`: those Windows' state never showed down too (a menu has closed).
    fn reconcile(&mut self, hwnd: HWND, all: bool) {
        let vks = self.game_vks.clone();
        let mut up = game::released(&mut self.game_keys, |code| vks.get(&code).map(|vk| key_is_down(*vk)));
        if all {
            let unknown: Vec<u16> = self.game_keys.iter().filter(|(_, seen)| !**seen).map(|(k, _)| *k).collect();
            for k in &unknown {
                self.game_keys.remove(k);
            }
            up.extend(unknown);
        }
        for code in up {
            self.game_vks.remove(&code);
            log::info!("game: a held key's release never came; it is let go");
            self.game_let_go(code);
        }
        if self.game_keys.is_empty() {
            unsafe {
                let _ = KillTimer(Some(hwnd), GAME_KEYS_TIMER);
            }
        }
    }

    /// The window is the one the person uses again: the phone hears so before
    /// `front` is set, which lets a controller's report go to it (gamepad.rs).
    fn front_again(&mut self) {
        if self.shared.front.load(Ordering::SeqCst) {
            return;
        }
        self.shared.link.in_front();
        self.shared.send(wire::json(&json!({"t": "focus"})));
        self.shared.front.store(true, Ordering::SeqCst);
        if self.phone.is_some() {
            gamepad::in_front(true);
        }
    }

    /// The screen unlocked or the computer awake: in front again if the window
    /// is the foreground one — now, or within the next five seconds
    /// (FRONT_TIMER), as Windows may hand it the foreground a moment later.
    fn front_soon(&mut self, hwnd: HWND) {
        unsafe {
            if GetForegroundWindow() == hwnd {
                self.front_again();
                return;
            }
            self.front_tries = 0;
            let _ = SetTimer(Some(hwnd), FRONT_TIMER, 250, None);
        }
    }

    /// The window is not the one the person uses — another has the keyboard,
    /// the screen locked, the computer is going to sleep: everything held is let
    /// go on the phone, game controls' fingers and controllers included, and the
    /// mouse is given back.
    fn front_lost(&mut self, hwnd: HWND) {
        self.shared.front.store(false, Ordering::SeqCst);
        self.take_pointer(hwnd, false);
        self.game_keys.clear();
        self.game_vks.clear();
        unsafe {
            let _ = KillTimer(Some(hwnd), GAME_KEYS_TIMER);
        }
        if let Some(g) = &self.shared.game {
            g.blur();
        }
        for vk in self.keys_down.drain() {
            if let Some(code) = keys::android_code(vk, false) {
                self.shared.send(wire::key(false, 0, code, 0));
            }
        }
        self.shared.send(wire::json(&json!({"t": "blur"})));
        if self.phone.is_some() {
            gamepad::in_front(false);
        }
    }

    /// Game controls on: the input method put aside, so a key they have never
    /// starts a composition (a Japanese keyboard's 半角/全角 is the key under Esc);
    /// off: put back.
    fn game_ime(&mut self, hwnd: HWND, on: bool) {
        unsafe {
            if on && self.ime_aside.is_none() {
                self.ime_aside = Some(ImmAssociateContext(hwnd, HIMC::default()));
            } else if !on {
                if let Some(himc) = self.ime_aside.take() {
                    ImmAssociateContext(hwnd, himc);
                }
            }
        }
    }

    /// The picture's rectangle on screen, as far as it is on the window's
    /// screen: where a taken pointer is kept.
    fn picture_on_screen(&self, hwnd: HWND) -> RECT {
        let r = self.shared.picture_rect();
        let mut corners = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
        for p in &mut corners {
            unsafe {
                let _ = ClientToScreen(hwnd, p);
            }
        }
        let picture = (corners[0].x, corners[0].y, corners[1].x, corners[1].y);
        // Only the part on the window's screen: a middle past its edge is a point the pointer cannot be put
        // on, and every putting back would read as a move, a look that never stops.
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (left, top, right, bottom) = if unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool() {
            let m = info.rcMonitor;
            game::on_screen(picture, (m.left, m.top, m.right, m.bottom))
        } else {
            picture
        };
        RECT { left, top, right, bottom }
    }

    /// The pointer taken for looking around — captured, kept in the picture,
    /// hidden, put back in its middle after each move — or given back where it
    /// was. Once each way: hiding and showing the cursor are counted. Raw input
    /// would be finer; it is one registration for the whole process.
    fn take_pointer(&mut self, hwnd: HWND, on: bool) {
        if !on {
            self.give_pointer_back(true);
            return;
        }
        if self.captured {
            return;
        }
        unsafe {
            if GetForegroundWindow() != hwnd {
                // Only the window in front takes it, where Esc can reach it: the controls let go instead.
                if let Some(g) = &self.shared.game {
                    g.blur();
                }
                return;
            }
            self.captured = true;
            let _ = GetCursorPos(&mut self.captured_from);
            // Taken again by this window, it would be told it lost it (WM_CAPTURECHANGED).
            if GetCapture() != hwnd {
                SetCapture(hwnd);
            }
            self.clip_to_picture(hwnd);
            ShowCursor(false);
            log::info!("game: the mouse is taken for looking around");
        }
    }

    /// The pointer back where it was, shown and free. `release`: the capture
    /// too, unless a button holds it — not when another (a menu) has just taken it.
    fn give_pointer_back(&mut self, release: bool) {
        if !self.captured {
            return;
        }
        self.captured = false;
        unsafe {
            let _ = ClipCursor(None);
            ShowCursor(true);
            if release && self.buttons == 0 && self.xbuttons == 0 {
                let _ = ReleaseCapture();
            }
            let _ = SetCursorPos(self.captured_from.x, self.captured_from.y);
        }
        log::info!("game: the mouse is given back");
    }

    /// The taken pointer kept in the picture, wherever the picture is now, and put in its middle.
    fn clip_to_picture(&self, hwnd: HWND) {
        let r = self.picture_on_screen(hwnd);
        unsafe {
            let _ = ClipCursor(Some(&r));
            let _ = SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        }
    }

    /// A move of the taken pointer: its distance from the picture's middle, in
    /// points, and the pointer put back there. The move that putting back makes is nothing.
    fn captured_move(&mut self, hwnd: HWND, x: i32, y: i32) {
        let r = self.picture_on_screen(hwnd);
        let centre = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let mut p = POINT { x, y };
        unsafe {
            let _ = ClientToScreen(hwnd, &mut p);
        }
        if p.x == centre.x && p.y == centre.y {
            return;
        }
        if let Some(g) = self.game_on() {
            let s = self.shared.scale().max(0.5);
            g.event(GameEvent::Delta { dx: (p.x - centre.x) as f32 / s, dy: (p.y - centre.y) as f32 / s });
        }
        unsafe {
            let _ = SetCursorPos(centre.x, centre.y);
        }
    }

    // ── a drag of the app's, carried out of the window ──

    /// The pointer moved with a button held: true if that carries a drag of
    /// the app's out of the window — the phone is asked to hand it over, and
    /// the app sees no more of the press.
    fn carrying_out(&mut self, x: i32, y: i32) -> bool {
        // Game controls' fingers are never a drag carried out.
        if self.game_on().is_some() {
            return false;
        }
        match self.out {
            Out::Asked | Out::Taking | Out::LetGo | Out::Dragging => true,
            Out::No if self.buttons == 1 && self.shared.phone_drag.load(Ordering::SeqCst) && !self.on_picture(x, y) => {
                self.out = Out::Asked;
                self.shared.send(wire::json(&json!({"t": "dragOut"})));
                true
            }
            _ => false,
        }
    }

    /// Whether (`x`, `y`), in the client area, is on the picture.
    fn on_picture(&self, x: i32, y: i32) -> bool {
        let r = self.shared.picture_rect();
        x >= r.left && y >= r.top && x < r.right && y < r.bottom
    }

    /// What the phone says the drag it handed over carries: its files come
    /// here, then Windows' own drag carries them on (WM_APP_TAKEN) — text at
    /// once. Let go of already, its files go to Downloads instead.
    fn carry_out(&mut self, hwnd: HWND) {
        let Some(answer) = self.shared.dragged.lock().unwrap().take() else { return };
        let Some(offer) = answer else {
            // Nothing to carry: the press goes on in the app, and is not handed over again.
            self.out = match self.out {
                Out::Asked => Out::Refused,
                Out::LetGo => Out::No,
                other => other,
            };
            return;
        };
        let held = self.out == Out::Asked && left_button_down();
        if offer.files().next().is_none() {
            self.out = Out::No;
            let text = offer.items.iter().find_map(|i| i.text.clone()).unwrap_or_default();
            if held && !text.is_empty() {
                self.out = Out::Dragging;
                if let Err(e) = unsafe { drag_out(hwnd, &[], Some(&text)) } {
                    log::warn!("apps: text dragged out of {}: {e}", self.shared.label());
                }
                self.out = Out::No;
                self.outside_again(hwnd);
            }
            return;
        }
        let say = self.say();
        let taking = Taking::start(self.shared.link.route(), &offer, "drag", Some(say.clone()));
        if !held {
            self.out = Out::No;
            into_downloads(taking, offer, say);
            return;
        }
        self.out = Out::Taking;
        // When they are all here, or have failed, the window hears it.
        let (t, files, target) = (taking.clone(), offer.files().map(|(i, _)| i).collect::<Vec<_>>(), hwnd.0 as isize);
        thread::spawn(move || {
            for i in files {
                let _ = t.wait(i, Duration::from_secs(600));
            }
            // It says which, by where that is in memory: another drag may be out by now.
            let which = WPARAM(Arc::as_ptr(&t) as usize);
            unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut core::ffi::c_void)), WM_APP_TAKEN, which, LPARAM(0));
            }
        });
        self.taking = Some((offer, taking));
    }

    /// The files on their way for a drag go to Downloads, as they come.
    fn leave_to_downloads(&mut self) {
        self.out = Out::No;
        if let Some((offer, taking)) = self.taking.take() {
            into_downloads(taking, offer, self.say());
        }
    }

    /// The files of the drag `which` are here: Windows' own drag carries them
    /// on from where the pointer is — or, the button let go meanwhile, into
    /// Downloads.
    fn carry_on(&mut self, hwnd: HWND, which: usize) {
        if self.taking.as_ref().is_none_or(|(_, t)| Arc::as_ptr(t) as usize != which) {
            return;
        }
        if self.out != Out::Taking || !left_button_down() {
            self.leave_to_downloads();
            return;
        }
        let Some((offer, taking)) = self.taking.take() else { return };
        let say = self.say();
        let mut paths = Vec::new();
        for (i, item) in offer.files() {
            match taking.wait(i, Duration::ZERO) {
                Ok(p) => paths.push(p),
                Err(e) => say(Some(format!("{} couldn't be copied: {e}", fetch::short(&item.name))), false),
            }
        }
        if !paths.is_empty() {
            self.out = Out::Dragging;
            if let Err(e) = unsafe { drag_out(hwnd, &paths, None) } {
                log::warn!("apps: files dragged out of {}: {e}", self.shared.label());
            }
        }
        self.out = Out::No;
        self.outside_again(hwnd);
    }

    /// The window's note, as what takes files from the phone says it.
    fn say(&self) -> fetch::Note {
        let shared = self.shared.clone();
        Arc::new(move |text, busy| shared.note(text, busy))
    }

    /// One of the mouse's side buttons: the game controls', or Back and
    /// Forward, as a real mouse's are on Android. Let go, it is let go as both:
    /// the controls may have come on or gone off since it was pressed.
    fn side_button(&self, back: bool, down: bool) {
        let button = if back { MouseButton::Back } else { MouseButton::Forward };
        if let (true, Some(g)) = (down, self.game_on()) {
            self.game_button(&g, button, true);
            return;
        }
        if let (false, Some(g)) = (down, &self.shared.game) {
            self.game_button(g, button, false);
        }
        let code = if back { keys::code::BACK } else { keys::code::FORWARD };
        self.shared.send(wire::key(down, 0, code, 0));
    }

    fn key_tap(&self, code: u16) {
        self.shared.send(wire::key(true, 0, code, 0));
        self.shared.send(wire::key(false, 0, code, 0));
    }

    /// The Sound button's menu: where the phone's sound plays, Windows' own
    /// popup menu, under the button. Picking from it is the app's to carry
    /// out, off this thread; a note says how it went.
    fn sound_menu(&mut self, hwnd: HWND) {
        let host = self.shared.link.host().clone();
        let items = host.sound_menu();
        if items.is_empty() {
            return;
        }
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            fill_sound_menu(menu, &items, 1);
            dark_menus(hwnd, self.shared.dark.load(Ordering::SeqCst));
            // Under the button, right edges in line, as Windows' own title-bar menus open.
            let b = self.button_rect(Hit::Sound);
            let mut at = POINT { x: b.right, y: b.bottom };
            let _ = ClientToScreen(hwnd, &mut at);
            let flags = TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_NONOTIFY;
            self.shared.menu_open.store(true, Ordering::SeqCst);
            let picked = TrackPopupMenuEx(menu, flags.0, at.x, at.y, hwnd, None).0 as usize;
            self.shared.menu_open.store(false, Ordering::SeqCst);
            self.outside_again(hwnd);
            let _ = DestroyMenu(menu);
            self.after_menu(hwnd);
            // The menu's loop had the keyboard: a game key let go meanwhile is let go now.
            self.reconcile(hwnd, true);
            // The menu had the mouse: whatever was under it then is not hovered now.
            self.set_hover(Hit::None);
            if let Some(sound::Item::Choice { choice, enabled: true, .. }) = picked.checked_sub(1).and_then(|i| items.get(i)) {
                host.pick_sound(choice.clone(), self.shared.clone());
            }
        }
    }

    /// Paths dropped from Explorer, for the phone: let go on the picture, for
    /// the app there; on the title bar, for the phone's Download folder.
    fn dropped(&self, drop: HDROP) {
        let mut paths = Vec::new();
        let mut at = POINT::default();
        let in_client;
        unsafe {
            in_client = DragQueryPoint(drop, &mut at).as_bool();
            let count = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                paths.push(PathBuf::from(OsString::from_wide(&buf[..got.min(len)])));
            }
            DragFinish(drop);
        }
        if paths.is_empty() {
            return;
        }
        // Not on the app while game controls have the mouse, nor on the black beside a phone's picture: to Downloads.
        let on_app =
            in_client && self.on_picture(at.x, at.y) && self.bar_hit(at.x, at.y) == Hit::None && self.game_on().is_none();
        let on = on_app.then(|| {
            let (x, y) = self.shared.to_display(at.x, at.y);
            drops::On { key: self.shared.link.key().to_string(), x, y }
        });
        self.shared.link.host().dropped(paths, on, self.shared.clone());
    }

    fn toggle_full_screen(&mut self, hwnd: HWND) {
        if self.full_screen() {
            self.leave_full_screen(hwnd);
        } else {
            self.enter_full_screen(hwnd);
        }
    }

    /// The whole of the screen the window is on, with no frame and no title
    /// bar. A maximised window is restored first, so that Windows still knows
    /// it as the window it was, and maximised again after.
    fn enter_full_screen(&mut self, hwnd: HWND) {
        if self.full_screen() {
            return;
        }
        unsafe {
            // No animation through the states on the way.
            set_dwm(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 1);
            let maximized = IsZoomed(hwnd).as_bool();
            if maximized {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let mut rect = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rect);
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            *self.shared.windowed.lock().unwrap() = Some(Windowed { style, rect, maximized });
            self.shared.full_screen.store(true, Ordering::SeqCst);
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME).0 as isize));
            set_dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
            fill_screen(hwnd, None);
        }
        // What the pointer was over in the title bar is not in the new bar.
        self.set_hover(Hit::None);
        // Down for a moment, so the person sees where it is.
        self.top_bar_down(hwnd);
        self.top_bar_up_soon(hwnd, BAR_ON_ARRIVAL_MS);
    }

    /// Back to the window it was, where it was.
    fn leave_full_screen(&mut self, hwnd: HWND) {
        let Some(w) = self.shared.windowed.lock().unwrap().take() else { return };
        self.top_bar_up(hwnd, false);
        self.shared.full_screen.store(false, Ordering::SeqCst);
        unsafe {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, w.style);
            set_dwm(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT.0);
            let r = w.rect;
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOOWNERZORDER);
            if w.maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            set_dwm(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, 0);
        }
    }

    /// Whatever was to send the full-screen bar back up, does not.
    fn keep_top_bar(&self, hwnd: HWND) {
        unsafe {
            let _ = KillTimer(Some(hwnd), HIDE_TIMER);
        }
        self.shared.top_bar_leaving.store(false, Ordering::SeqCst);
    }

    /// The full-screen bar slides down, and stays.
    fn top_bar_down(&self, hwnd: HWND) {
        self.keep_top_bar(hwnd);
        if !self.shared.top_bar_down.swap(true, Ordering::SeqCst) {
            self.place_tips();
            unsafe {
                let _ = SetTimer(Some(hwnd), SLIDE_TIMER, SLIDE_MS, None);
            }
        }
    }

    /// The full-screen bar goes back up `ms` from now, unless that is called off first.
    fn top_bar_up_soon(&self, hwnd: HWND, ms: u32) {
        let s = &self.shared;
        if !s.top_bar_down.load(Ordering::SeqCst)
            || s.menu_open.load(Ordering::SeqCst)
            || s.top_bar_leaving.swap(true, Ordering::SeqCst)
        {
            return;
        }
        unsafe {
            let _ = SetTimer(Some(hwnd), HIDE_TIMER, ms, None);
        }
    }

    /// The full-screen bar goes up: sliding, or at once.
    fn top_bar_up(&self, hwnd: HWND, slide: bool) {
        self.keep_top_bar(hwnd);
        self.shared.top_bar_down.store(false, Ordering::SeqCst);
        self.place_tips();
        self.set_hover(Hit::None);
        unsafe {
            if slide {
                let _ = SetTimer(Some(hwnd), SLIDE_TIMER, SLIDE_MS, None);
            } else {
                let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
                self.shared.top_bar.store(0, Ordering::SeqCst);
                self.shared.repaint();
            }
        }
    }

    /// The pointer at (`x`, `y`) in a full-screen window: at the top of the
    /// screen it brings the bar down, and off the bar for a moment it sends it
    /// back up. What of the bar it is on, if anything: the app does not see it there.
    fn track_top(&self, hwnd: HWND, x: i32, y: i32) -> Hit {
        let bar = self.top_bar();
        if y < TOP_EDGE_PX || bar.on_handle(x, y) {
            self.top_bar_down(hwnd);
        }
        if !self.shared.top_bar_down.load(Ordering::SeqCst) {
            return Hit::None;
        }
        let t = bar.rect;
        let near = (BAR_NEAR_DIP * self.shared.scale()) as i32;
        if x >= t.left - near && x < t.right + near && y < t.bottom + near {
            self.keep_top_bar(hwnd);
        } else {
            self.top_bar_up_soon(hwnd, BAR_STAYS_MS);
        }
        bar.hit(x, y)
    }

    /// The title bar's parts: an app's, or those of the phone's own screen.
    fn title_bar(&self) -> frame::Bar {
        let (width, scale) = (self.width(), self.shared.scale());
        if self.phone.is_some() {
            frame::phone_bar(width, scale)
        } else {
            frame::bar(width, scale)
        }
    }

    /// The full-screen bar's.
    fn top_bar(&self) -> frame::TopBar {
        frame::top_bar(self.phone.is_some(), self.width(), self.shared.scale())
    }

    /// What of a bar is at (`x`, `y`): the title bar, or the full-screen bar
    /// while it is down (and its tab while it is up, which is the bar's too).
    fn bar_hit(&self, x: i32, y: i32) -> Hit {
        if !self.full_screen() {
            self.title_bar().hit(x, y)
        } else if self.shared.top_bar_down.load(Ordering::SeqCst) {
            self.top_bar().hit(x, y)
        } else if self.top_bar().on_handle(x, y) {
            Hit::Caption
        } else {
            Hit::None
        }
    }

    /// The buttons this window works itself, in its client area: the title
    /// bar's Back, Home, More and Sound (the rest are caption buttons, which
    /// Windows works), and all of the full-screen bar's.
    fn ours(&self, hit: Hit) -> bool {
        match hit {
            Hit::Back | Hit::Home | Hit::More | Hit::Sound => true,
            Hit::Min | Hit::Windowed | Hit::Close => self.full_screen(),
            _ => false,
        }
    }

    /// One of those buttons, clicked.
    fn button(&mut self, hwnd: HWND, hit: Hit) {
        unsafe {
            match hit {
                Hit::Back => self.key_tap(keys::code::BACK),
                Hit::Home => self.key_tap(keys::code::HOME),
                Hit::More if self.phone.is_some() => self.phone_menu(hwnd),
                Hit::More => self.more_menu(hwnd),
                Hit::Sound => self.sound_menu(hwnd),
                Hit::Min => {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                Hit::Windowed => self.leave_full_screen(hwnd),
                Hit::Close => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
        }
    }

    /// Where a bar's button is in the client area: the full-screen bar's while
    /// the window is full screen, else the title bar's.
    fn button_rect(&self, hit: Hit) -> RECT {
        if self.full_screen() {
            let t = self.top_bar();
            let r = match hit {
                Hit::Back => t.back,
                Hit::Home => t.home,
                Hit::More => t.more,
                Hit::Sound => t.sound,
                Hit::Min => t.min,
                Hit::Windowed => t.windowed,
                _ => t.close,
            };
            RECT { left: t.rect.left + r.left, right: t.rect.left + r.right, ..r }
        } else {
            let b = self.title_bar();
            match hit {
                Hit::Back => b.back,
                Hit::Home => b.home,
                Hit::More => b.more,
                Hit::Sound => b.sound,
                Hit::Min => b.min,
                Hit::Max => b.max,
                _ => b.close,
            }
        }
    }

    /// A menu has closed: full screen, the bar goes back up if the pointer
    /// left it while the menu was open.
    fn after_menu(&self, hwnd: HWND) {
        if self.full_screen() {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            self.track_top(hwnd, pt.x, pt.y);
        }
    }

    /// More's menu, under its button: Copy and Paste, a phone's or a tablet's
    /// size for the app (a radio pair, on the one the window is now), full
    /// screen, each with its key beside it, and the phone's own screen as the
    /// touchpad of its windows here.
    fn more_menu(&mut self, hwnd: HWND) {
        let full = self.full_screen();
        let button = self.button_rect(Hit::More);
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let text = if full { w!("Exit full screen\tEsc") } else { w!("Full screen\tF11") };
            let _ = AppendMenuW(menu, MF_STRING, MENU_COPY, w!("Copy\tCtrl+C"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_PASTE, w!("Paste\tCtrl+V"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            // An Android app's: a Linux app's window is the size its app asks for.
            if !self.shared.linux {
                let _ = AppendMenuW(menu, MF_STRING, MENU_PHONE, w!("Phone size"));
                let _ = AppendMenuW(menu, MF_STRING, MENU_TABLET, w!("Tablet size"));
                let now = if self.shared.wanted().tablet() { MENU_TABLET } else { MENU_PHONE };
                let _ = CheckMenuRadioItem(menu, MENU_PHONE as u32, MENU_TABLET as u32, now as u32, MF_BYCOMMAND.0);
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let _ = AppendMenuW(menu, MF_STRING, MENU_FULL_SCREEN, text);
            let _ = AppendMenuW(menu, MF_STRING, MENU_TOUCHPAD, w!("Use phone as touchpad"));
            // Game controls, an Android app's (apps/game).
            if let Some(g) = &self.shared.game {
                let tick = if g.is_on() { MF_CHECKED } else { MF_UNCHECKED };
                // F8 is shown, and is theirs, once the game has controls set up; until then it is the app's.
                let text = if g.shortcut_is_ours() { w!("Game controls\tF8") } else { w!("Game controls") };
                let _ = AppendMenuW(menu, MF_STRING | tick, MENU_GAME, text);
                let _ = AppendMenuW(menu, MF_STRING, MENU_GAME_SETUP, w!("Set up game controls…"));
                // The phone's own screen as a controller for its windows here (apps/controller.rs).
                let _ = AppendMenuW(menu, MF_STRING, MENU_CONTROLLER, w!("Use phone as game controller"));
            }
            let chosen = self.popup(hwnd, menu, button);
            if chosen == MENU_FULL_SCREEN {
                self.toggle_full_screen(hwnd);
            } else {
                match chosen {
                    MENU_PHONE => self.lay_out_as(hwnd, shape::Layout::Phone),
                    MENU_TABLET => self.lay_out_as(hwnd, shape::Layout::Tablet),
                    MENU_TOUCHPAD => self.shared.link.host().touchpad(self.shared.clone()),
                    MENU_CONTROLLER => self.shared.link.host().controller(self.shared.clone()),
                    MENU_GAME => {
                        if let Some(g) = &self.shared.game {
                            g.toggle();
                        }
                    }
                    MENU_GAME_SETUP => {
                        if let Some(g) = &self.shared.game {
                            g.set_up();
                        }
                    }
                    MENU_COPY => self.copy(),
                    MENU_PASTE => self.paste(),
                    _ => {}
                }
                self.after_menu(hwnd);
            }
        }
    }

    /// More's `menu` under its `button` until something is picked from it:
    /// what that was, 0 for nothing. The menu is gone after.
    unsafe fn popup(&mut self, hwnd: HWND, menu: HMENU, button: RECT) -> usize {
        unsafe {
            dark_menus(hwnd, self.shared.dark.load(Ordering::SeqCst));
            // Under the button, and never over it.
            let mut corners = [POINT { x: button.left, y: button.top }, POINT { x: button.right, y: button.bottom }];
            for p in &mut corners {
                let _ = ClientToScreen(hwnd, p);
            }
            let clear = TPMPARAMS {
                cbSize: std::mem::size_of::<TPMPARAMS>() as u32,
                rcExclude: RECT { left: corners[0].x, top: corners[0].y, right: corners[1].x, bottom: corners[1].y },
            };
            self.shared.menu_open.store(true, Ordering::SeqCst);
            let flags = TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_VERTICAL;
            let chosen = TrackPopupMenuEx(menu, flags.0, corners[0].x, corners[1].y, hwnd, Some(&clear));
            self.shared.menu_open.store(false, Ordering::SeqCst);
            self.outside_again(hwnd);
            let _ = DestroyMenu(menu);
            // The menu's loop had the keyboard: a game key let go meanwhile is let go now.
            self.reconcile(hwnd, true);
            // The menu had the mouse: whatever was under it then is not hovered now.
            self.set_hover(Hit::None);
            chosen.0 as usize
        }
    }

    /// More's Copy, by the app's own copy key: what it copies comes to this
    /// PC's clipboard — a picture or a file as a file — and the window says so.
    fn copy(&self) {
        self.shared.link.host().copying(self.shared.clone());
        self.shared.link.press(keys::code::C, keys::meta::CTRL);
    }

    /// More's Paste: what this computer copied reaches the phone first, if a
    /// phone takes it; the window says so if not, and nothing is pasted.
    fn paste(&self) {
        if self.shared.link.hand_clipboard_over() {
            self.shared.link.press(keys::code::V, keys::meta::CTRL);
        }
    }

    /// More's Phone size or Tablet size, picked where the window is not that
    /// size already: the window made the shape that gives its app that size
    /// (shape.rs) — a phone's; a tablet's where that is a tablet's size on
    /// this screen, and maximised where not — centred where it was. Full
    /// screen, it leaves first, and is shaped whatever size it comes back as.
    /// A note under the bar says which, and that its app's next window opens
    /// so; or that this screen has no room for a tablet's size.
    fn lay_out_as(&mut self, hwnd: HWND, layout: shape::Layout) {
        if self.shared.wanted().tablet() == (layout == shape::Layout::Tablet) {
            return;
        }
        if self.full_screen() {
            self.leave_full_screen(hwnd);
        }
        let label = self.shared.label.lock().unwrap().clone();
        let s = self.shared.scale() as f64;
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            let (work, whole) = (info.rcWork, info.rcMonitor);
            let points = |r: &RECT| ((r.right - r.left) as f64 / s, (r.bottom - r.top) as f64 / s);
            let plan = shape::plan(layout, points(&work), points(&whole), frame::HEIGHT_DIP as f64);
            log::info!("apps: {label}: {layout:?} size asked for: {plan:?}");
            let said = match layout {
                shape::Layout::Phone => "Phone size",
                shape::Layout::Tablet => "Tablet size",
            };
            let note = match plan {
                shape::Plan::Size(w, h) => {
                    if IsZoomed(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                    let mut was = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut was);
                    let (side, bottom) = borders(GetDpiForWindow(hwnd));
                    let ww = (((w * s).round() as i32) & !1) + 2 * side;
                    let wh = (((h * s).round() as i32) & !1) + frame::height(self.shared.scale()) + bottom;
                    // Centred where it was, and on its screen.
                    let x = ((was.left + was.right) / 2 - ww / 2).min(work.right - ww).max(work.left);
                    let y = ((was.top + was.bottom) / 2 - wh / 2).min(work.bottom - wh).max(work.top);
                    let _ = SetWindowPos(hwnd, None, x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
                    format!("{said}. {label} opens like this next time")
                }
                shape::Plan::Maximize => {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                    format!("{said}. {label} opens like this next time")
                }
                shape::Plan::NoRoom { full_screen: true } => {
                    "This screen has room for a tablet's size only in full screen (F11)".to_string()
                }
                shape::Plan::NoRoom { full_screen: false } => "This screen has no room for a tablet's size".to_string(),
            };
            Surface::note(&*self.shared, Some(note), false);
        }
    }

    /// The window as it is, for its app's next (shape.rs): its picture in
    /// points as it was before it was maximised, minimised or made full
    /// screen — a window snapped to half the screen as it is — and whether it
    /// was maximised.
    fn shape(&self, hwnd: HWND) -> Option<shape::Shape> {
        let scale = self.shared.scale();
        let s = scale as f64;
        unsafe {
            let (outer, max) = if let Some(w) = self.shared.windowed.lock().unwrap().as_ref() {
                (w.rect, w.maximized)
            } else if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                GetWindowPlacement(hwnd, &mut p).ok()?;
                (p.rcNormalPosition, IsZoomed(hwnd).as_bool() || p.flags.0 & WPF_RESTORETOMAXIMIZED.0 != 0)
            } else {
                let (w, h) = self.shared.area();
                return Some(shape::Shape { w: w as f64 / s, h: h as f64 / s, max: false });
            };
            let (side, bottom) = borders(GetDpiForWindow(hwnd));
            let w = (outer.right - outer.left - 2 * side) as f64 / s;
            let h = (outer.bottom - outer.top - bottom - frame::height(scale)) as f64 / s;
            Some(shape::Shape { w, h, max })
        }
    }

    fn close(&mut self, hwnd: HWND, tell_phone: bool) {
        if !self.shared.link.close(tell_phone) {
            return;
        }
        // A taken mouse given back here, shown and no longer kept to the picture: not left to Windows
        // deactivating the window as it goes.
        self.give_pointer_back(true);
        // An Android app's next window opens as this one closes.
        if !self.shared.linux && self.phone.is_none() {
            if let Some(kept) = self.shape(hwnd) {
                self.shared.link.host().keep_shape(kept);
            }
        }
        if let Some(tx) = self.shared.render.lock().unwrap().take() {
            let _ = tx.send(RenderMsg::Quit);
        }
        if let Some(t) = self.render_thread.take() {
            let until = Instant::now() + Duration::from_millis(800);
            while !t.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
        }
        if let Some(store) = self.props.take() {
            clear_identity(&store);
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    /// The person's ✕ — the title bar's, the full-screen bar's, Alt+F4, the
    /// taskbar's Close window — on a window showing its app. Closing it closes
    /// the app on the phone too, as swiping it out of Recents does
    /// (Link::end_app), so the window asks first: OK closes both, Cancel neither.
    ///
    /// The question is a modal loop on this thread, as a menu is. The phone
    /// saying its app went, or this app closing its windows as it quits, takes
    /// the question down and has its way, whatever the answer (Ui::hold).
    fn ask_to_close(&mut self, hwnd: HWND) -> LRESULT {
        let label = self.shared.label.lock().unwrap().clone();
        let phone = super::phone_name(&self.shared.phone_name);
        let title: Vec<u16> = format!("Close {label}?").encode_utf16().chain(std::iter::once(0)).collect();
        let text = format!("This also closes {label} on {phone}, as swiping it away from your recent apps does.");
        let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        self.shared.asking.store(true, Ordering::SeqCst);
        let answer = unsafe {
            // Over its own window, which a close from the taskbar may find minimised.
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let style = MB_OKCANCEL | MB_ICONQUESTION | MB_SETFOREGROUND;
            MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), style)
        };
        self.shared.asking.store(false, Ordering::SeqCst);
        match answered(self.shared.held.swap(0, Ordering::SeqCst), answer == IDOK) {
            Answered::Gone => self.close(hwnd, false),
            Answered::HandBack => self.close(hwnd, true),
            Answered::End => {
                self.shared.link.end_app();
                self.close(hwnd, true);
            }
            // The question had the mouse: whatever was under it then is not hovered now.
            Answered::Keep => self.set_hover(Hit::None),
        }
        LRESULT(0)
    }

    /// The window is inside a loop of Windows' own, which hands it its messages
    /// as the one outside does: what began the loop goes on with the window
    /// when it ends, so the window has to be there still.
    fn is_inside(&self) -> bool {
        self.shared.asking.load(Ordering::SeqCst)
            || self.shared.menu_open.load(Ordering::SeqCst)
            || self.out == Out::Dragging
    }

    /// `msg` would destroy the window from inside such a loop: it waits until
    /// that has ended, and what it ends with is taken down — a menu as Esc
    /// does, the ✕'s question as Cancel does, what it asked being settled. A
    /// drag ends when the person lets go.
    fn hold(&self, hwnd: HWND, msg: u32) {
        let held = self.shared.held.load(Ordering::SeqCst);
        self.shared.held.store(weightier(held, msg), Ordering::SeqCst);
        unsafe {
            if self.shared.menu_open.load(Ordering::SeqCst) {
                let _ = EndMenu();
            }
            if self.shared.asking.load(Ordering::SeqCst) {
                // The question is the window's enabled popup; with none, that is the window itself.
                if let Ok(question) = GetWindow(hwnd, GW_ENABLEDPOPUP) {
                    if question != hwnd {
                        let _ = PostMessageW(Some(question), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    }

    /// A menu or a drag has ended: what was held meanwhile comes again.
    fn outside_again(&self, hwnd: HWND) {
        let held = self.shared.held.swap(0, Ordering::SeqCst);
        if held != 0 {
            unsafe {
                let _ = PostMessageW(Some(hwnd), held, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn button_bit(msg: u32) -> u8 {
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => 1, // BUTTON_PRIMARY
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => 2, // BUTTON_SECONDARY
            WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK => 4, // BUTTON_TERTIARY
            _ => 0,
        }
    }

    unsafe fn handle(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_NCCALCSIZE if wp.0 != 0 => {
                    if self.full_screen() {
                        // No frame at all: the client area is the whole window.
                        return LRESULT(0);
                    }
                    // Windows' frame, less its caption and top edge: the bar is ours, the
                    // side and bottom borders (and so resizing from them) stay Windows'.
                    let params = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    let top = params.rgrc[0].top;
                    let r = DefWindowProcW(hwnd, msg, wp, lp);
                    params.rgrc[0].top = top;
                    if IsZoomed(hwnd).as_bool() {
                        // A maximised window's frame hangs off the screen: keep the bar on it.
                        let dpi = GetDpiForWindow(hwnd);
                        params.rgrc[0].top +=
                            GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    }
                    r
                }
                WM_NCHITTEST => {
                    if self.full_screen() {
                        return LRESULT(HTCLIENT as isize);
                    }
                    let r = DefWindowProcW(hwnd, msg, wp, lp);
                    if r.0 as u32 != HTCLIENT {
                        return r;
                    }
                    let mut pt = POINT { x: lo(lp), y: hi(lp) };
                    let _ = ScreenToClient(hwnd, &mut pt);
                    let dpi = GetDpiForWindow(hwnd);
                    let edge = GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let width = self.width();
                    if !IsZoomed(hwnd).as_bool() && pt.y < edge {
                        return LRESULT(if pt.x < edge * 2 {
                            HTTOPLEFT
                        } else if pt.x >= width - edge * 2 {
                            HTTOPRIGHT
                        } else {
                            HTTOP
                        } as isize);
                    }
                    LRESULT(match self.title_bar().hit(pt.x, pt.y) {
                        Hit::Close => HTCLOSE,
                        Hit::Max => HTMAXBUTTON,
                        Hit::Min => HTMINBUTTON,
                        Hit::Caption => HTCAPTION,
                        Hit::Back | Hit::Home | Hit::Sound | Hit::More | Hit::Windowed | Hit::None => HTCLIENT,
                    } as isize)
                }
                // The caption buttons are non-client parts Windows would draw itself.
                WM_NCMOUSEMOVE => {
                    let h = match wp.0 as u32 {
                        HTCLOSE => Hit::Close,
                        HTMAXBUTTON => Hit::Max,
                        HTMINBUTTON => Hit::Min,
                        _ => Hit::None,
                    };
                    self.set_hover(h);
                    if !self.nc_tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        self.nc_tracking = true;
                    }
                    if h == Hit::None {
                        DefWindowProcW(hwnd, msg, wp, lp)
                    } else {
                        LRESULT(0)
                    }
                }
                WM_NCMOUSELEAVE => {
                    self.nc_tracking = false;
                    self.set_hover(Hit::None);
                    self.set_pressed(Hit::None);
                    LRESULT(0)
                }
                // Twice on its upper or lower edge is as high as the screen. Windows
                // would leave its width as it is, and the phone's shape has one that belongs to it.
                WM_NCLBUTTONDBLCLK if self.phone.is_some() && matches!(wp.0 as u32, HTTOP | HTBOTTOM) => {
                    self.as_tall_as_it_goes(hwnd);
                    LRESULT(0)
                }
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => match wp.0 as u32 {
                    HTCLOSE => {
                        self.set_pressed(Hit::Close);
                        LRESULT(0)
                    }
                    HTMAXBUTTON => {
                        self.set_pressed(Hit::Max);
                        LRESULT(0)
                    }
                    HTMINBUTTON => {
                        self.set_pressed(Hit::Min);
                        LRESULT(0)
                    }
                    _ => DefWindowProcW(hwnd, msg, wp, lp),
                },
                WM_NCLBUTTONUP => {
                    let pressed = Hit::from_code(self.shared.pressed.load(Ordering::SeqCst));
                    self.set_pressed(Hit::None);
                    match (wp.0 as u32, pressed) {
                        (HTCLOSE, Hit::Close) => {
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                            LRESULT(0)
                        }
                        (HTMAXBUTTON, Hit::Max) => {
                            let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                            LRESULT(0)
                        }
                        (HTMINBUTTON, Hit::Min) => {
                            let _ = ShowWindow(hwnd, SW_MINIMIZE);
                            LRESULT(0)
                        }
                        (HTCLOSE | HTMAXBUTTON | HTMINBUTTON, _) => LRESULT(0),
                        _ => DefWindowProcW(hwnd, msg, wp, lp),
                    }
                }
                WM_MOUSEMOVE => {
                    let (x, y) = (lo(lp), hi(lp));
                    if !self.tracking {
                        let mut t = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut t);
                        self.tracking = true;
                    }
                    // Taken for looking around: how far it moved from the picture's middle, and back there.
                    if self.captured {
                        self.captured_move(hwnd, x, y);
                        return LRESULT(0);
                    }
                    self.last_y = y;
                    if self.dragged_by_button(hwnd, x, y) {
                        return LRESULT(0);
                    }
                    if self.buttons != 0 && self.carrying_out(x, y) {
                        return LRESULT(0);
                    }
                    if self.full_screen() {
                        let on = if self.buttons == 0 { self.track_top(hwnd, x, y) } else { Hit::None };
                        self.set_hover(if self.ours(on) { on } else { Hit::None });
                        if self.mouse_is_finger() {
                            self.finger_moved(x, y);
                        } else if on == Hit::None {
                            self.pointer(x, y);
                        }
                        return LRESULT(0);
                    }
                    let in_bar = y < self.bar_height();
                    let on = if in_bar { self.title_bar().hit(x, y) } else { Hit::None };
                    self.set_hover(if self.ours(on) { on } else { Hit::None });
                    if self.mouse_is_finger() {
                        self.finger_moved(x, y);
                    } else if self.buttons != 0 || !in_bar {
                        self.pointer(x, y);
                    }
                    LRESULT(0)
                }
                WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
                    if self.touched(hwnd, msg, wp, lp) {
                        return LRESULT(0);
                    }
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_MOUSELEAVE => {
                    self.tracking = false;
                    self.set_hover(Hit::None);
                    if self.full_screen() {
                        // Out over the top of the screen, onto one above, is as good as touching it.
                        if self.last_y < TOP_EDGE_PX * 4 {
                            self.top_bar_down(hwnd);
                        } else {
                            self.top_bar_up_soon(hwnd, BAR_STAYS_MS);
                        }
                    }
                    // The phone's own screen was told of no pointer that could leave it.
                    if self.buttons == 0 && self.game_on().is_none() && self.phone.is_none() {
                        self.shared.send(wire::json(&json!({"t": "leave"})));
                    }
                    LRESULT(0)
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK
                | WM_MBUTTONDBLCLK => {
                    let (x, y) = (lo(lp), hi(lp));
                    // "Click here to bring the app back", on a window in front already.
                    if msg == WM_LBUTTONDOWN {
                        self.shared.link.host().activated();
                    }
                    // A new press is one of its own, also where the phone never said what the last one carried.
                    if self.buttons == 0 && matches!(self.out, Out::Refused | Out::Asked | Out::LetGo) {
                        self.out = Out::No;
                    }
                    // On a bar (the title bar, or the full-screen bar while it is
                    // down), a press is the bar's, never the app's.
                    let on = if self.buttons == 0 { self.bar_hit(x, y) } else { Hit::None };
                    if on != Hit::None {
                        if (msg == WM_LBUTTONDOWN || msg == WM_LBUTTONDBLCLK) && self.ours(on) {
                            self.set_pressed(on);
                            SetCapture(hwnd);
                            self.gripped(x, y);
                        }
                        return LRESULT(0);
                    }
                    if self.mouse_is_finger() {
                        self.finger_down(hwnd, Self::button_bit(msg), x, y);
                        return LRESULT(0);
                    }
                    if self.buttons == 0 && self.xbuttons == 0 && GetCapture() != hwnd {
                        SetCapture(hwnd);
                    }
                    self.buttons |= Self::button_bit(msg);
                    if let Some(g) = self.game_on() {
                        if self.pressed_for_game(&g, Self::button_bit(msg), x, y) {
                            self.pointer(x, y);
                            self.game_button(&g, Self::game_button_of(msg), true);
                        }
                        return LRESULT(0);
                    }
                    self.pointer(x, y);
                    LRESULT(0)
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    let (x, y) = (lo(lp), hi(lp));
                    let pressed = Hit::from_code(self.shared.pressed.load(Ordering::SeqCst));
                    if msg == WM_LBUTTONUP && self.ours(pressed) {
                        self.set_pressed(Hit::None);
                        let _ = ReleaseCapture();
                        if self.bar_hit(x, y) == pressed {
                            self.button(hwnd, pressed);
                        }
                        return LRESULT(0);
                    }
                    let bit = Self::button_bit(msg);
                    if self.buttons & bit == 0 {
                        if self.phone.is_some() {
                            self.finger_up(bit, x, y);
                        }
                        return LRESULT(0);
                    }
                    // Let go before Windows' drag could carry it: into Downloads, when it comes.
                    match self.out {
                        Out::Asked => self.out = Out::LetGo,
                        Out::Taking => self.leave_to_downloads(),
                        _ => {}
                    }
                    // Pressed on the phone's own screen it is let go there, whatever has come on since.
                    if self.phone.is_some() && !self.let_go_for_game(bit) {
                        self.finger_up(bit, x, y);
                        return LRESULT(0);
                    }
                    self.buttons &= !bit;
                    if let Some(g) = self.game_on() {
                        self.pointer(x, y);
                        self.game_button(&g, Self::game_button_of(msg), false);
                        if self.buttons == 0 && self.xbuttons == 0 && !self.captured {
                            let _ = ReleaseCapture();
                        }
                        return LRESULT(0);
                    }
                    // Pressed for controls that have gone off since, the phone's own screen never heard of it.
                    if self.phone.is_none() {
                        self.pointer(x, y);
                    }
                    if self.buttons == 0 && self.xbuttons == 0 {
                        let _ = ReleaseCapture();
                    }
                    LRESULT(0)
                }
                // This window taking the capture again tells it so too: nothing changed hands.
                WM_CAPTURECHANGED if HWND(lp.0 as *mut core::ffi::c_void) == hwnd => LRESULT(0),
                WM_CAPTURECHANGED => {
                    // Something else took the mouse (a menu, Alt+Tab): game controls give it back,
                    // leaving the capture with whoever has it now.
                    if self.captured {
                        self.give_pointer_back(false);
                        if let Some(g) = &self.shared.game {
                            g.event(GameEvent::Input { input: GameInput::Key(game::keys::ESCAPE), down: true });
                        }
                    }
                    // Every button held for the controls (button_bit's): their releases will not come here now.
                    let g = self.game_on();
                    let theirs = self.held_for_game(g.is_some());
                    for (bit, button) in [(1, MouseButton::Left), (2, MouseButton::Right), (4, MouseButton::Middle)] {
                        if let (true, Some(g)) = (theirs & bit != 0, &g) {
                            self.game_button(g, button, false);
                        }
                    }
                    self.buttons &= !theirs;
                    // Side buttons held: their release will not come here now.
                    for (bit, back) in [(1, true), (2, false)] {
                        if self.xbuttons & bit != 0 {
                            self.xbuttons &= !bit;
                            self.side_button(back, false);
                        }
                    }
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if self.phone.is_some() {
                        self.all_up(pt.x, pt.y);
                    } else if self.buttons != 0 {
                        self.buttons = 0;
                        self.pointer(pt.x, pt.y);
                    }
                    self.set_pressed(Hit::None);
                    LRESULT(0)
                }
                WM_XBUTTONDOWN | WM_XBUTTONUP => {
                    let back = (wp.0 >> 16) & 0xFFFF == 1;
                    let (bit, down) = (if back { 1 } else { 2 }, msg == WM_XBUTTONDOWN);
                    if down {
                        // The window keeps the mouse until it is let go, as for the other
                        // buttons: its release comes here wherever the pointer is by then.
                        if self.xbuttons == 0 && self.buttons == 0 && GetCapture() != hwnd {
                            SetCapture(hwnd);
                        }
                        self.xbuttons |= bit;
                    } else if self.xbuttons & bit != 0 {
                        self.xbuttons &= !bit;
                    } else {
                        return LRESULT(1);
                    }
                    self.side_button(back, down);
                    if !down && self.xbuttons == 0 && self.buttons == 0 && !self.captured {
                        let _ = ReleaseCapture();
                    }
                    LRESULT(1)
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let mut pt = POINT { x: lo(lp), y: hi(lp) };
                    let _ = ScreenToClient(hwnd, &mut pt);
                    if self.game_on().is_some() {
                        if msg == WM_MOUSEWHEEL {
                            self.game_wheel(((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0);
                        }
                        return LRESULT(0);
                    }
                    if pt.y >= self.bar_height() && self.bar_hit(pt.x, pt.y) == Hit::None {
                        let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                        let (h, v) = if msg == WM_MOUSEWHEEL { (0.0, delta) } else { (delta, 0.0) };
                        if self.phone.is_some() {
                            if self.on_picture(pt.x, pt.y) {
                                self.turned_wheel(pt.x, pt.y, h, v, mods());
                            }
                            return LRESULT(0);
                        }
                        let (dx, dy) = self.shared.to_display(pt.x, pt.y);
                        self.shared.send(wire::scroll(dx, dy, h, v, mods().meta()));
                    }
                    LRESULT(0)
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    let vk = wp.0 as u32;
                    let m = mods();
                    // Windows' own: Alt+F4 closes, whatever the controls have. With the mouse taken
                    // for looking around Windows did nothing with it, the capture this window holds
                    // standing in its way: the mouse is given back first, as Esc gives it back.
                    if msg == WM_SYSKEYDOWN && vk == VK_F4.0 as u32 {
                        if self.captured {
                            self.give_pointer_back(true);
                            if let Some(g) = &self.shared.game {
                                g.event(GameEvent::Input { input: GameInput::Key(game::keys::ESCAPE), down: true });
                            }
                        }
                        return DefWindowProcW(hwnd, msg, wp, lp);
                    }
                    // F8, and while they are on the keys the game controls have, are theirs —
                    // and so is the character such a key would type, repeats included (the
                    // message loop does not translate it, and none that comes is text).
                    if self.game_key_down(hwnd, vk, lp) {
                        self.swallow_char = true;
                        return LRESULT(0);
                    }
                    // Alt+Space is the window's menu — unless Space is a control's, above.
                    if msg == WM_SYSKEYDOWN && vk == VK_SPACE.0 as u32 && !m.ctrl {
                        return DefWindowProcW(hwnd, msg, wp, lp);
                    }
                    let extended = (lp.0 >> 24) & 1 == 1;
                    let repeat = if (lp.0 >> 30) & 1 == 1 { 1 } else { 0 };
                    // Esc takes a full-screen window out of full screen, and F11 in
                    // and out, as in Windows' own apps; neither reaches the app, nor
                    // do their repeats while they are held.
                    let alone = msg == WM_KEYDOWN && !(m.ctrl || m.alt || m.shift || m.win);
                    if vk == VK_ESCAPE.0 as u32 {
                        if repeat == 1 && self.esc_held {
                            return LRESULT(0);
                        }
                        self.esc_held = alone && self.full_screen();
                        if self.esc_held {
                            self.leave_full_screen(hwnd);
                            return LRESULT(0);
                        }
                    }
                    if vk == VK_F11.0 as u32 && alone {
                        if repeat == 0 {
                            self.toggle_full_screen(hwnd);
                        }
                        return LRESULT(0);
                    }
                    let types = MapVirtualKeyW(vk, MAPVK_VK_TO_CHAR) != 0;
                    self.swallow_char = false;
                    match keys::press(vk, extended, types, m) {
                        Press::Text => {}
                        Press::Key(code) => {
                            // Ctrl+V: what this computer copied reaches the phone first.
                            // Where that does not go to a phone the window says so, and
                            // neither the key nor its repeats do.
                            let goes = !(code == keys::code::V && m.ctrl)
                                || if repeat == 0 {
                                    self.shared.link.hand_clipboard_over()
                                } else {
                                    self.keys_down.contains(&vk)
                                };
                            if goes {
                                self.shared.send(wire::key(true, repeat, code, m.meta()));
                                self.keys_down.insert(vk);
                            }
                            self.swallow_char = types;
                        }
                        Press::Nothing => {}
                    }
                    LRESULT(0)
                }
                WM_KEYUP | WM_SYSKEYUP => {
                    let vk = wp.0 as u32;
                    if self.game_key_up(lp) {
                        return LRESULT(0);
                    }
                    if vk == VK_ESCAPE.0 as u32 {
                        self.esc_held = false;
                    }
                    if self.keys_down.remove(&vk) {
                        let extended = (lp.0 >> 24) & 1 == 1;
                        if let Some(code) = keys::android_code(vk, extended) {
                            self.shared.send(wire::key(false, 0, code, mods().meta()));
                        }
                    }
                    if msg == WM_SYSKEYUP && vk == VK_F4.0 as u32 {
                        return DefWindowProcW(hwnd, msg, wp, lp);
                    }
                    LRESULT(0)
                }
                WM_CHAR => {
                    let c = wp.0 as u32;
                    if self.swallow_char {
                        return LRESULT(0);
                    }
                    if (0xD800..0xDC00).contains(&c) {
                        self.high_surrogate = Some(c as u16);
                        return LRESULT(0);
                    }
                    let text = if (0xDC00..0xE000).contains(&c) {
                        match self.high_surrogate.take() {
                            Some(hs) => String::from_utf16_lossy(&[hs, c as u16]),
                            None => return LRESULT(0),
                        }
                    } else if keys::printable(c) {
                        char::from_u32(c).map(String::from).unwrap_or_default()
                    } else {
                        return LRESULT(0);
                    };
                    if !text.is_empty() {
                        self.shared.send(wire::text(&text));
                    }
                    LRESULT(0)
                }
                // Alt with a key was sent as a shortcut; its character is not text.
                WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => LRESULT(0),
                WM_IME_COMPOSITION => {
                    if (lp.0 as u32) & GCS_RESULTSTR.0 != 0 {
                        let himc = ImmGetContext(hwnd);
                        let bytes = ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0);
                        if bytes > 0 {
                            let mut buf = vec![0u16; bytes as usize / 2];
                            ImmGetCompositionStringW(himc, GCS_RESULTSTR, Some(buf.as_mut_ptr() as *mut _), bytes as u32);
                            let _ = ImmReleaseContext(hwnd, himc);
                            let text = String::from_utf16_lossy(&buf);
                            if !text.is_empty() {
                                self.shared.send(wire::text(&text));
                            }
                            return LRESULT(0);
                        }
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_SYSCOMMAND => {
                    // Alt pressed and let go on its own would put the window in menu mode — there is no menu.
                    if (wp.0 & 0xFFF0) as u32 == SC_KEYMENU && lp.0 == 0 {
                        return LRESULT(0);
                    }
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_ACTIVATE => {
                    let active = (wp.0 & 0xFFFF) as u32 != WA_INACTIVE;
                    self.shared.active.store(active, Ordering::SeqCst);
                    self.shared.repaint();
                    if active {
                        // A pinned button clicked finds this window and only
                        // brings it forward: one that lost its phone takes that
                        // as being opened again.
                        self.shared.link.host().activated();
                        self.front_again();
                    } else {
                        if self.full_screen() {
                            self.top_bar_up(hwnd, false);
                        }
                        // Alt+Tab, the Windows key, another window: game controls let go, the mouse comes back.
                        self.front_lost(hwnd);
                    }
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                // The screen locked, the computer going to sleep: as losing the keyboard;
                // unlocked, awake, and still in front: in front again.
                WM_WTSSESSION_CHANGE => {
                    match wp.0 {
                        WTS_SESSION_LOCK => {
                            SESSION_LOCKED.store(true, Ordering::SeqCst);
                            if self.shared.front.load(Ordering::SeqCst) {
                                self.front_lost(hwnd);
                            }
                        }
                        WTS_SESSION_UNLOCK => {
                            SESSION_LOCKED.store(false, Ordering::SeqCst);
                            self.front_soon(hwnd);
                        }
                        _ => {}
                    }
                    LRESULT(0)
                }
                WM_POWERBROADCAST => {
                    match wp.0 {
                        PBT_APMSUSPEND if self.shared.front.load(Ordering::SeqCst) => self.front_lost(hwnd),
                        // Awake behind the lock screen, it is in front of nobody until the unlock.
                        PBT_APMRESUMEAUTOMATIC if !SESSION_LOCKED.load(Ordering::SeqCst) => self.front_soon(hwnd),
                        _ => {}
                    }
                    LRESULT(1)
                }
                WM_TIMER if wp.0 == FRONT_TIMER => {
                    self.front_tries = self.front_tries.saturating_add(1);
                    let done = self.shared.front.load(Ordering::SeqCst) || SESSION_LOCKED.load(Ordering::SeqCst) || self.front_tries >= FRONT_TRIES;
                    if !done && GetForegroundWindow() == hwnd {
                        self.front_again();
                    }
                    if done || self.shared.front.load(Ordering::SeqCst) {
                        let _ = KillTimer(Some(hwnd), FRONT_TIMER);
                    }
                    LRESULT(0)
                }
                WM_DEVICECHANGE if self.phone.is_some() => {
                    let _ = SetTimer(Some(hwnd), PADS_TIMER, PADS_SETTLE_MS, None);
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_TIMER if wp.0 == PADS_TIMER => {
                    let _ = KillTimer(Some(hwnd), PADS_TIMER);
                    gamepad::look();
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == GAME_KEYS_TIMER => {
                    self.reconcile(hwnd, false);
                    LRESULT(0)
                }
                WM_APP_GAME_ON => {
                    self.game_ime(hwnd, wp.0 != 0);
                    LRESULT(0)
                }
                WM_SIZE => {
                    let (w, h) = ((lp.0 & 0xFFFF) as u32, ((lp.0 >> 16) & 0xFFFF) as u32);
                    if wp.0 as u32 != SIZE_MINIMIZED && w > 0 && h > 0 {
                        *self.shared.client.lock().unwrap() = (w, h);
                        self.shared.maximized.store(wp.0 as u32 == SIZE_MAXIMIZED, Ordering::SeqCst);
                        self.shared.repaint();
                        if self.captured {
                            self.clip_to_picture(hwnd);
                        }
                        self.place_tips();
                        let _ = SetTimer(Some(hwnd), RESIZE_TIMER, self.settle_ms(), None);
                    }
                    LRESULT(0)
                }
                WM_MOVE if self.phone.is_some() => {
                    // Where it stands is told once it stands still.
                    let _ = SetTimer(Some(hwnd), RESIZE_TIMER, self.settle_ms(), None);
                    LRESULT(0)
                }
                WM_ENTERSIZEMOVE if self.phone.is_some() => {
                    self.taken_hold();
                    LRESULT(0)
                }
                WM_SIZING if self.phone.is_some() => {
                    self.pull(hwnd, wp.0 as u32, &mut *(lp.0 as *mut RECT));
                    LRESULT(1)
                }
                screen::WM_APP_DRAWN => {
                    self.first_drawn(hwnd);
                    LRESULT(0)
                }
                screen::WM_APP_SCREEN => {
                    self.take_shape(hwnd);
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == screen::SHOW_TIMER => {
                    self.show(hwnd);
                    LRESULT(0)
                }
                WM_APP_GAME => {
                    self.take_pointer(hwnd, wp.0 != 0);
                    LRESULT(0)
                }
                // The picture moved or changed size (F11, Win+Arrow, another screen) while the
                // mouse is taken: it is kept in the picture as it is now.
                WM_MOVE if self.captured => {
                    self.clip_to_picture(hwnd);
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_TIMER if wp.0 == RESIZE_TIMER => {
                    let _ = KillTimer(Some(hwnd), RESIZE_TIMER);
                    if self.phone.is_some() {
                        self.settled(hwnd);
                    } else {
                        self.shared.ask_size();
                    }
                    LRESULT(0)
                }
                WM_APP_NOTE => {
                    // A busy note stays until the next; any other fades.
                    let _ = KillTimer(Some(hwnd), NOTE_TIMER);
                    if wp.0 == 0 {
                        self.note_fades = lp.0 as u64;
                        let stays = self.shared.note.lock().unwrap().as_deref().map_or(0, link::note_ms);
                        let _ = SetTimer(Some(hwnd), NOTE_TIMER, stays, None);
                    }
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == NOTE_TIMER => {
                    let _ = KillTimer(Some(hwnd), NOTE_TIMER);
                    if self.shared.note_seq.load(Ordering::SeqCst) == self.note_fades {
                        self.shared.note.lock().unwrap().take();
                        self.shared.repaint();
                    }
                    LRESULT(0)
                }
                WM_DROPFILES => {
                    self.dropped(HDROP(wp.0 as *mut core::ffi::c_void));
                    LRESULT(0)
                }
                WM_APP_DRAGGED => {
                    self.carry_out(hwnd);
                    LRESULT(0)
                }
                WM_APP_BACK => {
                    // What was copied here meanwhile has not reached it (Link::in_front).
                    if self.shared.front.load(Ordering::SeqCst) {
                        self.shared.link.in_front();
                    }
                    LRESULT(0)
                }
                WM_APP_TAKEN => {
                    self.carry_on(hwnd, wp.0);
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == SLIDE_TIMER => {
                    let s = &self.shared;
                    let now = s.top_bar.load(Ordering::SeqCst);
                    let next = if s.top_bar_down.load(Ordering::SeqCst) {
                        now.saturating_add(SLIDE_STEP).min(100)
                    } else {
                        now.saturating_sub(SLIDE_STEP)
                    };
                    s.top_bar.store(next, Ordering::SeqCst);
                    s.repaint();
                    if next == 0 || next == 100 {
                        let _ = KillTimer(Some(hwnd), SLIDE_TIMER);
                    }
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == HIDE_TIMER => {
                    let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                    self.shared.top_bar_leaving.store(false, Ordering::SeqCst);
                    // Not from under an open menu: the bar is looked at again once it closes.
                    if !self.shared.menu_open.load(Ordering::SeqCst) {
                        self.top_bar_up(hwnd, true);
                    }
                    LRESULT(0)
                }
                WM_EXITSIZEMOVE => {
                    let _ = KillTimer(Some(hwnd), RESIZE_TIMER);
                    if self.phone.is_some() {
                        self.let_go_of(hwnd);
                    } else {
                        self.shared.ask_size();
                    }
                    LRESULT(0)
                }
                // How large it is to be on the screen it is coming onto: Windows asks before it says it has.
                WM_GETDPISCALEDSIZE if self.phone.is_some() => {
                    let given = self.size_at(hwnd, wp.0 as u32, &mut *(lp.0 as *mut SIZE));
                    LRESULT(given as isize)
                }
                WM_DPICHANGED => {
                    let dpi = (wp.0 & 0xFFFF) as u32;
                    self.shared.scale_milli.store((dpi as f32 / 96.0 * 1000.0) as u32, Ordering::SeqCst);
                    let r = &*(lp.0 as *const RECT);
                    if self.full_screen() {
                        // Onto another screen: the whole of that one.
                        fill_screen(hwnd, Some(r));
                    } else {
                        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                    if self.phone.is_some() {
                        self.place_tips();
                        self.screen_changed();
                        self.settled(hwnd);
                    } else {
                        self.shared.ask_size();
                    }
                    LRESULT(0)
                }
                WM_DISPLAYCHANGE => {
                    // The screen's resolution changed under a full-screen window: all of it still.
                    if self.full_screen() {
                        fill_screen(hwnd, None);
                    }
                    if self.phone.is_some() {
                        // It may show more or fewer pictures a second now, or be smaller.
                        self.screen_changed();
                        let _ = SetTimer(Some(hwnd), RESIZE_TIMER, RESIZE_SETTLE_MS, None);
                    }
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_SETTINGCHANGE => {
                    let dark = dark_mode();
                    if self.shared.dark.swap(dark, Ordering::SeqCst) != dark {
                        let v: i32 = dark as i32;
                        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const i32 as *const _, 4);
                        self.shared.repaint();
                    }
                    self.colours_changed();
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                    self.colours_changed();
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
                WM_GETMINMAXINFO => {
                    let info = &mut *(lp.0 as *mut MINMAXINFO);
                    let s = self.shared.scale();
                    // Wide enough for the bar's buttons — Back, More, the icon, Sound,
                    // minimise, maximise, close — side by side, if nothing else.
                    info.ptMinTrackSize =
                        self.least_size().unwrap_or(POINT { x: (300.0 * s) as i32, y: (320.0 * s) as i32 });
                    LRESULT(0)
                }
                WM_PAINT => {
                    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                    let _ = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
                    let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
                    self.shared.repaint();
                    LRESULT(0)
                }
                WM_ERASEBKGND => LRESULT(1),
                WM_APP_NAMED => {
                    // Opened before its phone named it (a pin, at start), the window
                    // gave the taskbar its package for a name: a pin of it would be
                    // called that, and Windows keeps a pin's name as it was made.
                    if self.pinnable {
                        if let Some(store) = &self.props {
                            set_relaunch_name(store, &self.shared.label.lock().unwrap());
                        }
                    }
                    LRESULT(0)
                }
                WM_CLOSE | WM_APP_CLOSE | WM_APP_GONE if self.is_inside() => {
                    // The ✕ again under its question waits for the answer; anything else takes that down.
                    if msg != WM_CLOSE || !self.shared.asking.load(Ordering::SeqCst) {
                        self.hold(hwnd, msg);
                    }
                    LRESULT(0)
                }
                WM_CLOSE | WM_APP_CLOSE => {
                    if self.shared.linux {
                        // Asked of the app, which may want to save first; the window
                        // goes when its X window does. A second ✕ soon after closes it
                        // here, for an app that does not answer.
                        let mut asked = self.shared.asked_close.lock().unwrap();
                        let again = asked.is_some_and(|at| at.elapsed() < Duration::from_secs(6));
                        if !again {
                            *asked = Some(Instant::now());
                            drop(asked);
                            self.shared.send(wire::json(&json!({"t": "close", "app": "ask"})));
                            return LRESULT(0);
                        }
                    } else if msg == WM_CLOSE && self.phone.is_none() && self.shared.shows_app() {
                        return self.ask_to_close(hwnd);
                    }
                    self.close(hwnd, true);
                    LRESULT(0)
                }
                WM_APP_GONE => {
                    self.close(hwnd, false);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }
}

// ── the picture's thread ──

/// What only the window changed — pulled at its edge, the pointer on a button —
/// is drawn this often at most. A picture never waits for that: it is drawn as
/// it comes.
const REDRAW_EVERY: Duration = Duration::from_millis(8);
/// Pictures that come faster than they are decoded are decoded this long at
/// most before the newest of them is shown.
const BEHIND_AT_MOST: Duration = Duration::from_millis(25);
/// A picture that has waited here for so long is not decoded any more: this
/// computer decodes them slower than they come, and would show them later and
/// later.
const TOO_LATE: Duration = Duration::from_millis(400);
/// Too late twice within this time is how it goes here, and no hiccup.
const TOO_LATE_AGAIN: Duration = Duration::from_secs(30);
/// How often the phone is asked for a whole picture at most, and how long it
/// has to send it.
const WHOLE_AGAIN: Duration = Duration::from_secs(1);
/// How often the connection is made anew at most for want of a whole picture:
/// the first on a new one may take a while over a poor Wi‑Fi.
const ANEW_AGAIN: Duration = Duration::from_secs(10);

/// The pictures of the stream, each made from the one before it. Where one was
/// left out, or could not be decoded, the next that can be is a whole one, and
/// what comes before it is left out as well. The phone sends one by itself only
/// when a stream begins.
#[derive(Default)]
struct Chain {
    /// Since when one is missing: only a whole picture can be decoded now.
    broken: Option<Instant>,
    /// When the phone was last asked for a whole one.
    asked: Option<Instant>,
    /// When the connection was last made anew for one.
    anew: Option<Instant>,
    /// When pictures were last too late here.
    late: Option<Instant>,
}

/// What is done for a whole picture that is missing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mend {
    /// The phone is asked for one.
    Ask,
    /// The connection is made anew (`connect_anew`).
    Anew,
}

impl Chain {
    /// Whether a piece marked `flags` is decoded that came `waited` ago.
    fn takes(&self, flags: u8, waited: Duration) -> bool {
        flags & (wire::VIDEO_KEY | wire::VIDEO_CONFIG) != 0 || self.broken.is_none() && waited < TOO_LATE
    }

    /// A piece marked `flags` was decoded: from a whole picture on they are again.
    fn decoded(&mut self, flags: u8) {
        if flags & wire::VIDEO_KEY != 0 {
            self.broken = None;
        }
    }

    /// One that came at `came` was not decoded: true if this computer is too
    /// slow for what comes. Asked before `broke`: what is left out for want of a
    /// whole picture says nothing about that, nor does what was waiting already
    /// when one was last too late.
    fn too_slow(&mut self, came: Instant, now: Instant) -> bool {
        if self.broken.is_some() || now.duration_since(came) < TOO_LATE || self.late.is_some_and(|at| came <= at) {
            return false;
        }
        self.late.replace(now).is_some_and(|at| now.duration_since(at) < TOO_LATE_AGAIN)
    }

    /// One was not decoded.
    fn broke(&mut self, now: Instant) {
        self.broken.get_or_insert(now);
    }

    /// Nothing that was decoded is there any more, and the connection is being
    /// made anew already.
    fn begins_anew(&mut self, now: Instant) {
        (self.broken, self.asked, self.anew) = (Some(now), Some(now), Some(now));
    }

    /// What to do now for a whole picture, if one is missing. The phone is asked
    /// for it, and if that has not brought one in a second the connection is
    /// made anew: a phone whose screen stands still draws no more pictures,
    /// whatever it is asked, and the window would show for good what was there
    /// before the last tap.
    fn mends(&mut self, now: Instant) -> Option<Mend> {
        let since = self.broken?;
        let ago = |at: Option<Instant>| at.map_or(Duration::MAX, |at| now.duration_since(at));
        if ago(self.asked) < WHOLE_AGAIN {
            return None;
        }
        if self.asked.is_none_or(|at| at < since) {
            self.asked = Some(now);
            return Some(Mend::Ask);
        }
        if ago(self.anew) < ANEW_AGAIN {
            return None;
        }
        self.anew = Some(now);
        Some(Mend::Anew)
    }
}

/// The connection made again over the way it has, on a thread of its own: on a
/// new one the phone's picture begins with a whole one, also while nothing
/// changes on the phone.
fn connect_anew(link: &Arc<Link>) {
    let link = link.clone();
    let _ = std::thread::Builder::new().name("app-anew".into()).spawn(move || {
        if let Err(e) = link::reconnect(&link, link.route(), false) {
            log::warn!("apps: the picture could not begin anew: {e:?}");
            link.ask_key_frame();
        }
    });
}

/// How long to wait before each try to draw the window again after the GPU
/// went away: its driver may take a moment longer to be back than the pictures
/// made with it take to fail.
const DRAWN_AGAIN: [Duration; 4] =
    [Duration::ZERO, Duration::from_millis(300), Duration::from_secs(1), Duration::from_secs(3)];

/// How long a turned phone's first picture is held for the window to turn with
/// it, and how long the window waits for that picture before it turns alone.
const TURN_HOLDS: Duration = Duration::from_millis(300);
const TURN_WAITS: Duration = Duration::from_millis(1500);

/// Where a phone that was turned stands with its window.
#[derive(Clone, Copy, PartialEq)]
enum Turning {
    No,
    /// Its new shape is known, and no picture of it has come yet.
    Waits(Instant),
    /// The picture is here, and the window is taking the shape.
    Holds(Instant),
}

/// What draws the window, or why nothing on this computer does.
fn renderer(shared: &Shared, icon: Option<&[u8]>) -> Result<render::Renderer, String> {
    let (w, h) = *shared.client.lock().unwrap();
    render::Renderer::new(shared.hwnd(), w, h, icon).map_err(|e| {
        log::error!("apps: {}: no picture on this computer's GPU: {e}", shared.label.lock().unwrap());
        let what = if shared.phone.is_some() { "your phone" } else { "the app" };
        format!("This computer's graphics could not show {what}: {e}")
    })
}

/// What draws the window after the GPU went away under it. None if nothing on
/// this computer does any more: the window goes then, since one that stands
/// still for good is worse than none.
fn renderer_again(shared: &Shared, icon: Option<&[u8]>) -> Option<render::Renderer> {
    let mut failed = Vec::new();
    for pause in DRAWN_AGAIN {
        thread::sleep(pause);
        if shared.link.closing() {
            return None;
        }
        match renderer(shared, icon) {
            Ok(r) => return Some(r),
            Err(why) => failed.push(why),
        }
    }
    // Each failure is said, and only now that no try is left: the program around
    // the phone's screen gives up at the third, and shows it another way.
    for why in failed {
        shared.link.failed(why);
    }
    unsafe {
        let _ = PostMessageW(Some(shared.hwnd()), WM_APP_CLOSE, WPARAM(0), LPARAM(0));
    }
    None
}

fn render_thread(shared: Arc<Shared>, rx: Receiver<RenderMsg>, icon: Option<Vec<u8>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    if shared.phone.is_some() {
        urgent();
    }
    let mut r = match renderer(&shared, icon.as_deref()) {
        Ok(r) => r,
        Err(why) => return shared.link.failed(why),
    };
    // Something about the window changed since it was last drawn, and when that was.
    let mut dirty = true;
    let mut drawn_at: Option<Instant> = None;
    // A picture is decoded that has not been drawn yet, and since when there is one.
    let mut fresh: Option<Instant> = None;
    let mut turn = Turning::No;
    let mut frames = 0u64;
    let mut stats_at = Instant::now();
    let mut decode_us = 0u128;
    let mut chain = Chain::default();
    // The newest picture's timestamp, until it has been shown once.
    let mut unshown_pts: Option<u64> = None;
    // How old each picture was when it was presented, ms.
    let mut ages: Vec<f64> = Vec::new();
    // Pictures presented and not yet seen on the screen: DXGI's count for each, and its timestamp.
    let mut on_the_way: std::collections::VecDeque<(u32, u64)> = std::collections::VecDeque::new();
    // How old each was when Windows put it on the screen — the refresh it went out at — ms.
    let mut on_screen: Vec<f64> = Vec::new();
    loop {
        // How long there is nothing to do here but wait for what comes.
        let mut wait = match (fresh, dirty) {
            (Some(_), _) => Duration::ZERO,
            (None, true) => drawn_at.map_or(Duration::ZERO, |at| REDRAW_EVERY.saturating_sub(at.elapsed())),
            (None, false) => Duration::from_millis(250),
        };
        match turn {
            Turning::No => {}
            Turning::Waits(since) => wait = wait.min(TURN_WAITS.saturating_sub(since.elapsed())),
            Turning::Holds(since) => wait = TURN_HOLDS.saturating_sub(since.elapsed()),
        }
        let mut next = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Everything that has come, before drawing once: a backlog is decoded
        // and only its newest picture shown.
        let mut quit = false;
        while let Some(m) = next.take() {
            match m {
                RenderMsg::Video(flags, pts, data, came) => {
                    let t0 = Instant::now();
                    let waited = t0.duration_since(came);
                    let unit = if chain.takes(flags, waited) {
                        r.decode(&data, pts, flags & wire::VIDEO_CONFIG != 0)
                    } else {
                        render::Unit::Not
                    };
                    match unit {
                        render::Unit::Picture => {
                            chain.decoded(flags);
                            fresh.get_or_insert(t0);
                            frames += 1;
                            unshown_pts = Some(pts);
                            if let Turning::Waits(_) = turn {
                                turn = Turning::Holds(Instant::now());
                                shared.take_shape();
                            }
                        }
                        render::Unit::Nothing => chain.decoded(flags),
                        render::Unit::Not => {
                            if chain.too_slow(came, t0) {
                                shared.link.falls_behind();
                            }
                            chain.broke(t0);
                        }
                    }
                    if flags & wire::VIDEO_OWED != 0 {
                        shared.link.decoded();
                    }
                    decode_us += t0.elapsed().as_micros();
                }
                RenderMsg::Format(coded, content) => {
                    r.video_format(coded, content);
                    if !r.has_decoder() {
                        if shared.phone.is_some() {
                            // For the program around it: another way to show the phone may do.
                            shared.link.failed("this computer could not decode your phone's picture".into());
                        } else {
                            shared.say(Some("This computer could not decode the app's picture.".into()));
                        }
                    }
                }
                RenderMsg::Turn => turn = Turning::Waits(Instant::now()),
                RenderMsg::Repaint => dirty = true,
                RenderMsg::Quit => quit = true,
            }
            if quit || fresh.is_some_and(|since| since.elapsed() >= BEHIND_AT_MOST) {
                break;
            }
            next = rx.try_recv().ok();
        }
        if quit {
            break;
        }
        // One that is away begins with a whole picture by itself when it is back.
        if !shared.link.is_lost() && !shared.link.is_silent() {
            match chain.mends(Instant::now()) {
                Some(Mend::Ask) => shared.link.ask_key_frame(),
                Some(Mend::Anew) => {
                    log::info!("apps: {}: no whole picture came in a second; its connection is made anew", shared.label.lock().unwrap());
                    connect_anew(&shared.link);
                }
                None => {}
            }
        }
        match turn {
            Turning::Waits(since) if since.elapsed() >= TURN_WAITS => {
                turn = Turning::No;
                shared.take_shape();
            }
            Turning::Holds(since) => {
                let taken = shared.phone.as_ref().is_none_or(|p| !p.turning.load(Ordering::SeqCst));
                if !taken && since.elapsed() < TURN_HOLDS {
                    continue;
                }
                turn = Turning::No;
            }
            _ => {}
        }
        let due = dirty && drawn_at.is_none_or(|at| at.elapsed() >= REDRAW_EVERY);
        if fresh.is_some() || due {
            let (w, h) = *shared.client.lock().unwrap();
            if let Err(e) = r.resize(w, h) {
                log::warn!("apps: resizing the picture: {e}");
            }
            let _ = r.set_scale(shared.scale());
            let message = shared.message.lock().unwrap().clone();
            let label = shared.label.lock().unwrap().clone();
            let note = shared.note.lock().unwrap().clone();
            let device = shared.device.lock().unwrap().clone();
            // The phone is away: what is said on its last picture, unless the app has something better to say.
            let away = (shared.phone.is_some() && (shared.link.is_lost() || shared.link.is_silent()))
                .then(|| message.clone().unwrap_or_else(|| format!("Waiting for {label}…")));
            let look = render::Look {
                label: &label,
                device: &device,
                active: shared.active.load(Ordering::SeqCst),
                maximized: shared.maximized.load(Ordering::SeqCst),
                hover: Hit::from_code(shared.hover.load(Ordering::SeqCst)),
                pressed: Hit::from_code(shared.pressed.load(Ordering::SeqCst)),
                dark: shared.dark.load(Ordering::SeqCst),
                message: if r.has_picture() { None } else { message.as_deref() },
                note: note.as_deref(),
                full_screen: shared.full_screen.load(Ordering::SeqCst),
                top_bar: shared.top_bar.load(Ordering::SeqCst) as f32 / 100.0,
                muted: shared.muted.load(Ordering::SeqCst),
                phone: shared.phone.is_some(),
                shape: shared.screen_shape(),
                contrast: shared.phone.as_ref().is_some_and(|p| p.contrast.load(Ordering::SeqCst)),
                away: away.as_deref().filter(|_| unshown_pts.is_none()),
            };
            let drawn = r.draw(&look);
            if let Err(e) = &drawn {
                log::warn!("apps: drawing: {e}");
            }
            if drawn_at.is_none() {
                if shared.phone.is_some() {
                    unsafe {
                        let _ = PostMessageW(Some(shared.hwnd()), screen::WM_APP_DRAWN, WPARAM(0), LPARAM(0));
                    }
                }
                r.make_decoder();
            }
            (dirty, fresh, drawn_at) = (false, None, Some(Instant::now()));
            if let (Some(p), Some(size)) = (&shared.phone, r.picture_size()) {
                *p.picture.lock().unwrap() = size;
            }
            if let Some(pts) = unshown_pts.take() {
                if drawn.is_ok() && r.has_picture() {
                    // Presented: the first one is the window's "on screen", timed from
                    // the click; the first after its connection went, its return.
                    let was_lost = shared.link.is_lost();
                    if !shared.link.is_live() || was_lost {
                        shared.message.lock().unwrap().take();
                        shared.link.shown();
                    }
                    if was_lost && !shared.link.is_lost() {
                        shared.is_back();
                    }
                    if let Some(age) = shared.link.age_ms(pts) {
                        ages.push(age);
                    }
                    if let Some(n) = r.present_count() {
                        on_the_way.push_back((n, pts));
                        if on_the_way.len() > 32 {
                            on_the_way.pop_front();
                        }
                    }
                }
            }
        }
        if r.is_gone() {
            log::warn!("apps: {}: the GPU went away; its window begins anew on it", shared.label.lock().unwrap());
            // The old one first: a window has one swap chain.
            r.let_go();
            let Some(again) = renderer_again(&shared, icon.as_deref()) else { return };
            r = again;
            on_the_way.clear();
            dirty = true;
            chain.begins_anew(Instant::now());
            connect_anew(&shared.link);
        }
        // Which of them Windows has put on the screen since, and when.
        if let Some(&(oldest, _)) = on_the_way.front() {
            if let Some((count, at)) = r.on_screen().filter(|&(c, _)| c >= oldest) {
                let at_us = qpc_to_us(at);
                while let Some(&(n, pts)) = on_the_way.front() {
                    if n > count {
                        break;
                    }
                    on_the_way.pop_front();
                    if n == count {
                        if let Some(age) = shared.link.age_ms_at(pts, at_us) {
                            on_screen.push(age);
                        }
                    }
                }
            }
        }
        if stats_at.elapsed() >= Duration::from_secs(10) && frames > 0 {
            let (median, p95) = link::percentiles(&mut ages);
            let (seen, seen95) = link::percentiles(&mut on_screen);
            let ms = |v: Option<f64>| v.map(|m| format!("{m:.1} ms")).unwrap_or_else(|| "?".into());
            log::info!(
                "apps: {}: {} frames in {:.0}s, decode {:.2} ms each; after the phone composed them, presented {} (p95 {}), on the screen {} (p95 {})",
                shared.label.lock().unwrap(),
                frames,
                stats_at.elapsed().as_secs_f32(),
                decode_us as f64 / frames as f64 / 1000.0,
                ms(median),
                ms(p95),
                ms(seen),
                ms(seen95),
            );
            frames = 0;
            decode_us = 0;
            ages.clear();
            on_screen.clear();
            stats_at = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What came while the ✕'s question was up outranks its answer: the app
    /// gone on the phone first, then this app quitting — never an OK.
    #[test]
    fn what_came_under_the_question_outranks_its_answer() {
        assert_eq!(answered(0, true), Answered::End);
        assert_eq!(answered(0, false), Answered::Keep);
        assert_eq!(answered(WM_APP_CLOSE, true), Answered::HandBack);
        assert_eq!(answered(WM_APP_CLOSE, false), Answered::HandBack);
        assert_eq!(answered(WM_APP_GONE, true), Answered::Gone);
        assert_eq!(answered(WM_APP_GONE, false), Answered::Gone);
    }

    /// Where one picture is left out, all are up to the next whole one that is decoded.
    #[test]
    fn a_picture_left_out_costs_those_after_it_up_to_the_next_whole_one() {
        let (soon, now) = (Duration::from_millis(5), Instant::now());
        let mut chain = Chain::default();
        assert!(chain.takes(wire::VIDEO_CONFIG, soon) && chain.takes(wire::VIDEO_KEY, soon) && chain.takes(0, soon));
        assert!(!chain.takes(0, TOO_LATE));
        chain.broke(now);
        assert!(!chain.takes(0, soon));
        assert!(chain.takes(wire::VIDEO_CONFIG, soon));
        chain.decoded(wire::VIDEO_CONFIG);
        assert!(!chain.takes(0, soon));
        // The whole one is taken however long it waited; one that cannot be decoded mends nothing.
        assert!(chain.takes(wire::VIDEO_KEY, TOO_LATE * 2));
        chain.broke(now);
        assert!(!chain.takes(0, soon));
        chain.decoded(wire::VIDEO_KEY);
        assert!(chain.takes(0, soon));
    }

    /// The phone is asked for a whole picture at once, and has a second for it:
    /// one whose screen stands still sends none, but on a new connection it does.
    #[test]
    fn a_whole_picture_that_does_not_come_is_worth_a_new_connection() {
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        let mut chain = Chain::default();
        assert_eq!(chain.mends(now), None, "none is missing");
        chain.broke(now);
        assert_eq!([0, 20, 999].map(|ms| chain.mends(after(ms))), [Some(Mend::Ask), None, None]);
        chain.broke(after(999));
        assert_eq!([1000, 1016, 10_999].map(|ms| chain.mends(after(ms))), [Some(Mend::Anew), None, None], "once");
        assert_eq!(chain.mends(after(11_000)), Some(Mend::Anew), "and again later");
        // It has come, and the next that is missing is asked for again, a second after the last at the soonest.
        chain.decoded(wire::VIDEO_KEY);
        assert_eq!(chain.mends(after(30_000)), None);
        chain.broke(after(30_000));
        assert_eq!(chain.mends(after(30_000)), Some(Mend::Ask));
        chain.decoded(wire::VIDEO_KEY);
        chain.broke(after(30_500));
        assert_eq!([30_500, 31_000, 32_000].map(|ms| chain.mends(after(ms))), [None, Some(Mend::Ask), Some(Mend::Anew)]);
        // Drawn anew after the GPU went away, its connection is being made anew already.
        let mut chain = Chain::default();
        chain.begins_anew(now);
        assert!(!chain.takes(0, Duration::ZERO));
        assert_eq!([0, 5000, 10_000].map(|ms| chain.mends(after(ms))), [None, None, Some(Mend::Anew)]);
    }

    #[test]
    fn a_computer_that_is_late_once_is_not_a_slow_one() {
        let (mut chain, now) = (Chain::default(), Instant::now());
        // A whole picture is there again after each.
        let mut late = |came: Duration, looked_at: Duration| {
            let slow = chain.too_slow(now + came, now + looked_at);
            chain.broke(now + looked_at);
            assert!(!chain.too_slow(now + looked_at, now + looked_at + TOO_LATE), "left out for the sake of one before it");
            chain.decoded(wire::VIDEO_KEY);
            slow
        };
        let s = Duration::from_secs;
        assert!(!late(s(0), s(1)));
        assert!(!late(s(1), s(2)), "it was waiting already when the first was too late");
        assert!(!late(s(40), s(41)));
        assert!(late(s(45), s(46)));
        // Not decoded for another reason, it was not late.
        assert!(!Chain { late: Some(now), ..Chain::default() }.too_slow(now + s(5), now + s(5)));
    }

    /// Whatever comes while a menu is open or a drag is under way waits for its end, and one has its way then.
    #[test]
    fn of_what_would_close_the_window_the_weightiest_has_its_way() {
        assert_eq!(weightier(0, WM_CLOSE), WM_CLOSE);
        assert_eq!(weightier(WM_CLOSE, WM_APP_CLOSE), WM_APP_CLOSE);
        assert_eq!(weightier(WM_APP_CLOSE, WM_CLOSE), WM_APP_CLOSE);
        assert_eq!(weightier(WM_APP_CLOSE, WM_APP_GONE), WM_APP_GONE);
        assert_eq!(weightier(WM_APP_GONE, WM_APP_CLOSE), WM_APP_GONE);
    }
}
