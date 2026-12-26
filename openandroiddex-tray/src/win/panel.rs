//! The panel's window: above the clock, gone as soon as anything else is
//! clicked, and with it everything it took.
//!
//! What can be pressed in it are Windows' own buttons, painted by sheet.rs.
//! So Tab, the arrows, Space, Enter and Esc do what they do everywhere, and a
//! screen reader reads each by its name, without a word of code here for it.
//!
//! With [`View::moves`] it is the small card that comes by itself. Nobody has
//! called it, so it takes neither the keyboard nor the front from the program
//! somebody is typing in, and it goes when the one who opened it says so.

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MARGINS, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, WM_MOUSELEAVE};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::canvas::{Canvas, Ink, Rect};
use super::look::Look;
use super::sheet::{draw, logo_wide, Do, Hand, Sheet, Spot, View};
use super::wide;
use crate::log;

const CLASS: &str = "OpenAndroidDeXPanel";
/// From the screen's edge and from the taskbar, as Windows 11's own panels are.
const AWAY: f32 = 12.0;

struct Panel {
    hwnd: HWND,
    look: Look,
    /// Windows blurs what is behind, and the picture leaves it to be seen.
    glass: bool,
    /// The small card, and not the panel.
    small: bool,
    view: View,
    hand: Hand,
    sheet: Sheet,
    canvas: Option<Canvas>,
    logo: Option<Canvas>,
    buttons: Vec<Button>,
    /// The icon it belongs to.
    icon: RECT,
    press: fn(Do),
}

struct Button {
    hwnd: HWND,
    spot: Spot,
}

thread_local! {
    /// Windows calls back into this file from many of its calls, so nothing
    /// here is held while one is made.
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    /// The click that closed it was on its own icon, whose click is still to come.
    static BY_ICON: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Panel) -> R) -> Option<R> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

pub fn is_open() -> bool {
    with(|p| !p.small) == Some(true)
}

pub fn is_card() -> bool {
    with(|p| p.small) == Some(true)
}

/// The mouse is on it.
pub fn is_under_mouse() -> bool {
    let Some(hwnd) = with(|p| p.hwnd) else { return false };
    // SAFETY: our own window, and plain numbers.
    unsafe {
        let (mut r, mut at): (RECT, POINT) = std::mem::zeroed();
        GetWindowRect(hwnd, &mut r) != 0 && GetCursorPos(&mut at) != 0 && PtInRect(&r, at) != 0
    }
}

/// Whether the click that is being told of now has just closed the panel.
pub fn just_closed_by_icon() -> bool {
    BY_ICON.with(|b| b.borrow_mut().take()).is_some_and(|t| t.elapsed() < Duration::from_millis(700))
}

/// Where the small card comes, as the taskbar's own notices do: at the end of
/// the taskbar with the clock.
pub fn corner() -> RECT {
    // SAFETY: a number for a number.
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    RECT { left: w - 1, top: h - 1, right: w, bottom: h }
}

/// Opens it at `icon`. `press` is called with what is pressed. `keys`: it was
/// opened with the keyboard, so it shows from the start where that is.
pub fn open(icon: RECT, view: View, keys: bool, press: fn(Do)) {
    // The one that is there may be the other kind.
    close();
    let small = !view.moves.is_empty();
    let t = Instant::now();
    // SAFETY: a window of our own class on this thread; every text ends with a 0.
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide(CLASS);
        let c = WNDCLASSW {
            // Where Windows gives no shadow of its own (Windows 10).
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(window),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&c);
        // On the icon's screen from the start: the size of things there is the one that counts.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | if small { WS_EX_NOACTIVATE } else { 0 },
            class.as_ptr(),
            wide("Open Android DeX").as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            icon.left,
            icon.top,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return log!("panel: no window: error {}", super::last_error());
        }
        let look = Look::now(GetDpiForWindow(hwnd));
        let glass = dress(hwnd, &look);
        let logo = logo((logo_wide(&view) * look.scale).round() as i32);
        PANEL.with(|p| {
            *p.borrow_mut() = Some(Panel {
                hwnd,
                look,
                glass,
                small,
                view: view.clone(),
                hand: Hand::default(),
                sheet: Sheet::default(),
                canvas: None,
                logo,
                buttons: Vec::new(),
                icon,
                press,
            })
        });
        lay_out(view);
        SendMessageW(hwnd, WM_CHANGEUISTATE, ((UISF_HIDEFOCUS << 16) | if keys { UIS_CLEAR } else { UIS_SET }) as usize, 0);
        rise(hwnd);
        if small {
            return;
        }
        SetForegroundWindow(hwnd);
        if let Some(first) = with(|p| p.buttons.first().map(|b| b.hwnd)).flatten() {
            SetFocus(first);
        }
    }
    log!("panel: open after {} ms", t.elapsed().as_millis());
}

