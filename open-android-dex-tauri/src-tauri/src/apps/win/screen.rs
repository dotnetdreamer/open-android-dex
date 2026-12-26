//! What a window of the phone's own screen has of its own (doc/phone-screen.md).
//!
//! It is the same window as an app's (mod.rs), with one difference that
//! everything here comes from: nothing on the phone gets the window's size.
//! The phone's screen has a shape of its own, so the window has that shape,
//! keeps it while it is pulled at an edge, and turns when the phone is turned.
//!
//! What the window keeps is how long the longer side of its picture is, in
//! points: that is what the person gave it. Its size follows from that and from
//! the phone's shape, as far as the computer's screen has room, so that a phone
//! turned on its side and back again is as large as it was before. Maximised,
//! snapped to a side or full screen the window is as large as Windows makes it,
//! and what the picture leaves of that is black.
//!
//! The picture is always as many pixels wide and high as the phone's own
//! picture has for the room it is told (`shape::shown_by_phone`). So it is shown
//! one pixel for one, and there is no black line beside it.
//!
//! The first button is a finger. Nothing is told of a pointer that presses
//! nothing, the right button is Back and the middle one Home.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use windows::core::{w, BOOL, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, SIZE, VARIANT_TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow, ScreenToClient, DEVMODEW,
    ENUM_CURRENT_SETTINGS, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_PreventPinning};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Variant::VT_BOOL;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SendInput, SetCapture, INPUT, INPUT_MOUSE};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::game::engine::Finger;
use super::super::keys::{self, Mods};
use super::super::link::{Panel, Room, ScreenSpec};
use super::super::place::{place_for, At};
use super::super::{shape, sound, wire};
use super::frame::{self, Hit};
use super::{borders, mods, Geometry, Ui};

/// The phone has said what shape its screen has, and the window is to take it.
pub const WM_APP_SCREEN: u32 = WM_APP + 9;
/// The window's first own picture is in it.
pub const WM_APP_DRAWN: u32 = WM_APP + 10;
/// The window shows itself now, even if the phone has not said its shape: a
/// click that nothing follows is made again.
pub const SHOW_TIMER: usize = 7;
const SHOWS_ANYWAY_MS: u32 = 300;

/// A phone's shape, until the phone has said its own.
const A_PHONE: (u32, u32) = (1080, 2340);
/// The least a picture may be made, in points: wide enough for the bar's
/// buttons, and its longer side long enough to see something on it.
const NARROWEST: f64 = 236.0;
const SHORTEST: f64 = 320.0;
/// How far beside the picture a press still counts as on its edge, in points:
/// a finger that comes in from the edge of a phone begins there too.
const EDGE: f32 = 12.0;
/// The least turn of the wheel that is told to the phone, in notches: it does
/// not see smaller ones, so a touchpad's are added up.
const LEAST_TURN: f32 = 0.02;

const MENU_RECENTS: usize = 20;
const MENU_NOTIFICATIONS: usize = 21;
const MENU_QUICK_SETTINGS: usize = 22;
const MENU_DARK: usize = 23;
const MENU_SET_UP_FILES: usize = 24;
/// The sound's choices, in More where the bar has no room for their button.
const MENU_SOUND: usize = 100;

// ── its shape and its size ──

/// What is around the picture in the window's outer rectangle: the borders
/// Windows adds at its sides and below, and the bar above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edges {
    side: i32,
    top: i32,
    bottom: i32,
}

impl Edges {
    pub fn at(dpi: u32) -> Edges {
        let (side, bottom) = borders(dpi);
        Edges { side, top: frame::height(dpi as f32 / 96.0), bottom }
    }

    /// The window around a picture.
    fn around(&self, p: At) -> RECT {
        RECT { left: p.x - self.side, top: p.y - self.top, right: p.x + p.w + self.side, bottom: p.y + p.h + self.bottom }
    }

    /// The picture in a window.
    fn picture_in(&self, r: &RECT) -> At {
        At {
            x: r.left + self.side,
            y: r.top + self.top,
            w: r.right - r.left - 2 * self.side,
            h: r.bottom - r.top - self.top - self.bottom,
        }
    }

    /// Where a picture has room under its bar in a screen's free part. The
    /// borders are not counted: Windows shows a line of them at most.
    fn room(&self, free: At) -> At {
        At { x: free.x, y: free.y + self.top, w: free.w, h: free.h - self.top }
    }
}

/// The picture of a screen of `shape` with its longer side about `long`, or as
/// large as fits in `room`: of a size that the phone's picture has to the pixel
/// once it is told this very one as the room there is, so that it is shown one
/// for one, and no line beside it stays black.
fn picture(long: f64, shape: (u32, u32), room: (i32, i32)) -> (i32, i32) {
    let (w, h) = shape::sized(long, shape, (room.0 as f64, room.1 as f64));
    let fits = |w: i32, h: i32| w <= room.0 && h <= room.1;
    // A pixel more than the phone's own screen has is not worth enlarging for.
    if w <= shape.0 as f64 + 1.0 && h <= shape.1 as f64 + 1.0 {
        // A whole number that came out of a reckoning a hair more is that number.
        let long = (long - 1e-6).ceil().max(1.0) as u32;
        let mut ask = (long.min(room.0.max(1) as u32), long.min(room.1.max(1) as u32));
        loop {
            let (w, h) = shape::shown_by_phone(shape, ask);
            if fits(w as i32, h as i32) || ask.0.min(ask.1) <= 2 {
                return (w as i32, h as i32);
            }
            ask = (ask.0 - 1, ask.1 - 1);
        }
    }
    // Larger than the phone's own screen it is enlarged here, and any whole
    // pixels of the shape do: the shorter side's, and the longer one's from it.
    let upright = shape.0 <= shape.1;
    let ratio = shape.0.max(shape.1) as f64 / shape.0.min(shape.1).max(1) as f64;
    let mut short = (if upright { w } else { h }).round().max(1.0) as i32;
    loop {
        let longer = (short as f64 * ratio).round() as i32;
        let (w, h) = if upright { (short, longer) } else { (longer, short) };
        if fits(w, h) || short <= 1 {
            return (w, h);
        }
        short -= 1;
    }
}

/// The least the longer side of a picture of `shape` may be, in points.
fn least(shape: (u32, u32)) -> f64 {
    let (w, h) = (shape.0.max(1) as f64, shape.1.max(1) as f64);
    (NARROWEST * w.max(h) / w).max(SHORTEST)
}

/// The window's rectangle as it is pulled at an edge or a corner (WM_SIZING),
/// with the phone's shape kept: an edge says how wide or how high the picture
/// is, a corner whichever makes it larger, and the sides not pulled stay where
/// they are. No smaller than `least`, no larger than has room on the screen.
fn pulled(r: RECT, edge: u32, shape: (u32, u32), edges: &Edges, least: f64, room: (i32, i32)) -> RECT {
    let p = edges.picture_in(&r);
    let (sw, sh) = (shape.0.max(1) as f64, shape.1.max(1) as f64);
    let (by_width, by_height) = (p.w.max(1) as f64 / sw, p.h.max(1) as f64 / sh);
    let k = match edge {
        WMSZ_LEFT | WMSZ_RIGHT => by_width,
        WMSZ_TOP | WMSZ_BOTTOM => by_height,
        _ => by_width.max(by_height),
    };
    let (w, h) = picture((k * sw.max(sh)).max(least), shape, room);
    let (outer_w, outer_h) = (w + 2 * edges.side, h + edges.top + edges.bottom);
    let mut out = r;
    if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
        out.left = r.right - outer_w;
    } else {
        out.right = r.left + outer_w;
    }
    if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
        out.top = r.bottom - outer_h;
    } else {
        out.bottom = r.top + outer_h;
    }
    out
}

/// How large the picture can get as it is pulled at `edge`: to where the free
/// part of the screen ends on the side it grows to — with its shape kept, the
/// bar or the lower edge would leave the screen otherwise, far from the hand
/// that pulls. A window that hung over that end before may go on doing it.
fn reach(r: &RECT, edge: u32, edges: &Edges, before: (u32, u32), room: At) -> (i32, i32) {
    let p = edges.picture_in(r);
    let to_left = matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT);
    let up = matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT);
    let w = if to_left { p.x + p.w - room.x } else { room.x + room.w - p.x };
    let h = if up { p.y + p.h - room.y } else { room.y + room.h - p.y };
    let or_all = |to_the_end: i32, before: u32, all: i32| if to_the_end >= before as i32 { to_the_end.min(all) } else { all };
    (or_all(w, before.0, room.w), or_all(h, before.1, room.h))
}