pub fn close() {
    // Out of its place first: its window's end calls back here.
    let gone = PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()));
    if let Some(p) = gone {
        // SAFETY: ours; its buttons go with it.
        unsafe { DestroyWindow(p.hwnd) };
    }
}

/// Shows what is so now, when that is another thing than before.
pub fn update(view: View) {
    if with(|p| p.view != view) == Some(true) {
        lay_out(view);
    }
    if is_card() && !is_under_mouse() {
        make_way();
    }
}

/// Windows' own notices come in the same corner, over everything: while one is
/// there the small card stands above it, and comes down again after it.
fn make_way() {
    let Some((hwnd, icon, w, h, scale, still)) = with(|p| (p.hwnd, p.icon, p.sheet.w, p.sheet.h, p.look.scale, p.look.still)) else { return };
    let to = above(place(&icon, w, h, scale), &notices(), (AWAY * scale) as i32);
    // SAFETY: our own window.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut r);
        if (r.left, r.top) != (to.left, to.top) {
            glide(hwnd, r.top, &to, still);
        }
    }
}

/// `at`, or as far up from there as leaves these to be seen.
fn above(mut at: RECT, notices: &[RECT], gap: i32) -> RECT {
    let high = at.bottom - at.top;
    for n in notices {
        let apart = n.right <= at.left || n.left >= at.right || n.bottom <= at.top || n.top >= at.bottom;
        // One that leaves no room above it is no notice, but the start menu or the like.
        if !apart && n.top - gap - high > 0 {
            at.top = n.top - gap - high;
            at.bottom = at.top + high;
        }
    }
    at
}

/// Where Windows shows notices now. The window for them is always there, and
/// hidden ("cloaked") without one.
fn notices() -> Vec<RECT> {
    let class = wide("Windows.UI.Core.CoreWindow");
    let mut all = Vec::new();
    // SAFETY: looking at other programs' windows, which are asked nothing.
    unsafe {
        let mut w = FindWindowExW(null_mut(), null_mut(), class.as_ptr(), null());
        while !w.is_null() {
            let mut hidden = 0i32;
            let mut r: RECT = std::mem::zeroed();
            let known = DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut hidden as *mut i32 as *mut _, 4) == 0;
            if known && hidden == 0 && IsWindowVisible(w) != 0 && GetWindowRect(w, &mut r) != 0 && r.bottom > r.top {
                all.push(r);
            }
            w = FindWindowExW(null_mut(), w, class.as_ptr(), null());
        }
    }
    // From the bottom up: above one, the next may be in the way.
    all.sort_by_key(|r| -r.top);
    all
}

/// Keys for the panel, before anyone else gets them.
pub fn takes(m: &MSG) -> bool {
    let Some(hwnd) = with(|p| p.hwnd) else { return false };
    // SAFETY: windows of this thread.
    unsafe {
        if m.message == WM_KEYDOWN && m.wParam == VK_RETURN as usize {
            let on = GetFocus();
            if !on.is_null() && IsChild(hwnd, on) != 0 {
                SendMessageW(on, BM_CLICK, 0, 0);
                return true;
            }
        }
        IsDialogMessageW(hwnd, m) != 0
    }
}

/// Windows 11's round corners and blurred background, where there are any.
/// Answers whether there is such a background.
unsafe fn dress(hwnd: HWND, look: &Look) -> bool {
    let set = |what, v: i32| DwmSetWindowAttribute(hwnd, what as u32, &v as *const i32 as *const _, 4) == 0;
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, look.dark as i32);
    set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    if look.solid || !set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW) {
        return false;
    }
    let all = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    DwmExtendFrameIntoClientArea(hwnd, &all) == 0
}

/// The app's own picture, this program's first icon.
pub fn logo(px: i32) -> Option<Canvas> {
    // SAFETY: the icon is let go again; the canvas is as big as what is drawn in it.
    unsafe {
        #[allow(unused_mut)]
        let mut icon = LoadImageW(GetModuleHandleW(null()), 1 as *const u16, IMAGE_ICON, px, px, 0);
        #[cfg(test)]
        if icon.is_null() {
            // The tests are another program, which has no icon.
            let file = wide(concat!(env!("CARGO_MANIFEST_DIR"), r"\..\open-android-dex-tauri\src-tauri\icons\icon.ico"));
            icon = LoadImageW(null_mut(), file.as_ptr(), IMAGE_ICON, px, px, LR_LOADFROMFILE);
        }
        if icon.is_null() {
            return None;
        }
        let mut c = Canvas::new(px, px)?;
        c.clear(Ink(0));
        DrawIconEx(c.dc, 0, 0, icon as _, px, px, 0, null_mut(), DI_NORMAL);
        DestroyIcon(icon as _);
        Some(c)
    }
}