/// The window with a picture of `size` in place of `r`, its bar still under
/// the pointer (`x`), as far along as it was.
fn given_back(r: RECT, x: i32, size: (i32, i32), edges: &Edges) -> RECT {
    let along = ((x - r.left) as f64 / (r.right - r.left).max(1) as f64).clamp(0.0, 1.0);
    let (w, h) = (size.0 + 2 * edges.side, size.1 + edges.top + edges.bottom);
    let left = x - (along * w as f64).round() as i32;
    RECT { left, top: r.top, right: left + w, bottom: r.top + h }
}

/// Where the picture goes when the phone has `shape` from now on: about the
/// middle of where it was, `long` as before, and on the screen, in `room`.
fn turned(was: At, long: f64, shape: (u32, u32), room: At) -> At {
    let (w, h) = picture(long, shape, (room.w, room.h));
    shape::within(At { x: was.x + (was.w - w) / 2, y: was.y + (was.h - h) / 2, w, h }, room)
}

/// A point in the client area as a point in a picture that is `at` there, and
/// whether it is on it. One beside it is taken to its nearest edge.
fn in_picture(x: i32, y: i32, at: &RECT) -> ((i32, i32), bool) {
    let on = x >= at.left && x < at.right && y >= at.top && y < at.bottom;
    let near = |v: i32, low: i32, high: i32| v.clamp(low, (high - 1).max(low)) - low;
    ((near(x, at.left, at.right), near(y, at.top, at.bottom)), on)
}

// ── the computer's screens ──

/// A monitor's free part — all of it but the taskbar — and its dots per inch.
fn free_part(monitor: HMONITOR) -> (At, u32) {
    unsafe {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let r = info.rcWork;
        (At { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }, dx.max(96))
    }
}

/// The monitor a place is on, by its middle.
fn monitor_of(at: At) -> HMONITOR {
    unsafe { MonitorFromPoint(POINT { x: at.x + at.w / 2, y: at.y + at.h / 2 }, MONITOR_DEFAULTTONEAREST) }
}

/// How many pictures a second a monitor shows, within what a phone is asked for.
fn refresh_rate(monitor: HMONITOR) -> u32 {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        let known = GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
            && EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        // 59 is Windows' word for 59.94, and a remote desktop has fewer than any screen.
        if known { mode.dmDisplayFrequency.clamp(60, 120) } else { 60 }
    }
}

/// Enough of a window's bar is on a screen to take it by.
fn within_reach(at: At, bar: i32) -> bool {
    let (left, right) = (at.x + at.w / 4, at.x + at.w * 3 / 4);
    let strip = RECT { left, top: at.y - bar, right, bottom: at.y - bar / 2 };
    unsafe { !MonitorFromRect(&strip, MONITOR_DEFAULTTONULL).is_invalid() }
}

/// Where the window opens: with its picture where it is told, else where the
/// first window of a phone goes on the screen it is told, or the pointer's.
pub fn geometry(spec: &ScreenSpec) -> Geometry {
    let monitor = match spec.at.or(spec.room) {
        Some(at) => monitor_of(at),
        None => unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        },
    };
    let (free, dpi) = free_part(monitor);
    let edges = Edges::at(dpi);
    let at = spec.at.unwrap_or_else(|| place_for(spec.room.unwrap_or(free), A_PHONE, spec.slot, edges.top));
    // A screen that was there the last time may be gone.
    let at = if within_reach(at, edges.top) { at } else { shape::within(at, edges.room(free)) };
    let r = edges.around(at);
    Geometry {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
        scale: dpi as f32 / 96.0,
        client: (at.w as u32, (at.h + edges.top) as u32),
        max: false,
    }
}

/// The room for the picture in a window that opens so.
fn picture_in(geo: &Geometry) -> (u32, u32) {
    (geo.client.0, geo.client.1.saturating_sub(frame::height(geo.scale) as u32))
}

// ── what the window's threads share ──

pub struct Shown {
    /// The phone was turned and the window has not taken the new shape yet. A
    /// press meanwhile would land anywhere, so there is none.
    pub turning: AtomicBool,
    /// How large the picture is that is on the screen: where it is in the
    /// window, and what is on a point of it, follow from that.
    pub picture: Mutex<(u32, u32)>,
    /// The room for the picture, as the window's own thread last reckoned it:
    /// for the link, which asks from threads of its own.
    pub room: Mutex<Room>,
    /// Whether the phone's own panel is dark while its screen goes on here.
    pub panel: AtomicU8,
    /// Our app is not on the phone, as far as the phone has said: files cannot be
    /// dragged to and from its apps, and More offers to set that up.
    pub no_files: AtomicBool,
    /// A contrast theme is on: the bar has the system's own colours.
    pub contrast: AtomicBool,
}

/// What `Shown::panel` says: the phone cannot do it (or has not said), its panel is on, it is dark.
const PANEL_STAYS: u8 = 0;
const PANEL_ON: u8 = 1;
const PANEL_DARK: u8 = 2;

impl Shown {
    pub fn new(geo: &Geometry) -> Shown {
        let (w, h) = picture_in(geo);
        let fps = refresh_rate(monitor_of(At { x: geo.x, y: geo.y, w: geo.w, h: geo.h }));
        Shown {
            turning: AtomicBool::new(false),
            picture: Mutex::new((0, 0)),
            room: Mutex::new(Room { w, h, turned: (h, w), fps }),
            panel: AtomicU8::new(PANEL_STAYS),
            no_files: AtomicBool::new(false),
            contrast: AtomicBool::new(contrast_theme()),
        }
    }

    pub fn dark(&self, on: bool, can: bool) {
        let panel = if !can { PANEL_STAYS } else if on { PANEL_DARK } else { PANEL_ON };
        self.panel.store(panel, Ordering::SeqCst);
    }
}

/// Whether the person has one of Windows' contrast themes on.
pub fn contrast_theme() -> bool {
    /// WinUser.h's, which the windows crate files under its Accessibility module.
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: PWSTR,
    }
    const HCF_HIGHCONTRASTON: u32 = 1;
    let mut hc = HighContrast { size: std::mem::size_of::<HighContrast>() as u32, flags: 0, scheme: PWSTR::null() };
    let asked = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.size, Some(&mut hc as *mut HighContrast as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    asked.is_ok() && hc.flags & HCF_HIGHCONTRASTON != 0
}

// ── what its own thread keeps ──

pub struct Phone {
    /// The shape the window has: the phone's, once it is `known`.
    shape: (u32, u32),
    known: bool,
    /// How long the longer side of its picture is, as the person left it, in points.
    long: f64,
    /// Where it was told to open, and how.
    at: Option<At>,
    room: Option<At>,
    slot: u32,
    behind: bool,
    /// Where its picture was before it last turned.
    before: Option<Before>,
    /// The person has hold of it, moving it or pulling at an edge; and a shape
    /// that came meanwhile.
    held: bool,
    late: bool,
    /// The computer's screen is another one since it last stood still, or another size.
    other_screen: bool,
    /// Pulled at an edge since it was taken hold of, and how large the picture was then.
    pulled: bool,
    before_pull: (u32, u32),
    /// Its picture's place as last told to the app.
    told: Option<At>,
    /// Its place and its shape are right, something is drawn in it: with both
    /// it is shown.
    placed: bool,
    drawn: bool,
    visible: bool,
    /// Windows' own hover texts for the bar's buttons.
    tips: Option<Tips>,
    /// Turns of the wheel too small to be told yet: sideways, up and down.
    wheel: (f32, f32),
    /// The first button went down beside the picture and is held: it becomes a
    /// finger when it comes in.
    beside: bool,
    /// The buttons that went down for game controls (apps/game): theirs until
    /// they are let go, also where the controls went off meanwhile.
    for_game: u8,
    /// Where one of the bar's buttons was pressed: pulled from there, it takes the window along.
    grip: POINT,
    /// The fingers on the picture, on a computer with a touch screen.
    touches: Vec<Touch>,
}

/// Where a window's picture was before the phone was turned, and in which shape.
#[derive(Clone, Copy)]
struct Before {
    at: At,
    shape: (u32, u32),
    /// Where the turn has brought it since; None while it is still on its way.
    turned_to: Option<At>,
}

impl Before {
    /// Where the picture, `now` there, goes as the phone is turned to `shape`:
    /// back where it was in that shape, if nothing has moved the window since —
    /// a hand, Windows' own keys for it, a program that arranges windows — and
    /// a screen is still there.
    fn back(&self, shape: (u32, u32), now: Option<At>, there: impl Fn(At) -> bool) -> Option<At> {
        let stood_still = self.turned_to.is_none() || self.turned_to == now;
        (stood_still && shape::same_shape(self.shape, shape) && there(self.at)).then_some(self.at)
    }
}