/// Everything in its place for `view`: the picture, the buttons, the window's size.
fn lay_out(view: View) {
    struct Change {
        hwnd: HWND,
        at: RECT,
        new: Vec<Spot>,
        gone: Vec<HWND>,
        moved: Vec<(HWND, Spot)>,
    }
    let change = with(|p| {
        p.view = view;
        let sheet = draw(&p.view, &p.look, &p.hand, None, None);
        let mut at = place(&p.icon, sheet.w, sheet.h, p.look.scale);
        if p.small {
            // SAFETY: our own window.
            let mut now: RECT = unsafe { std::mem::zeroed() };
            if unsafe { IsWindowVisible(p.hwnd) != 0 && GetWindowRect(p.hwnd, &mut now) != 0 } {
                // It grows from where it stands. Anywhere else it glides to (`make_way`).
                at = RECT { top: now.bottom - sheet.h, bottom: now.bottom, ..at };
            } else {
                at = above(at, &notices(), (AWAY * p.look.scale) as i32);
            }
        }
        let mut c = Change { hwnd: p.hwnd, at, new: Vec::new(), gone: Vec::new(), moved: Vec::new() };
        for s in &sheet.spots {
            match p.buttons.iter_mut().find(|b| b.spot.what == s.what) {
                Some(b) => {
                    if b.spot != *s {
                        c.moved.push((b.hwnd, s.clone()));
                        b.spot = s.clone();
                    }
                }
                None => c.new.push(s.clone()),
            }
        }
        p.buttons.retain(|b| {
            let stays = sheet.spots.iter().any(|s| s.what == b.spot.what);
            if !stays {
                c.gone.push(b.hwnd);
            }
            stays
        });
        if p.canvas.as_ref().is_none_or(|c| (c.w, c.h) != (sheet.w, sheet.h)) {
            p.canvas = Canvas::new(sheet.w, sheet.h);
        }
        p.sheet = sheet;
        c
    });
    let Some(c) = change else { return };
    // SAFETY: windows of this thread, and texts that end with a 0.
    unsafe {
        let focus = GetFocus();
        let lost = c.gone.contains(&focus);
        for h in c.gone {
            DestroyWindow(h);
        }
        for (h, s) in &c.moved {
            SetWindowPos(*h, null_mut(), s.at.x as i32, s.at.y as i32, s.at.w as i32, s.at.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW);
            SetWindowTextW(*h, wide(&s.name).as_ptr());
        }
        let instance = GetModuleHandleW(null());
        for s in c.new {
            let h = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&s.name).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_CLIPSIBLINGS | BS_OWNERDRAW as u32,
                s.at.x as i32,
                s.at.y as i32,
                s.at.w as i32,
                s.at.h as i32,
                c.hwnd,
                null_mut(),
                instance,
                null(),
            );
            if h.is_null() {
                continue;
            }
            // Its own words first, and Windows' after them.
            let own = SetWindowLongPtrW(h, GWLP_WNDPROC, button as *const () as isize);
            SetWindowLongPtrW(h, GWLP_USERDATA, own);
            with(|p| p.buttons.push(Button { hwnd: h, spot: s }));
        }
        // From the top down, for the Tab key, and no card lies over the buttons in it.
        let order = with(|p| {
            let spots = &p.sheet.spots;
            p.buttons.sort_by_key(|b| spots.iter().position(|s| s.what == b.spot.what));
            p.buttons.iter().map(|b| (b.hwnd, b.spot.at, inside(b, &p.buttons))).collect::<Vec<_>>()
        });
        let mut before = HWND_TOP;
        for (h, at, holes) in order.unwrap_or_default() {
            SetWindowPos(h, before, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW);
            before = h;
            let whole = CreateRectRgn(0, 0, at.w as i32, at.h as i32);
            for r in holes {
                let hole = CreateRectRgn((r.x - at.x) as i32, (r.y - at.y) as i32, (r.right() - at.x) as i32, (r.bottom() - at.y) as i32);
                CombineRgn(whole, whole, hole, RGN_DIFF);
                DeleteObject(hole);
            }
            // The region is the window's from then on.
            SetWindowRgn(h, whole, 0);
        }
        let (at, w, h) = (c.at, c.at.right - c.at.left, c.at.bottom - c.at.top);
        SetWindowPos(c.hwnd, HWND_TOPMOST, at.left, at.top, w, h, SWP_NOACTIVATE | SWP_NOREDRAW);
        if lost {
            if let Some(first) = with(|p| p.buttons.first().map(|b| b.hwnd)).flatten() {
                SetFocus(first);
            }
        }
    }
    repaint();
}

/// The places of the buttons that lie in this one.
fn inside(b: &Button, all: &[Button]) -> Vec<Rect> {
    let a = b.spot.at;
    all.iter()
        .filter(|o| o.hwnd != b.hwnd)
        .map(|o| o.spot.at)
        .filter(|r| r.x >= a.x && r.y >= a.y && r.right() <= a.right() && r.bottom() <= a.bottom())
        .collect()
}

/// The picture anew, and all of it shown.
fn repaint() {
    let hwnd = with(|p| {
        let Some(c) = &mut p.canvas else { return p.hwnd };
        c.clear(if p.glass { Ink(0) } else { p.look.inks.ground });
        draw(&p.view, &p.look, &p.hand, Some(c), p.logo.as_mut());
        p.hwnd
    });
    if let Some(h) = hwnd {
        // SAFETY: ours.
        unsafe { RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE) };
    }
}

/// Over the icon, and never past the edge of its screen's free part.
fn place(icon: &RECT, w: i32, h: i32, scale: f32) -> RECT {
    let gap = (AWAY * scale).round() as i32;
    // SAFETY: the structure says its size.
    let (all, work) = unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromRect(icon, MONITOR_DEFAULTTONEAREST), &mut m);
        (m.rcMonitor, m.rcWork)
    };
    at_edge(icon, w, h, gap, all, work)
}