/// One finger, or a pen, on this computer's own touch screen.
struct Touch {
    /// Windows' number for it, for as long as it touches.
    pointer: u32,
    on: Finger,
}

impl Phone {
    pub fn new(spec: &ScreenSpec, geo: &Geometry) -> Phone {
        let (w, h) = picture_in(geo);
        Phone {
            shape: if spec.at.is_some() { (w, h) } else { A_PHONE },
            known: false,
            long: w.max(h) as f64 / geo.scale as f64,
            at: spec.at,
            room: spec.room,
            slot: spec.slot,
            behind: spec.behind,
            before: None,
            held: false,
            late: false,
            other_screen: false,
            pulled: false,
            before_pull: (w, h),
            told: None,
            placed: spec.at.is_some(),
            drawn: false,
            visible: false,
            tips: None,
            wheel: (0.0, 0.0),
            beside: false,
            for_game: 0,
            grip: POINT::default(),
            touches: Vec::new(),
        }
    }

    /// The person has hold of it: moves it, or pulls at an edge.
    pub fn held(&self) -> bool {
        self.held
    }
}

/// How the window stands on the computer's screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Standing {
    /// Anywhere, with the size the person gave it.
    Free,
    /// At a side or in a corner, where Windows put it.
    Snapped,
    Maximized,
    Minimized,
    FullScreen,
}

/// Whether Windows has the window at a side or in a corner of the screen. It
/// says so itself from Windows 10 1903 on; before that, a window it put there
/// is not where it says the window goes when it is restored.
fn snapped(hwnd: HWND) -> bool {
    type Arranged = unsafe extern "system" fn(HWND) -> BOOL;
    static ARRANGED: std::sync::OnceLock<Option<Arranged>> = std::sync::OnceLock::new();
    let arranged = ARRANGED.get_or_init(|| unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
        GetProcAddress(user32, PCSTR(c"IsWindowArranged".as_ptr() as *const u8)).map(|f| std::mem::transmute::<_, Arranged>(f))
    });
    unsafe {
        if let Some(arranged) = arranged {
            return arranged(hwnd).as_bool();
        }
        let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let mut now = RECT::default();
        if GetWindowPlacement(hwnd, &mut p).is_err() || GetWindowRect(hwnd, &mut now).is_err() {
            return false;
        }
        let (n, off) = (p.rcNormalPosition, workspace(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)));
        (n.left + off.0, n.top + off.1, n.right + off.0, n.bottom + off.1) != (now.left, now.top, now.right, now.bottom)
    }
}

/// How far a window's placement is counted from the screen's own corner: by the
/// free part of the monitor, which a taskbar at the top or the left moves.
fn workspace(monitor: HMONITOR) -> (i32, i32) {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    (info.rcWork.left - info.rcMonitor.left, info.rcWork.top - info.rcMonitor.top)
}

impl Ui {
    fn standing(&self, hwnd: HWND) -> Standing {
        unsafe {
            if self.full_screen() {
                Standing::FullScreen
            } else if IsIconic(hwnd).as_bool() {
                Standing::Minimized
            } else if IsZoomed(hwnd).as_bool() {
                Standing::Maximized
            } else if snapped(hwnd) {
                Standing::Snapped
            } else {
                Standing::Free
            }
        }
    }

    /// The free part of the screen the window is on.
    fn free_part(&self, hwnd: HWND) -> At {
        free_part(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }).0
    }

    /// The window's own first steps, once it is made: hover texts for its bar,
    /// and the wait until there is something to show.
    pub(super) fn phone_opened(&mut self, hwnd: HWND) {
        let dark = self.shared.dark.load(Ordering::SeqCst);
        let behind = {
            let Some(p) = &mut self.phone else { return };
            p.tips = Tips::new(hwnd, dark);
            p.behind
        };
        self.place_tips();
        unsafe {
            let _ = SetTimer(Some(hwnd), SHOW_TIMER, SHOWS_ANYWAY_MS, None);
            if !behind {
                // Whoever started this program could hand the keyboard on to it
                // for this moment only, not for the one when it is shown.
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// Something is drawn in it (WM_APP_DRAWN). Shown before that it would be a
    /// frame around nothing, for as long as it takes to get hold of the GPU.
    pub(super) fn first_drawn(&mut self, hwnd: HWND) {
        if let Some(p) = &mut self.phone {
            p.drawn = true;
        }
        self.show_if_ready(hwnd);
    }

    fn show_if_ready(&mut self, hwnd: HWND) {
        if self.phone.as_ref().is_some_and(|p| p.placed && p.drawn) {
            self.show(hwnd);
        }
    }

    /// The window shown, the first time: in front, or — it comes back by itself
    /// — behind the window the person is using, whose keyboard it leaves alone.
    pub(super) fn show(&mut self, hwnd: HWND) {
        let Some(p) = &mut self.phone else { return };
        if std::mem::replace(&mut p.visible, true) {
            return;
        }
        let behind = p.behind;
        unsafe {
            let _ = KillTimer(Some(hwnd), SHOW_TIMER);
            // Not ShowWindow: its first call does what this program was started
            // with, and that may have been to show nothing.
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            if behind {
                let front = GetForegroundWindow();
                // Next to a window that always lies on top it would become one too:
                // the top of all the others is behind that one as well.
                let on_top = GetWindowLongPtrW(front, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
                let after = if front.is_invalid() || on_top { HWND_TOP } else { front };
                if SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, how | SWP_NOACTIVATE).is_err() {
                    // That window has gone this moment.
                    let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, how | SWP_NOZORDER | SWP_NOACTIVATE);
                }
            } else {
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, how);
                to_front(hwnd);
            }
        }
    }

    /// The window takes the shape the phone's screen has now (WM_APP_SCREEN):
    /// where it is told to be the first time, and as a phone that was turned
    /// after that.
    pub(super) fn take_shape(&mut self, hwnd: HWND) {
        let Some(screen) = self.shared.link.screen() else { return };
        let standing = self.standing(hwnd);
        let Some(p) = &mut self.phone else { return };
        if p.held {
            // Windows is moving it with the person's hand: after that.
            p.late = true;
            return;
        }
        let (was, first) = (p.shape, !std::mem::replace(&mut p.known, true));
        p.shape = screen.shape();
        let changed = !shape::same_shape(was, p.shape);
        if first || changed {
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            let (scale, edges) = (dpi as f64 / 96.0, Edges::at(dpi));
            if first && self.opening_at(hwnd, &edges, scale) {
                // Where it was told, or the first place of all.
            } else if changed {
                self.turn(hwnd, standing, was, &edges, scale);
            }
        }
        self.settled(hwnd);
        if let Some(b) = self.phone.as_mut().and_then(|p| p.before.as_mut()) {
            if b.turned_to.is_none() {
                b.turned_to = self.shared.place();
            }
        }
        if let Some(s) = &self.shared.phone {
            // Where the new picture will be follows from its shape alone.
            let mut shown = s.picture.lock().unwrap();
            if shown.0 > 0 {
                *shown = screen.shape();
            }
            s.turning.store(false, Ordering::SeqCst);
        }
        // The picture that waits for this is drawn now.
        self.shared.repaint();
        if first {
            if let Some(p) = &mut self.phone {
                p.placed = true;
            }
            self.show_if_ready(hwnd);
        }
    }

    /// The window's place, now that the phone's shape is known for the first
    /// time: true if it was told one that fits it, or none at all, and stands there.
    fn opening_at(&mut self, hwnd: HWND, edges: &Edges, scale: f64) -> bool {
        let free = self.free_part(hwnd);
        let Some(p) = &mut self.phone else { return false };
        let room = edges.room(free);
        let at = match p.at {
            // As it was told, or the pixel or two that whole pictures take off it.
            Some(at) if shape::same_shape(p.shape, (at.w as u32, at.h as u32)) => {
                let (w, h) = picture(at.w.max(at.h) as f64, p.shape, (room.w.max(at.w), room.h.max(at.h)));
                let at = At { w, h, ..at };
                if within_reach(at, edges.top) { at } else { shape::within(at, room) }
            }
            // The phone is held another way than it was then.
            Some(_) => return false,
            None => {
                let at = place_for(p.room.unwrap_or(free), p.shape, p.slot, edges.top);
                let (w, h) = picture(at.w.max(at.h) as f64, p.shape, (room.w, room.h));
                At { w, h, ..at }
            }
        };
        p.long = at.w.max(at.h) as f64 / scale;
        self.put(hwnd, edges, at);
        true
    }

    /// The phone was turned: the window with it, its picture as large as it
    /// was as far as there is room, and back where it was when it is turned back.
    fn turn(&mut self, hwnd: HWND, standing: Standing, was: (u32, u32), edges: &Edges, scale: f64) {
        let free = self.free_part(hwnd);
        let Some(p) = &mut self.phone else { return };
        let (room, long, new) = (edges.room(free), p.long * scale, p.shape);
        match standing {
            Standing::Free => {
                let mut r = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut r);
                }
                let now = edges.picture_in(&r);
                let back = p.before.and_then(|b| b.back(new, self.shared.place(), |at| within_reach(at, edges.top)));
                let to = back.unwrap_or_else(|| turned(now, long, new, room));
                p.before = Some(Before { at: now, shape: was, turned_to: None });
                // Right after Windows has put a screen together, so that the
                // window's new size and its first picture of that shape come
                // onto the next one, both.
                unsafe {
                    let _ = DwmFlush();
                }
                self.put(hwnd, edges, to);
            }
            // Told where it is restored to, a maximised window comes up, and takes
            // the keyboard, from behind others: that one gets its shape when it is
            // restored (settled).
            Standing::Maximized if unsafe { GetForegroundWindow() } != hwnd => {}
            // As large as it is; and the window it is restored to has the new shape.
            Standing::Maximized | Standing::Minimized => unsafe {
                let mut pl = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                if GetWindowPlacement(hwnd, &mut pl).is_ok() {
                    let off = workspace(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
                    let room = At { x: room.x - off.0, y: room.y - off.1, ..room };
                    pl.rcNormalPosition = edges.around(turned(edges.picture_in(&pl.rcNormalPosition), long, new, room));
                    if standing == Standing::Minimized {
                        // Else it would come up, or take the keyboard from its neighbour.
                        pl.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
                    }
                    let _ = SetWindowPlacement(hwnd, &pl);
                }
            },
            Standing::FullScreen => {
                if let Some(w) = self.shared.windowed.lock().unwrap().as_mut() {
                    w.rect = edges.around(turned(edges.picture_in(&w.rect), long, new, room));
                }
            }
            // It stays where Windows has it, and gets its shape when it is taken from there (settled).
            Standing::Snapped => {}
        }
    }

    /// The window with its picture at `at`.
    fn put(&mut self, hwnd: HWND, edges: &Edges, at: At) {
        let r = edges.around(at);
        unsafe {
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS);
        }
    }

    /// It stands still again, wherever it was moved and whatever made it as
    /// large as it is: its shape is seen to, the phone hears what room there is
    /// for its picture, and the app where it is now.
    pub(super) fn settled(&mut self, hwnd: HWND) {
        let (standing, dpi) = (self.standing(hwnd), unsafe { GetDpiForWindow(hwnd) });
        let (scale, edges) = (dpi as f64 / 96.0, Edges::at(dpi));
        let room = edges.room(self.free_part(hwnd));
        let area = self.shared.area();
        let Some(p) = &mut self.phone else { return };
        let held = p.held;
        if !held && std::mem::take(&mut p.late) {
            self.take_shape(hwnd);
            return;
        }
        if !held && standing == Standing::Free && !shape::same_shape(p.shape, area) {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut r);
            }
            let now = edges.picture_in(&r);
            let to = if shape::same_shape((p.shape.1, p.shape.0), area) {
                // Restored to the shape it had before the phone was turned.
                turned(now, p.long * scale, p.shape, room)
            } else {
                // A place that something else gave it, a program that arranges
                // windows: the phone's shape as large as it fits in there.
                let to = turned(now, f64::MAX, p.shape, now);
                p.long = to.w.max(to.h) as f64 / scale;
                shape::within(to, room)
            };
            self.put(hwnd, &edges, to);
        }
        self.fit_other_screen(hwnd, standing, &edges, scale, room);
        let Some(p) = &mut self.phone else { return };
        // The phone is told the size of the picture that fits, not of all there
        // is: a picture that has to be made a pixel smaller here is a blurred one.
        // Before it has said its shape there is only a guess at that, and it is told
        // all the room: a picture found for the guess is a pixel or two off, and
        // the phone keeps one that is so near the right one.
        let area = self.shared.area();
        let whole = (area.0 as i32, area.1 as i32);
        let on_its_side = (p.shape.1, p.shape.0);
        let known = p.known;
        let fits = |shape| if known { picture(f64::MAX, shape, whole) } else { whole };
        let now = fits(p.shape);
        // What it will have room for once the phone is turned: back where it was
        // before (`turn`), else turned as it stands; or as it is, where Windows holds it.
        let back = p.before.and_then(|b| b.back(on_its_side, self.shared.place(), |at| within_reach(at, edges.top)));
        let turned = match back {
            Some(at) if standing == Standing::Free => (at.w, at.h),
            _ if standing == Standing::Free && !known => (whole.1.min(room.w), whole.0.min(room.h)),
            _ if standing == Standing::Free => {
                let long = if held { area.0.max(area.1) as f64 } else { p.long * scale };
                picture(long, on_its_side, (room.w, room.h))
            }
            _ => fits(on_its_side),
        };
        let fps = refresh_rate(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) });
        let now = Room { w: now.0 as u32, h: now.1 as u32, turned: (turned.0 as u32, turned.1 as u32), fps };
        if standing != Standing::Minimized {
            if let Some(s) = &self.shared.phone {
                *s.room.lock().unwrap() = now;
            }
            // Before the phone has said its shape it is not asked for one that is only a guess.
            if p.known {
                self.shared.link.ask_room(now);
            }
        }
        if p.known && !held && standing == Standing::Free {
            let at = self.shared.place();
            if at.is_some() && at != p.told {
                p.told = at;
                if let Some(at) = at {
                    self.shared.link.host().moved(at);
                }
            }
        }
    }

    /// The computer's screen changed, or it is another one (WM_DISPLAYCHANGE,
    /// WM_DPICHANGED); looked at once all is still.
    pub(super) fn screen_changed(&mut self) {
        if let Some(p) = &mut self.phone {
            p.other_screen = true;
        }
    }

    /// On a smaller screen than before the window is made to fit it, where
    /// Windows would let it hang over the end; on a larger one again it gets
    /// its own size back. A desktop used from afar has the size of whoever looks.
    fn fit_other_screen(&mut self, hwnd: HWND, standing: Standing, edges: &Edges, scale: f64, room: At) {
        let Some(p) = &mut self.phone else { return };
        if p.held || standing != Standing::Free || !std::mem::take(&mut p.other_screen) {
            return;
        }
        // Where it was before the phone was turned was on the screen as it was then.
        p.before = None;
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        let now = edges.picture_in(&r);
        let to = turned(now, p.long * scale, p.shape, room);
        if (to.w, to.h) != (now.w, now.h) || !within_reach(now, edges.top) {
            self.put(hwnd, edges, to);
        }
    }

    /// The person took hold of the window, to move it or to pull at an edge.
    pub(super) fn taken_hold(&mut self) {
        let area = self.shared.area();
        if let Some(p) = &mut self.phone {
            (p.held, p.pulled, p.before_pull) = (true, false, area);
        }
    }

    /// …and let go of it: the size it has now is the one that is kept.
    pub(super) fn let_go_of(&mut self, hwnd: HWND) {
        let standing = self.standing(hwnd);
        let (area, scale) = (self.shared.area(), self.shared.scale() as f64);
        let tall = {
            let Some(p) = &mut self.phone else { return };
            p.held = false;
            if p.pulled && standing == Standing::Free {
                p.long = area.0.max(area.1) as f64 / scale;
            }
            // Pulled with its upper or lower edge to the end of the screen, where
            // Windows makes a window as high as that and leaves its width.
            p.pulled && standing == Standing::Snapped
        };
        if tall {
            self.as_tall_as_it_goes(hwnd);
        }
        self.settled(hwnd);
    }

    /// As high as the screen has room for, and as wide as belongs to that.
    pub(super) fn as_tall_as_it_goes(&mut self, hwnd: HWND) {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let edges = Edges::at(dpi);
        let room = edges.room(self.free_part(hwnd));
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        let Some(p) = &mut self.phone else { return };
        let to = turned(edges.picture_in(&r), f64::from(i32::MAX), p.shape, room);
        p.long = to.w.max(to.h) as f64 / (dpi as f64 / 96.0);
        self.put(hwnd, &edges, to);
    }

    /// The window's rectangle while it is pulled at `edge` (WM_SIZING) — or
    /// moved away from the side of the screen it was put to, when Windows gives
    /// it back the size it had before, and says so with a number that is no edge.
    pub(super) fn pull(&mut self, hwnd: HWND, edge: u32, r: &mut RECT) {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let edges = Edges::at(dpi);
        let room = edges.room(self.free_part(hwnd));
        let Some(p) = &mut self.phone else { return };
        if !(WMSZ_LEFT..=WMSZ_BOTTOMRIGHT).contains(&edge) {
            // The phone may have been turned since.
            let size = picture(p.long * dpi as f64 / 96.0, p.shape, (room.w, room.h));
            let mut pointer = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pointer);
            }
            *r = given_back(*r, pointer.x, size, &edges);
            return;
        }
        p.pulled = true;
        let room = reach(r, edge, &edges, p.before_pull, room);
        *r = pulled(*r, edge, p.shape, &edges, least(p.shape) * dpi as f64 / 96.0, room);
    }

    /// The window's size on a screen with `dpi` (WM_GETDPISCALEDSIZE), so that
    /// it is the phone's shape there too: Windows would only multiply the one it has.
    pub(super) fn size_at(&self, hwnd: HWND, dpi: u32, size: &mut SIZE) -> bool {
        let Some(p) = &self.phone else { return false };
        if self.standing(hwnd) != Standing::Free {
            return false;
        }
        let edges = Edges::at(dpi);
        // The screen it is coming onto, as far as Windows says yet which that is.
        let (free, on) = free_part(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) });
        let room = if on == dpi { edges.room(free) } else { At { w: i32::MAX, h: i32::MAX, ..free } };
        let (w, h) = picture(p.long * dpi as f64 / 96.0, p.shape, (room.w, room.h));
        *size = SIZE { cx: w + 2 * edges.side, cy: h + edges.top + edges.bottom };
        true
    }

    /// The least Windows may make the window (WM_GETMINMAXINFO). It is asked for
    /// both ways the phone can be held, as a window that turns has to pass.
    pub(super) fn least_size(&self) -> Option<POINT> {
        let p = self.phone.as_ref()?;
        let s = self.shared.scale() as f64;
        let (w, h) = (p.shape.0.max(1) as f64, p.shape.1.max(1) as f64);
        let short = least(p.shape).min(least((p.shape.1, p.shape.0))) * w.min(h) / w.max(h);
        // A screen too small for that still has the whole phone on it.
        let short = (short * s * 0.6) as i32;
        Some(POINT { x: short, y: short })
    }

    // ── the finger ──

    /// Where the picture is in the client area.
    pub(super) fn picture_rect(&self) -> RECT {
        self.shared.picture_rect()
    }

    /// One of the mouse's buttons went down off the bar. The first is a finger,
    /// where it is on the picture; the right one is Back, the middle one Home.
    pub(super) fn finger_down(&mut self, hwnd: HWND, bit: u8, x: i32, y: i32) {
        let near = (EDGE * self.shared.scale()) as i32;
        let r = self.picture_rect();
        let close_by = x >= r.left - near && x < r.right + near && y < r.bottom + near && y >= r.top - near;
        unsafe {
            SetCapture(hwnd);
        }
        match bit {
            1 if close_by && !self.turning() => {
                self.buttons |= 1;
                self.finger(x, y);
            }
            1 => {
                if let Some(p) = &mut self.phone {
                    p.beside = !close_by;
                }
            }
            2 | 4 => {
                self.buttons |= bit;
                self.shared.send(wire::key(true, 0, Self::key_of(bit), 0));
            }
            _ => {}
        }
    }

    pub(super) fn finger_moved(&mut self, x: i32, y: i32) {
        if self.buttons & 1 != 0 {
            if !self.turning() && self.phone.as_ref().is_some_and(|p| p.for_game & 1 == 0) {
                self.finger(x, y);
            }
            return;
        }
        // Pressed beside the picture, and now on it: a finger from the edge.
        let on = in_picture(x, y, &self.picture_rect()).1;
        let comes_in = on && self.phone.as_ref().is_some_and(|p| p.beside) && !self.turning();
        if comes_in {
            if let Some(p) = &mut self.phone {
                p.beside = false;
            }
            self.buttons |= 1;
            self.finger(x, y);
        }
    }

    /// A button was let go: what it was goes up on the phone.
    pub(super) fn finger_up(&mut self, bit: u8, x: i32, y: i32) {
        if let (1, Some(p)) = (bit, &mut self.phone) {
            p.beside = false;
        }
        if self.buttons & bit != 0 {
            self.buttons &= !bit;
            if bit == 1 {
                self.finger(x, y);
            } else {
                self.shared.send(wire::key(false, 0, Self::key_of(bit), 0));
            }
        }
        // Game controls that came on meanwhile may have taken the pointer.
        if self.buttons == 0 && self.xbuttons == 0 && !self.captured {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    /// The mouse is a finger on the phone's own screen: not while the controls
    /// of the game there are on, which have it as they have it in an app's
    /// window (mod.rs, "game controls").
    pub(super) fn mouse_is_finger(&self) -> bool {
        self.phone.is_some() && self.game_on().is_none()
    }

    /// The button `bit` goes down for game controls. False if it touches
    /// nothing: a click with the pointer free is a finger where it is, and here
    /// that may be on the black beside the picture.
    pub(super) fn pressed_for_game(&mut self, g: &super::game::Session, bit: u8, x: i32, y: i32) -> bool {
        let on = self.on_picture(x, y);
        let Some(p) = &mut self.phone else { return true };
        p.for_game |= bit;
        on || bit != 1 || g.captured()
    }

    /// The button `bit` is let go: whether it went down for game controls.
    pub(super) fn let_go_for_game(&mut self, bit: u8) -> bool {
        self.phone.as_mut().is_some_and(|p| {
            let theirs = p.for_game & bit != 0;
            p.for_game &= !bit;
            theirs
        })
    }

    /// The buttons held for game controls, which are `on` or not, and none from
    /// now on: in an app's window all of them, here those that went down for them.
    pub(super) fn held_for_game(&mut self, on: bool) -> u8 {
        match &mut self.phone {
            Some(p) => std::mem::take(&mut p.for_game),
            None if on => self.buttons,
            None => 0,
        }
    }

    /// Something else took the mouse: whatever it held is let go.
    pub(super) fn all_up(&mut self, x: i32, y: i32) {
        for bit in [1, 2, 4] {
            if self.buttons & bit != 0 {
                self.buttons &= !bit;
                if bit == 1 {
                    self.finger(x, y);
                } else {
                    self.shared.send(wire::key(false, 0, Self::key_of(bit), 0));
                }
            }
        }
        if let Some(p) = &mut self.phone {
            p.beside = false;
        }
    }

    /// The finger as it is now, on the picture or at the edge of it nearest to
    /// the pointer.
    fn finger(&self, x: i32, y: i32) {
        let (dx, dy) = self.shared.to_display(x, y);
        self.shared.send(wire::pointer(self.buttons & 1, dx, dy, mods().meta()));
    }

    /// A finger on this computer's own touch screen (WM_POINTERDOWN and what
    /// follows it). On the picture it is that finger on the phone, from the
    /// moment it touches, and several are several. Left to Windows it would be
    /// the mouse: one finger alone, told only once it has moved or is lifted, so
    /// that nothing on the phone could be held down. False leaves it to Windows
    /// nevertheless: the bar's buttons are pressed by the mouse it makes of it,
    /// and while game controls are on they have the phone's fingers, and this
    /// one is the mouse for them.
    pub(super) fn touched(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let pointer = (wp.0 & 0xFFFF) as u32;
        let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
        unsafe {
            let _ = ScreenToClient(hwnd, &mut at);
        }
        let comes = msg == WM_POINTERDOWN;
        let game = self.game_on().is_some();
        if comes && (game || self.bar_hit(at.x, at.y) != Hit::None || !self.on_picture(at.x, at.y)) {
            return false;
        }
        let (x, y) = self.shared.to_display(at.x, at.y);
        let turning = self.turning();
        let Some(p) = &mut self.phone else { return false };
        let i = match p.touches.iter().position(|t| t.pointer == pointer) {
            Some(i) => i,
            None if comes => {
                // The phone knows a finger by its number: the lowest that none of the others has.
                let id = (0..u8::MAX).find(|id| p.touches.iter().all(|t| t.on.id != *id)).unwrap_or(u8::MAX);
                p.touches.push(Touch { pointer, on: Finger { id, x, y } });
                p.touches.len() - 1
            }
            None => return false,
        };
        // Taken from the window it says no place: it is lifted where it was.
        let taken = msg == WM_POINTERCAPTURECHANGED;
        let on = &mut p.touches[i].on;
        let moved = !taken && (on.x, on.y) != (x, y);
        if moved {
            (on.x, on.y) = (x, y);
        }
        let fingers = |p: &Phone| p.touches.iter().map(|t| t.on).collect::<Vec<_>>();
        // The controls lifted them all as they came on: nothing more is said of one that is still down.
        if (comes || moved) && !turning && !game {
            self.shared.send(wire::touch(&fingers(p)));
        }
        if taken || msg == WM_POINTERUP {
            p.touches.remove(i);
            if !game {
                self.shared.send(wire::touch(&fingers(p)));
            }
        }
        true
    }

    fn key_of(bit: u8) -> u16 {
        if bit == 2 { keys::code::BACK } else { keys::code::HOME }
    }

    fn turning(&self) -> bool {
        self.shared.phone.as_ref().is_some_and(|s| s.turning.load(Ordering::SeqCst))
    }

    /// The wheel turned over the picture, or two fingers moved on a touchpad:
    /// `h` to the right, `v` up, in notches.
    pub(super) fn turned_wheel(&mut self, x: i32, y: i32, h: f32, v: f32, m: Mods) {
        let Some(p) = &mut self.phone else { return };
        p.wheel = (p.wheel.0 + h, p.wheel.1 + v);
        if p.wheel.0.abs() < LEAST_TURN && p.wheel.1.abs() < LEAST_TURN {
            return;
        }
        let (h, v) = std::mem::take(&mut p.wheel);
        let (dx, dy) = self.shared.to_display(x, y);
        self.shared.send(wire::scroll(dx, dy, h, v, m.meta()));
    }

    // ── its bar ──

    /// One of the bar's own buttons was pressed here.
    pub(super) fn gripped(&mut self, x: i32, y: i32) {
        if let Some(p) = &mut self.phone {
            p.grip = POINT { x, y };
        }
    }

    /// A button of the bar is held and the pointer has moved: further than a
    /// click does, it is the bar that is held, and the window goes along. On a
    /// phone's narrow bar there may be little else to take it by.
    pub(super) fn dragged_by_button(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        let Some(p) = &self.phone else { return false };
        let pressed = Hit::from_code(self.shared.pressed.load(Ordering::SeqCst));
        if pressed == Hit::None || self.full_screen() {
            return false;
        }
        unsafe {
            let (dx, dy) = (GetSystemMetrics(SM_CXDRAG) * 2, GetSystemMetrics(SM_CYDRAG) * 2);
            if (x - p.grip.x).abs() <= dx && (y - p.grip.y).abs() <= dy {
                return false;
            }
            self.set_pressed(Hit::None);
            self.set_hover(Hit::None);
            let mut at = p.grip;
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut at);
            let _ = ReleaseCapture();
            let at = LPARAM(((at.y as u16 as isize) << 16) | at.x as u16 as isize);
            // Windows' own moving, as if it had been taken by its title.
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(at));
        }
        true
    }

    /// The hover texts where the buttons are now.
    pub(super) fn place_tips(&self) {
        let Some(tips) = self.phone.as_ref().and_then(|p| p.tips.as_ref()) else { return };
        let full = self.full_screen();
        // The full-screen bar's buttons are nowhere while it is up.
        let down = !full || self.shared.top_bar_down.load(Ordering::SeqCst);
        for (i, (hit, _)) in TIPS.iter().enumerate() {
            let shown = down && (full || matches!(hit, Hit::Back | Hit::Home | Hit::More | Hit::Sound));
            tips.put(i, if shown { self.button_rect(*hit) } else { RECT::default() });
        }
    }

    /// The system's colours changed, or light and dark.
    pub(super) fn colours_changed(&mut self) {
        let Some(s) = &self.shared.phone else { return };
        s.contrast.store(contrast_theme(), Ordering::SeqCst);
        if let Some(tips) = self.phone.as_ref().and_then(|p| p.tips.as_ref()) {
            tips.darken(self.shared.dark.load(Ordering::SeqCst));
        }
        self.shared.repaint();
    }

    /// More's menu: what an app's window has that means something here, and the
    /// phone's own ways to its apps and its notifications.
    pub(super) fn phone_menu(&mut self, hwnd: HWND) {
        let full = self.full_screen();
        let host = self.shared.link.host().clone();
        let panel = self.shared.phone.as_ref().map_or(PANEL_STAYS, |s| s.panel.load(Ordering::SeqCst));
        // The sound is in here where the bar has no room for it.
        let b = self.button_rect(Hit::Sound);
        let sounds = if b.right > b.left { Vec::new() } else { host.sound_menu() };
        let game = self.shared.game.clone().filter(|g| g.app().is_some());
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let add = |id: usize, text: PCWSTR| {
                let _ = AppendMenuW(menu, MF_STRING, id, text);
            };
            let line = || {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            };
            add(super::MENU_COPY, w!("Copy\tCtrl+C"));
            add(super::MENU_PASTE, w!("Paste\tCtrl+V"));
            line();
            add(MENU_RECENTS, w!("Recent apps"));
            add(MENU_NOTIFICATIONS, w!("Notifications"));
            add(MENU_QUICK_SETTINGS, w!("Quick settings"));
            line();
            if !sounds.is_empty() {
                if let Ok(sub) = CreatePopupMenu() {
                    super::fill_sound_menu(sub, &sounds, MENU_SOUND);
                    let _ = AppendMenuW(menu, MF_POPUP | MF_STRING, sub.0 as usize, w!("Sound"));
                }
            }
            add(super::MENU_FULL_SCREEN, if full { w!("Exit full screen\tEsc") } else { w!("Full screen\tF11") });
            if panel != PANEL_STAYS {
                let tick = if panel == PANEL_DARK { MF_CHECKED } else { MF_UNCHECKED };
                let _ = AppendMenuW(menu, MF_STRING | tick, MENU_DARK, w!("Phone's own screen off"));
            }
            // Game controls, for the app that is in front there (apps/game): as in an app's window.
            if let Some(g) = &game {
                line();
                let tick = if g.is_on() { MF_CHECKED } else { MF_UNCHECKED };
                let text = if g.shortcut_is_ours() { w!("Game controls\tF8") } else { w!("Game controls") };
                let _ = AppendMenuW(menu, MF_STRING | tick, super::MENU_GAME, text);
                add(super::MENU_GAME_SETUP, w!("Set up game controls…"));
            }
            if self.shared.phone.as_ref().is_some_and(|s| s.no_files.load(Ordering::SeqCst)) {
                line();
                add(MENU_SET_UP_FILES, w!("Set up dragging files"));
            }
            self.popup(hwnd, menu, self.button_rect(Hit::More))
        };
        let link = self.shared.link.clone();
        match chosen {
            super::MENU_COPY => self.copy(),
            super::MENU_PASTE => self.paste(),
            super::MENU_FULL_SCREEN => {
                self.toggle_full_screen(hwnd);
                return;
            }
            super::MENU_GAME => game.iter().for_each(|g| g.toggle()),
            super::MENU_GAME_SETUP => game.iter().for_each(|g| g.set_up()),
            MENU_RECENTS => link.press(keys::code::RECENTS, 0),
            MENU_NOTIFICATIONS => link.panel(Panel::Notifications),
            MENU_QUICK_SETTINGS => link.panel(Panel::QuickSettings),
            MENU_DARK => link.dark(panel != PANEL_DARK),
            MENU_SET_UP_FILES => host.set_up_files(self.shared.clone()),
            n if n >= MENU_SOUND => {
                if let Some(sound::Item::Choice { choice, enabled: true, .. }) = sounds.get(n - MENU_SOUND) {
                    host.pick_sound(choice.clone(), self.shared.clone());
                }
            }
            _ => {}
        }
        self.after_menu(hwnd);
    }
}