fn at_edge(icon: &RECT, w: i32, h: i32, gap: i32, all: RECT, work: RECT) -> RECT {
    let keep = |v: i32, from: i32, to: i32| v.clamp(from, to.max(from));
    let mut x = keep((icon.left + icon.right - w) / 2, work.left + gap, work.right - gap - w);
    let mut y = keep((icon.top + icon.bottom - h) / 2, work.top + gap, work.bottom - gap - h);
    if work.left > all.left {
        x = work.left + gap;
    } else if work.right < all.right {
        x = work.right - gap - w;
    } else if work.top > all.top {
        y = work.top + gap;
    } else if work.bottom < all.bottom {
        y = work.bottom - gap - h;
    } else {
        // A taskbar that hides leaves no room for itself. It is out now, for the icon was clicked.
        y = if icon.top > (all.top + all.bottom) / 2 { icon.top - gap - h } else { icon.bottom + gap };
        y = keep(y, all.top + gap, all.bottom - gap - h);
    }
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Comes up a little, out of the taskbar's direction, in the time Windows' own take.
unsafe fn rise(hwnd: HWND) {
    let Some((still, scale)) = with(|p| (p.look.still, p.look.scale)) else { return };
    // Shown to nobody until it is painted: no empty frame before the first.
    let cloak = |v: i32| DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, &v as *const i32 as *const _, 4);
    cloak(1);
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(hwnd, &mut r);
    let far = if still { 0.0 } else { 14.0 * scale };
    let at = |by: f32| SetWindowPos(hwnd, HWND_TOPMOST, r.left, r.top + by.round() as i32, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    at(far);
    UpdateWindow(hwnd);
    RedrawWindow(hwnd, null(), null_mut(), RDW_UPDATENOW | RDW_ALLCHILDREN);
    DwmFlush();
    cloak(0);
    glide(hwnd, r.top + far.round() as i32, &r, still);
}

/// Moves it from the height `from` to its place, fast at first and then slower.
unsafe fn glide(hwnd: HWND, from: i32, to: &RECT, still: bool) {
    let t = Instant::now();
    loop {
        let k = if still { 1.0 } else { (t.elapsed().as_secs_f32() / 0.13).min(1.0) };
        let y = to.top + ((from - to.top) as f32 * (1.0 - k).powi(3)).round() as i32;
        SetWindowPos(hwnd, HWND_TOPMOST, to.left, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        if k >= 1.0 {
            break;
        }
        DwmFlush();
    }
}

fn what_is(h: HWND) -> Option<Do> {
    with(|p| p.buttons.iter().find(|b| b.hwnd == h).map(|b| b.spot.what.clone())).flatten()
}

/// Changes what the mouse or a key is on, and shows it.
fn touch(f: impl FnOnce(&mut Hand)) {
    let changed = with(|p| {
        let before = p.hand.clone();
        f(&mut p.hand);
        p.hand != before
    });
    if changed == Some(true) {
        repaint();
    }
}

unsafe extern "system" fn window(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            with(|p| {
                if let Some(c) = &p.canvas {
                    BitBlt(dc, 0, 0, c.w, c.h, c.dc, 0, 0, SRCCOPY);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_DRAWITEM => {
            let d = &*(l as *const DRAWITEMSTRUCT);
            if let Some(what) = what_is(d.hwndItem) {
                let is = |bit| d.itemState & bit != 0;
                let (focus, down) = (is(ODS_FOCUS) && !is(ODS_NOFOCUSRECT), is(ODS_SELECTED));
                touch(|h| {
                    let set = |of: &mut Option<Do>, on: bool| {
                        if on {
                            *of = Some(what.clone());
                        } else if of.as_ref() == Some(&what) {
                            *of = None;
                        }
                    };
                    set(&mut h.focus, focus);
                    set(&mut h.down, down);
                });
                with(|p| {
                    let at = p.buttons.iter().find(|b| b.hwnd == d.hwndItem).map(|b| b.spot.at);
                    if let (Some(c), Some(r)) = (&p.canvas, at) {
                        BitBlt(d.hDC, 0, 0, r.w as i32, r.h as i32, c.dc, r.x as i32, r.y as i32, SRCCOPY);
                    }
                });
            }
            1
        }
        // Windows would fill a button with this before it is painted.
        WM_CTLCOLORBTN => GetStockObject(NULL_BRUSH) as LRESULT,
        WM_COMMAND => {
            if l == 0 {
                // Esc.
                if w & 0xFFFF == IDCANCEL as usize {
                    close();
                }
            } else if (w >> 16) as u32 & 0xFFFF == BN_CLICKED {
                if let (Some(what), Some(press)) = (what_is(l as HWND), with(|p| p.press)) {
                    press(what);
                }
            }
            0
        }
        WM_MOUSEACTIVATE if is_card() => MA_NOACTIVATE as LRESULT,
        WM_ACTIVATE => {
            if w & 0xFFFF == WA_INACTIVE as usize && !is_card() {
                let mut at = POINT { x: 0, y: 0 };
                GetCursorPos(&mut at);
                if with(|p| PtInRect(&p.icon, at) != 0) == Some(true) {
                    BY_ICON.with(|b| *b.borrow_mut() = Some(Instant::now()));
                }
                // Not in the middle of this: Windows is not through with it.
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            0
        }
        // Another screen, other colours: it is opened again in a second.
        WM_CLOSE | WM_DPICHANGED | WM_DISPLAYCHANGE => {
            close();
            0
        }
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}

/// A button's own words, for the one thing Windows' buttons do not tell: the mouse over them.
unsafe extern "system" fn button(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let me = what_is(hwnd);
            if me.is_some() && with(|p| p.hand.over != me) == Some(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
                touch(|h| h.over = me);
            }
        }
        WM_MOUSELEAVE => {
            let me = what_is(hwnd);
            touch(|h| {
                if h.over == me {
                    h.over = None;
                }
            });
        }
        WM_ERASEBKGND => return 1,
        _ => {}
    }
    let own: WNDPROC = std::mem::transmute(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    CallWindowProcW(own, hwnd, message, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_its_screen_beside_the_taskbar() {
        let all = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let of = |r: RECT| (r.left, r.top, r.right, r.bottom);
        // Below, the icon near the right edge: as far right as it goes.
        let below = r(0, 0, 1920, 1032);
        assert_eq!(of(at_edge(&r(1880, 1040, 1904, 1072), 360, 200, 12, all, below)), (1548, 820, 1908, 1020));
        // In the middle of the bar it stands over its icon.
        assert_eq!(at_edge(&r(1000, 1040, 1024, 1072), 360, 200, 12, all, below).left, 832);
        // Above, left and right.
        assert_eq!(at_edge(&r(1000, 8, 1024, 40), 360, 200, 12, all, r(0, 48, 1920, 1080)).top, 60);
        assert_eq!(at_edge(&r(10, 1000, 34, 1024), 360, 200, 12, all, r(62, 0, 1920, 1080)).left, 74);
        assert_eq!(at_edge(&r(1880, 1000, 1904, 1024), 360, 200, 12, all, r(0, 0, 1858, 1080)).right, 1846);
        // One that hides itself.
        assert_eq!(at_edge(&r(1880, 1040, 1904, 1072), 360, 200, 12, all, all).bottom, 1028);
        // Above Windows' notices, one or two, and never off the screen for them.
        let card = r(1548, 906, 1908, 1020);
        let notice = r(1524, 860, 1920, 1032);
        assert_eq!(of(above(card, &[], 12)), of(card));
        assert_eq!(of(above(card, &[notice], 12)), (1548, 734, 1908, 848));
        assert_eq!(of(above(card, &[notice, r(1524, 680, 1920, 860)], 12)), (1548, 554, 1908, 668));
        assert_eq!(of(above(card, &[r(0, 0, 800, 1032), r(1500, 40, 1920, 1032)], 12)), of(card));
        // Higher than the screen: its top is what is seen.
        assert_eq!(at_edge(&r(1880, 1040, 1904, 1072), 360, 5000, 12, all, below).top, 1032 - 12 - 5000);
    }
}