// ── to the front ──

/// The window in front, with the keyboard.
pub fn to_front(hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let front = GetForegroundWindow();
        if front != hwnd && is_ours(front) {
            // Asked for from another of our programs' windows, the phone's
            // desktop or an app's: Windows lets a program take the keyboard from
            // another one only when the last thing a mouse or a keyboard did
            // came through it. So a mouse that moves by nothing comes first.
            // Only away from our own windows: in anybody else's a person may be typing.
            let nothing = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
            let _ = SendInput(&[nothing], std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(hwnd);
        }
        if GetForegroundWindow() != hwnd {
            // Windows lets it at least lie on top.
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, how);
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, how);
        }
    }
}

/// Whether a window is one of ours: its program lies where this one does, or
/// in a folder above or below, as the app, its scrcpy and the icon do.
fn is_ours(front: HWND) -> bool {
    let file = |pid: u32| -> Option<std::path::PathBuf> {
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let named = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(p);
            named.ok()?;
            Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(front, Some(&mut pid));
    }
    let (Some(theirs), Ok(mine)) = (file(pid), std::env::current_exe()) else { return false };
    let (Some(theirs), Some(mine)) = (theirs.parent(), mine.parent()) else { return false };
    // A folder of a program's own, not the top of a drive, which everything lies in.
    theirs.components().count() > 3 && (theirs.starts_with(mine) || mine.starts_with(theirs))
}

/// Dark menus for a program that has no other windows to have asked for them:
/// uxtheme's SetPreferredAppMode, by ordinal only (135), "allow dark" being 1
/// since Windows 10 1809. In the app itself tao has done it.
pub fn allow_dark_menus() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        type Prefer = unsafe extern "system" fn(i32) -> i32;
        if let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(f) = GetProcAddress(uxtheme, PCSTR(135 as *const u8)) {
                std::mem::transmute::<_, Prefer>(f)(1);
            }
        }
    });
}

/// A button of its own on the taskbar, whatever other windows the app has.
/// It is not one to pin: the icon by the clock is what opens a phone's screen.
pub fn taskbar_identity(hwnd: HWND) -> Option<IPropertyStore> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        // Before the id: Windows looks at it only then.
        let mut yes = PROPVARIANT::default();
        let inner = &mut yes.Anonymous.Anonymous;
        (inner.vt, inner.Anonymous.boolVal) = (VT_BOOL, VARIANT_TRUE);
        let _ = store.SetValue(&PKEY_AppUserModel_PreventPinning, &yes);
        store.SetValue(&PKEY_AppUserModel_ID, &super::lpwstr("CCRSTech.OpenAndroidDeX.Screen")).ok()?;
        let _ = store.Commit();
        Some(store)
    }
}

// ── hover texts ──

/// What the bar's buttons are called when the pointer rests on them. The last
/// three are the full-screen bar's: in a title bar they are Windows' own.
const TIPS: [(Hit, PCWSTR); 7] = [
    (Hit::Back, w!("Back (right click)")),
    (Hit::Home, w!("Home (middle click)")),
    (Hit::More, w!("More")),
    (Hit::Sound, w!("Sound")),
    (Hit::Min, w!("Minimize")),
    (Hit::Windowed, w!("Exit full screen (Esc)")),
    (Hit::Close, w!("Close")),
];

/// CommCtrl.h's TTTOOLINFOW, which the windows crate files under its Controls
/// module: without its last field, as every version of the controls takes it.
#[repr(C)]
struct Tool {
    size: u32,
    flags: u32,
    hwnd: HWND,
    id: usize,
    rect: RECT,
    instance: isize,
    text: PWSTR,
    param: LPARAM,
}

const TTF_SUBCLASS: u32 = 0x10;
const TTS_ALWAYSTIP: u32 = 0x01;
const TTS_NOPREFIX: u32 = 0x02;
const TTM_ADDTOOLW: u32 = WM_USER + 50;
const TTM_NEWTOOLRECTW: u32 = WM_USER + 52;

/// Windows' own hover texts, one for each of the bar's buttons. The window owns
/// them, and they go with it.
struct Tips {
    tips: HWND,
    window: HWND,
}

impl Tips {
    fn new(window: HWND, dark: bool) -> Option<Tips> {
        unsafe {
            // Its class is there once the common controls are.
            let _ = LoadLibraryW(w!("comctl32.dll"));
            let style = WINDOW_STYLE(WS_POPUP.0 | TTS_ALWAYSTIP | TTS_NOPREFIX);
            let tips = CreateWindowExW(
                WS_EX_TOPMOST,
                w!("tooltips_class32"),
                None,
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                Some(window),
                None,
                None,
                None,
            )
            .map_err(|e| log::warn!("apps: no hover texts: {e}"))
            .ok()?;
            let all = Tips { tips, window };
            for (i, (_, text)) in TIPS.iter().enumerate() {
                all.say(TTM_ADDTOOLW, i, RECT::default(), *text);
            }
            all.darken(dark);
            Some(all)
        }
    }

    fn say(&self, what: u32, i: usize, rect: RECT, text: PCWSTR) {
        let tool = Tool {
            size: std::mem::size_of::<Tool>() as u32,
            flags: TTF_SUBCLASS,
            hwnd: self.window,
            id: i + 1,
            rect,
            instance: 0,
            text: PWSTR(text.0 as *mut u16),
            param: LPARAM(0),
        };
        unsafe {
            SendMessageW(self.tips, what, Some(WPARAM(0)), Some(LPARAM(&tool as *const Tool as isize)));
        }
    }

    fn put(&self, i: usize, rect: RECT) {
        self.say(TTM_NEWTOOLRECTW, i, rect, TIPS[i].1);
    }

    /// Dark where the system is: the look Explorer's own have.
    fn darken(&self, dark: bool) {
        type SetTheme = unsafe extern "system" fn(HWND, PCWSTR, PCWSTR) -> i32;
        unsafe {
            let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
            if let Some(f) = GetProcAddress(uxtheme, PCSTR(c"SetWindowTheme".as_ptr() as *const u8)) {
                let name = if dark { w!("DarkMode_Explorer") } else { PCWSTR::null() };
                std::mem::transmute::<_, SetTheme>(f)(self.tips, name, PCWSTR::null());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100 %: 8 pixels of border at the sides and below, 32 of bar.
    const E: Edges = Edges { side: 8, top: 32, bottom: 8 };
    const FULL_HD: At = At { x: 0, y: 0, w: 1920, h: 1040 };

    /// What the phone shows for the room it is told.
    fn the_phones(shape: (u32, u32), room: (i32, i32)) -> (i32, i32) {
        let (w, h) = shape::shown_by_phone(shape, (room.0 as u32, room.1 as u32));
        (w as i32, h as i32)
    }

    #[test]
    fn the_phone_makes_the_very_picture_the_window_has_room_for() {
        let shapes = [(1080, 2340), (1080, 2400), (720, 1612), (1440, 3120), (1220, 2712), (1080, 1920), (1812, 2176), (2076, 2152), (1000, 1000)];
        for (a, b) in shapes {
            for shape in [(a, b), (b, a)] {
                for long in 240..1700 {
                    let p = picture(long as f64, shape, (3840, 2160));
                    if p.0 <= shape.0 as i32 && p.1 <= shape.1 as i32 {
                        assert_eq!(the_phones(shape, p), p, "{shape:?} with {long}");
                    } else {
                        // Enlarged here, to all of the window.
                        let all = (0, 0, p.0 as u32, p.1 as u32);
                        assert_eq!(shape::place(shape.0, shape.1, all.2, all.3), all, "{shape:?} with {long}");
                    }
                    // Told the size it has, a window stays as it is.
                    assert_eq!(picture(p.0.max(p.1) as f64, shape, (3840, 2160)), p, "{shape:?} with {long}");
                    assert_eq!(picture(f64::MAX, shape, p), p, "{shape:?} with {long}");
                    // As long as it was asked for, to what the shape's own steps allow.
                    let step = a.max(b) as f64 / a.min(b) as f64;
                    let most = (long as f64).min(if shape.0 > shape.1 { 3840.0 } else { 2160.0 });
                    assert!((p.0.max(p.1) as f64 - most).abs() <= 3.0 * step + 1.0 || p.0.min(p.1) >= 2156, "{shape:?} {long}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn a_picture_is_never_larger_than_its_room() {
        for shape in [(1080u32, 2340u32), (2340, 1080), (1812, 2176), (720, 1612)] {
            for w in (201..2000).step_by(37) {
                for h in (199..1200).step_by(31) {
                    let p = picture(f64::from(i32::MAX), shape, (w, h));
                    assert!(p.0 <= w && p.1 <= h, "{shape:?} in {w}x{h}: {p:?}");
                    // And nearly all of it one way or the other.
                    assert!(w - p.0 <= 9 || h - p.1 <= 9, "{shape:?} in {w}x{h}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn a_window_pulled_at_an_edge_keeps_the_phones_shape() {
        let shape = (1080, 2340);
        let start = E.around(At { x: 700, y: 100, w: 384, h: 832 });
        let room = (1920, 1008);
        let after = |edge: u32, dx: i32, dy: i32| {
            let mut r = start;
            match edge {
                WMSZ_LEFT => r.left += dx,
                WMSZ_RIGHT => r.right += dx,
                WMSZ_TOP => r.top += dy,
                WMSZ_BOTTOM => r.bottom += dy,
                WMSZ_TOPLEFT => (r.left, r.top) = (r.left + dx, r.top + dy),
                WMSZ_BOTTOMRIGHT => (r.right, r.bottom) = (r.right + dx, r.bottom + dy),
                _ => {}
            }
            let out = pulled(r, edge, shape, &E, 320.0, room);
            (out, E.picture_in(&out))
        };
        for edge in [WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOP, WMSZ_BOTTOM, WMSZ_TOPLEFT, WMSZ_BOTTOMRIGHT] {
            for d in [-300, -77, -1, 0, 1, 40, 81, 500] {
                let (out, p) = after(edge, d, d);
                assert!(shape::same_shape(shape, (p.w as u32, p.h as u32)), "{edge} by {d}: {p:?}");
                assert_eq!(the_phones(shape, (p.w, p.h)), (p.w, p.h));
                assert!(p.w <= room.0 && p.h <= room.1 && p.h >= 318, "{edge} by {d}: {p:?}");
                // What is not pulled stays where it is.
                let left = matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT);
                let top = matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT);
                assert_eq!(if left { out.right } else { out.left }, if left { start.right } else { start.left });
                assert_eq!(if top { out.bottom } else { out.top }, if top { start.bottom } else { start.top });
            }
        }
        // The right edge a hundred pixels out: the picture is that much wider, and as high as goes with it.
        let (_, p) = after(WMSZ_RIGHT, 80, 0);
        assert_eq!((p.w, p.h), (464, 1005));
        // Further than the screen is high it does not grow.
        assert_eq!(after(WMSZ_RIGHT, 700, 0).1.h, 1008);
    }

    #[test]
    fn a_pull_ends_where_the_screen_ends() {
        let room = E.room(FULL_HD);
        let shape = (1080, 2340);
        let at = At { x: 700, y: 200, w: 384, h: 832 };
        let start = E.around(at);
        let by = |edge: u32, r: RECT| {
            let out = pulled(r, edge, shape, &E, 320.0, reach(&r, edge, &E, (at.w as u32, at.h as u32), room));
            E.picture_in(&out)
        };
        // Pulled to the right it grows downwards, as far as the taskbar.
        let p = by(WMSZ_RIGHT, RECT { right: start.right + 500, ..start });
        assert!(p.y == 200 && (1032..=1040).contains(&(p.y + p.h)), "{p:?}");
        // To the upper left: its bar stays on the screen.
        let p = by(WMSZ_TOPLEFT, RECT { left: start.left - 500, top: start.top - 100, ..start });
        assert!((32..=40).contains(&p.y) && p.y + p.h == 1032, "{p:?}");
        // One that hung over the lower end already is let go on.
        let low = E.around(At { y: 500, ..at });
        let p = by(WMSZ_BOTTOMRIGHT, RECT { right: low.right + 40, bottom: low.bottom + 40, ..low });
        assert!(p.y == 500 && p.h > 832, "{p:?}");
    }

    #[test]
    fn a_window_taken_from_the_side_of_the_screen_stays_under_the_pointer() {
        // Windows would give it 472 x 1022 back, and the phone lies on its side now.
        let r = RECT { left: 441, top: 0, right: 929, bottom: 1062 };
        let out = given_back(r, 685, (1022, 472), &E);
        assert_eq!((out.right - out.left, out.bottom - out.top, out.top), (1022 + 16, 472 + 40, 0));
        assert_eq!(out.left, 685 - (1022 + 16) / 2);
        // Held as it was, it is what Windows said.
        assert_eq!(given_back(r, 700, (472, 1022), &E), r);
    }

    #[test]
    fn a_turned_phone_turns_its_window_about_its_middle() {
        let room = E.room(FULL_HD);
        let up = At { x: 768, y: 120, w: 384, h: 832 };
        let down = turned(up, 832.0, (2340, 1080), room);
        assert_eq!((down.w, down.h), (832, 384));
        assert_eq!((down.x + down.w / 2, down.y + down.h / 2), (up.x + up.w / 2, up.y + up.h / 2));
        assert_eq!(turned(down, 832.0, (1080, 2340), room), up);
        // At the edge of the screen: as far in as it takes, bar and all.
        let at_the_edge = At { x: 1536, y: 120, ..up };
        let down = turned(at_the_edge, 832.0, (2340, 1080), room);
        assert_eq!(down.x + down.w, 1920);
        let low = turned(At { x: 100, y: 900, w: 832, h: 384 }, 832.0, (1080, 2340), room);
        assert_eq!((low.y + low.h, low.h), (1040, 832));
        // Pulled wide while it lay, it stands as high as there is room for, and lies as wide as before again.
        let wide = At { x: 100, y: 100, w: 1534, h: 708 };
        let stands = turned(wide, 1534.0, (1080, 2340), room);
        assert!(stands.h <= 1008 && stands.h >= 1002, "{stands:?}");
        assert_eq!(turned(stands, 1534.0, (2340, 1080), room).w, 1534);
    }

    /// A window opens where it was, before the phone has said its shape: told all
    /// the room, the phone makes the very picture that is asked for once it has.
    #[test]
    fn the_first_picture_is_the_right_one_already() {
        let phone = (720, 1612);
        for long in 480..1000 {
            for (shape, room) in [(phone, (1920, 1040)), ((phone.1, phone.0), (1920, 1040))] {
                let window = picture(long as f64, shape, room);
                assert_eq!(the_phones(shape, window), window, "{long} of {shape:?}");
            }
        }
        // Told what fits the window's own numbers, it made one of 319x716 for 321x720.
        assert_eq!(the_phones(phone, picture(f64::MAX, (321, 720), (321, 720))), (319, 716));
        assert_eq!(the_phones(phone, (321, 720)), (321, 720));
    }

    #[test]
    fn turned_back_a_window_goes_where_it_was_unless_something_moved_it() {
        let (upright, on_its_side) = ((1080, 2400), (2400, 1080));
        let was = At { x: 700, y: 120, w: 374, h: 832 };
        let turned_to = At { x: 471, y: 349, w: 832, h: 374 };
        let before = Before { at: was, shape: upright, turned_to: Some(turned_to) };
        assert_eq!(before.back(upright, Some(turned_to), |_| true), Some(was));
        // Moved since by anything at all: it turns where it is now.
        assert_eq!(before.back(upright, Some(At { x: 0, ..turned_to }), |_| true), None);
        // Maximised or minimised meanwhile, it has no place to go by.
        assert_eq!(before.back(upright, None, |_| true), None);
        // Not that shape, or the screen it was on is gone.
        assert_eq!(before.back(on_its_side, Some(turned_to), |_| true), None);
        assert_eq!(before.back(upright, Some(turned_to), |_| false), None);
        // Turned back before the window had turned at all.
        assert_eq!(Before { turned_to: None, ..before }.back(upright, Some(was), |_| true), Some(was));
    }

    #[test]
    fn on_a_second_screen_of_another_scale_it_stays_there() {
        // To the right of the first one, at 150 %, its taskbar at the bottom.
        let edges = Edges { side: 11, top: 48, bottom: 11 };
        let room = edges.room(At { x: 1920, y: -200, w: 2560, h: 1368 });
        let up = At { x: 4000, y: -100, w: 436, h: 944 };
        let down = turned(up, 944.0, (2340, 1080), room);
        assert!(down.x >= 1920 && down.x + down.w <= 1920 + 2560, "{down:?}");
        assert!(down.y >= -200 + 48 && down.y + down.h <= -200 + 1368, "{down:?}");
        // The same picture in points on both: the longer side, times the scale.
        let (a, b) = (picture(560.0, (1080, 2340), (1920, 1008)), picture(560.0 * 1.5, (1080, 2340), (2560, 1320)));
        assert!((a.1 as f64 * 1.5 - b.1 as f64).abs() <= 9.0, "{a:?} {b:?}");
        assert_eq!(edges.picture_in(&edges.around(up)), up);
    }

    #[test]
    fn a_point_beside_the_picture_is_taken_to_its_edge() {
        let at = RECT { left: 700, top: 32, right: 1084, bottom: 864 };
        assert_eq!(in_picture(700, 32, &at), ((0, 0), true));
        assert_eq!(in_picture(1083, 863, &at), ((383, 831), true));
        assert_eq!(in_picture(1084, 500, &at), ((383, 468), false));
        assert_eq!(in_picture(10, 2000, &at), ((0, 831), false));
    }

    #[test]
    fn it_is_never_narrower_than_its_bar() {
        assert!((least((1080, 2340)) - 236.0 * 2340.0 / 1080.0).abs() < 0.01);
        // Lying on its side the width is the longer one, and that is enough for the bar.
        assert_eq!(least((2340, 1080)), 320.0);
    }
}
