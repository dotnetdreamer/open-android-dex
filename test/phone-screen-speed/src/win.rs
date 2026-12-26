//! What the tool does, each as one command that says its result as one line of JSON.

use crate::desk::{Desk, Seen};
use crate::strip::{Part, Strip};
use std::fmt::Write as _;
use std::os::windows::process::CommandExt;
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type Said = Result<String, String>;
const USAGE: &str = "screen | start [--cwd DIR] [--env K=V].. [--log FILE] -- PROGRAM .. | watch PID SECONDS | press PID TIMES ACROSS DOWN | cost PID SECONDS | shot PID FILE";

pub fn run(a: &[&str]) -> Said {
    // All in real pixels, on a scaled screen too.
    unsafe { _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let number = |i: usize| a.get(i).and_then(|s| s.parse::<f64>().ok()).ok_or(USAGE);
    match a {
        ["screen"] => screen(),
        ["room"] => Ok(format!("{{\"area\":{}}}", room()?)),
        ["apart", command @ ..] => apart(command),
        ["start", rest @ ..] => start(rest),
        ["watch", ..] => watch(number(1)? as u32, number(2)?),
        ["press", ..] => press(number(1)? as u32, number(2)? as usize, number(3)?, number(4)?),
        ["drag", ..] => drag(number(1)? as u32, number(2)?, number(3)?, number(4)?, number(5)?),
        ["cost", ..] => cost(number(1)? as u32, number(2)?),
        ["tap", ..] => tap(number(1)? as u32, number(2)? as usize, number(3)?, number(4)?),
        ["pull", ..] => pull(number(1)? as u32, number(2)?, number(3)?, number(4)?, number(5)?),
        ["shot", _, file] => shot(number(1)? as u32, file),
        _ => Err(USAGE.into()),
    }
}

/// The performance counter, in milliseconds.
fn now() -> f64 {
    let mut t = 0;
    unsafe { _ = QueryPerformanceCounter(&mut t) };
    ms(t)
}

fn ms(t: i64) -> f64 {
    static EACH: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    t as f64
        * EACH.get_or_init(|| {
            let mut f = 1;
            unsafe { _ = QueryPerformanceFrequency(&mut f) };
            1000.0 / f as f64
        })
}

fn failed(what: &str) -> impl Fn(windows::core::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// The window of a program: the largest one it shows. And what is inside its frame, on the screen.
fn window(pid: u32) -> Option<(HWND, RECT)> {
    struct Look {
        pid: u32,
        best: Option<(HWND, RECT)>,
    }
    unsafe extern "system" fn each(h: HWND, to: LPARAM) -> BOOL {
        let look = &mut *(to.0 as *mut Look);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == look.pid && IsWindowVisible(h).as_bool() {
            let (mut r, mut p) = (RECT::default(), POINT::default());
            _ = GetClientRect(h, &mut r);
            _ = ClientToScreen(h, &mut p);
            let r = RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom };
            let size = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
            if size(&r) > look.best.map_or(10_000, |(_, b)| size(&b)) {
                look.best = Some((h, r));
            }
        }
        true.into()
    }
    let mut look = Look { pid, best: None };
    unsafe { _ = EnumWindows(Some(each), LPARAM(&mut look as *mut _ as isize)) };
    look.best
}

/// A window as it is being looked at: where it is, and where the strip is in it.
struct View {
    desk: Desk,
    hwnd: HWND,
    inside: RECT,
    strip: Option<Strip>,
}

impl View {
    fn of(pid: u32) -> Result<View, String> {
        let (hwnd, r) = window(pid).ok_or("that program has no window")?;
        let desk = Desk::at(r.left, r.top).map_err(failed("this computer's screen cannot be read"))?;
        // What hangs over the screen's edge cannot be read.
        let b = desk.bounds;
        let inside = RECT { left: r.left.max(b.left), top: r.top.max(b.top), right: r.right.min(b.right), bottom: r.bottom.min(b.bottom) };
        // On top of whatever lies there, for as long as it is looked at: what cannot be seen cannot be timed.
        over(hwnd, HWND_TOPMOST);
        Ok(View { desk, hwnd, inside, strip: None })
    }

    /// The window's picture as it is now, and the strip in it, waited for up to `wait` milliseconds.
    fn whole(&mut self, wait: f64) -> Result<Part, String> {
        let began = now();
        let mut part = None;
        while now() - began < wait {
            let Some(seen) = self.desk.next(50).map_err(failed("reading the screen"))? else { continue };
            let p = self.desk.read(&seen, self.inside).map_err(failed("reading the window"))?;
            self.strip = Strip::find(&p).filter(|s| s.number(&p, 0, 0).is_some());
            part = Some(p);
            if self.strip.is_some() {
                break;
            }
        }
        part.ok_or("no picture of the screen came".into())
    }

    /// The number the strip says in this picture.
    fn number(&mut self, seen: &Seen) -> Option<u16> {
        let s = self.strip?;
        let r = RECT {
            left: self.inside.left + s.left as i32,
            top: self.inside.top + s.top as i32 + s.high as i32 / 2 - 1,
            right: self.inside.left + (s.left + s.wide) as i32,
            bottom: self.inside.top + s.top as i32 + s.high as i32 / 2 + 1,
        };
        let p = self.desk.read(seen, r).ok()?;
        s.number(&p, s.left, s.top + s.high / 2 - 1)
    }

    fn strip_said(&self) -> String {
        self.strip.map_or("null".into(), |s| format!("[{},{},{},{}]", s.left, s.top, s.wide, s.high))
    }
}

impl Drop for View {
    fn drop(&mut self) {
        over(self.hwnd, HWND_NOTOPMOST);
    }
}

/// Lays a window over the others or lets it back among them. It gets no keyboard by that.
fn over(h: HWND, how: HWND) {
    unsafe { _ = SetWindowPos(h, Some(how), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// A window that changes all the time, so that the screen has a reason to be made anew. For `seconds`.
fn flicker(seconds: f64) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || unsafe {
        let style = WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let Ok(h) = CreateWindowExW(style, w!("STATIC"), w!("rate"), WS_POPUP | WS_VISIBLE, 0, 0, 40, 40, None, None, None, None) else { return };
        let (dc, began, mut light) = (GetDC(Some(h)), now(), false);
        while now() - began < seconds * 1000.0 {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            light = !light;
            let brush = CreateSolidBrush(COLORREF(if light { 0x808080 } else { 0x606060 }));
            FillRect(dc, &RECT { left: 0, top: 0, right: 40, bottom: 40 }, brush);
            _ = DeleteObject(brush.into());
            _ = GdiFlush();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        ReleaseDC(Some(h), dc);
        _ = DestroyWindow(h);
    })
}

fn screen() -> Said {
    let mut desk = Desk::at(0, 0).map_err(failed("this computer's screen cannot be read"))?;
    let hand = flicker(2.6);
    std::thread::sleep(std::time::Duration::from_millis(400));
    let (began, mut at) = (now(), vec![]);
    while now() - began < 2000.0 {
        if let Some(s) = desk.next(100).map_err(failed("reading the screen"))?.filter(|s| s.at != 0) {
            at.push(ms(s.at));
        }
    }
    _ = hand.join();
    let mut gaps: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    let of = |part: f64| gaps.get((gaps.len() as f64 * part) as usize).copied().unwrap_or(0.0);
    Ok(format!("{{\"pictures\":{},\"gap\":{:.2},\"gap5\":{:.2},\"gap95\":{:.2},\"area\":{}}}", at.len(), of(0.5), of(0.05), of(0.95), room()?))
}

/// Where windows may be: the screen without the taskbar.
fn room() -> Said {
    let mut r = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), Default::default()) }.map_err(|e| e.to_string())?;
    Ok(format!("[{},{},{},{}]", r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// A program, and all that it starts, on a desktop of their own that nobody sees, until it ends: somebody works at this
/// computer meanwhile, and no window comes up in front of them or takes their keyboard.
fn apart(command: &[&str]) -> Said {
    let mut line: Vec<u16> = format!("\"{}\"\0", command.join("\" \"")).encode_utf16().collect();
    let mut name: Vec<u16> = "phone-screen-speed\0".encode_utf16().collect();
    let mut code = 1;
    unsafe {
        let desktop = CreateDesktopW(PCWSTR(name.as_ptr()), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)
            .map_err(failed("no desktop of its own"))?;
        let own = |h| GetStdHandle(h).unwrap_or_default();
        let how = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(name.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: own(STD_INPUT_HANDLE),
            hStdOutput: own(STD_OUTPUT_HANDLE),
            hStdError: own(STD_ERROR_HANDLE),
            ..Default::default()
        };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, CREATE_NO_WINDOW, None, None, &how, &mut p)
            .map_err(failed("it does not start"))?;
        WaitForSingleObject(p.hProcess, INFINITE);
        _ = GetExitCodeProcess(p.hProcess, &mut code);
        _ = CloseDesktop(desktop);
    }
    std::process::exit(code as i32)
}

/// Starts a window's program and waits for its first picture: the one that carries a number.
fn start(a: &[&str]) -> Said {
    let mut cmd: Option<std::process::Command> = None;
    let (mut cwd, mut log, mut told, mut unseen, mut apart, mut env, mut i) = (None, None, None, false, false, vec![], 0);
    while i < a.len() {
        match (a[i], &mut cmd) {
            (arg, Some(c)) => _ = c.arg(arg),
            ("--", None) => {
                i += 1;
                cmd = Some(std::process::Command::new(a.get(i).ok_or(USAGE)?));
            }
            ("--unseen", None) => unseen = true,
            ("--apart", None) => apart = true,
            (key @ ("--cwd" | "--log" | "--told" | "--env"), None) => {
                i += 1;
                let v = *a.get(i).ok_or(USAGE)?;
                match key {
                    "--cwd" => cwd = Some(v),
                    "--log" => log = Some(v),
                    "--told" => told = Some(v),
                    _ => env.push(v.split_once('=').ok_or(USAGE)?),
                }
            }
            _ => return Err(USAGE.into()),
        }
        i += 1;
    }
    let mut cmd = cmd.ok_or(USAGE)?;
    cmd.envs(env).creation_flags(CREATE_NO_WINDOW.0).stdin(if told.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() });
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    if let Some(log) = log {
        let f = std::fs::File::create(log).map_err(|e| e.to_string())?;
        cmd.stdout(f.try_clone().map_err(|e| e.to_string())?).stderr(f);
    }
    // What it says is for whoever ran this. The program goes on after this one has ended, and must not hold that open.
    for own in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe { _ = GetStdHandle(own).and_then(|h| SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))) };
    }
    // Its window comes up in front of whatever the person has there, unless it is on a desktop of its own.
    if !apart {
        drop(Hand::free()?);
    }
    let mut desk = if unseen { None } else { Some(Desk::at(0, 0).map_err(failed("this computer's screen cannot be read"))?) };
    let mut began = now();
    let mut child = cmd.spawn().map_err(|e| format!("it does not start: {e}"))?;
    let running = now() - began;
    if let (Some(line), Some(mut to)) = (told, child.stdin.take()) {
        // As long as somebody takes who has opened a list and looks for a line in it. What counts is the time from then.
        std::thread::sleep(std::time::Duration::from_millis(1200));
        began = now();
        std::io::Write::write_all(&mut to, format!("{line}\n").as_bytes()).map_err(|e| format!("it does not listen: {e}"))?;
    }
    let (pid, mut shown, mut pictures) = (child.id(), None, 0);
    loop {
        let seen = match &mut desk {
            Some(d) => d.next(4).map_err(failed("reading the screen"))?,
            None => {
                std::thread::sleep(std::time::Duration::from_millis(2));
                None
            }
        };
        let Some((hwnd, r)) = window(pid) else {
            if let Ok(Some(end)) = child.try_wait() {
                return Err(format!("it ended before its first picture: {end}"));
            }
            if now() - began > 20_000.0 {
                return Err(format!("no window after 20 s (process {pid})"));
            }
            continue;
        };
        let shown = *shown.get_or_insert_with(|| {
            // Windows may open it behind the program that was last worked with, where nothing of it is to be seen.
            _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
            now()
        });
        if unseen {
            return Ok(format!(
                "{{\"pid\":{pid},\"began\":{began:.3},\"running\":{running:.1},\"window\":{:.1},\"inside\":[{},{},{},{}]}}",
                shown - began, r.left, r.top, r.right - r.left, r.bottom - r.top
            ));
        }
        if now() - began > 20_000.0 {
            return Err(format!("a window, and no picture in it with a number after 20 s (process {pid})"));
        }
        let (Some(seen), Some(desk)) = (seen, &mut desk) else { continue };
        let b = desk.bounds;
        let inside = RECT { left: r.left.max(b.left), top: r.top.max(b.top), right: r.right.min(b.right), bottom: r.bottom.min(b.bottom) };
        pictures += 1;
        let Ok(p) = desk.read(&seen, inside) else { continue };
        if let Some(n) = Strip::find(&p).and_then(|s| s.number(&p, 0, 0)) {
            let at = ms(seen.at);
            return Ok(format!(
                "{{\"pid\":{pid},\"began\":{began:.3},\"running\":{running:.1},\"window\":{:.1},\"picture\":{:.1},\"looked\":{pictures},\"n\":{n},\"inside\":[{},{},{},{}]}}",
                shown - began, at - began, r.left, r.top, r.right - r.left, r.bottom - r.top
            ));
        }
    }
}

/// Every new picture of the window: when it was on the screen, and the number in it. And what its program took meanwhile.
fn watch(pid: u32, seconds: f64) -> Said {
    let mut v = View::of(pid)?;
    v.whole(3000.0)?;
    let strip = v.strip_said();
    if v.strip.is_none() {
        return Err("the window does not show the page".into());
    }
    let (before, began) = (Cost::of(pid)?, now());
    let (seen, unread) = pictures(&mut v, seconds)?;
    let took = Cost::of(pid)?.since(&before, now() - began);
    Ok(format!("{{\"strip\":{strip},\"unread\":{unread},\"cost\":{took},\"seen\":[{seen}]}}"))
}

/// The page's pictures that come to the screen in that time, and how many could not be told apart.
fn pictures(v: &mut View, seconds: f64) -> Result<(String, usize), String> {
    let (began, mut out, mut unread) = (now(), String::new(), 0);
    while now() - began < seconds * 1000.0 {
        let Some(seen) = v.desk.next(100).map_err(failed("reading the screen"))? else { continue };
        if seen.at == 0 {
            continue;
        }
        match v.number(&seen) {
            Some(n) => _ = write!(out, "{}[{:.3},{n}]", if out.is_empty() { "" } else { "," }, ms(seen.at)),
            None => unread += 1,
        }
    }
    Ok((out, unread))
}

/// The person's own hand on the mouse ends a measurement at once. Windows does not say whose an input was, but when it
/// was: one later than the last of ours is somebody else's.
struct Hand {
    mine: u32,
}

impl Hand {
    fn last() -> u32 {
        let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe { _ = GetLastInputInfo(&mut i) };
        i.dwTime
    }

    fn note() -> std::path::PathBuf {
        std::env::temp_dir().join("oadx-ps-speed-hand")
    }

    /// Once nobody has touched this computer for a minute, which is waited for. The runs before this one do not count.
    fn free() -> Result<Hand, String> {
        let ours: u32 = std::fs::read_to_string(Self::note()).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let began = now();
        loop {
            let last = Self::last();
            let idle = unsafe { GetTickCount() }.wrapping_sub(last);
            if idle >= 60_000 || last <= ours.saturating_add(40) {
                return Ok(Hand { mine: last });
            }
            if now() - began > 600_000.0 {
                return Err(format!("somebody is using this computer, {idle} ms ago"));
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    fn alone(&self) -> Result<(), String> {
        if Self::last() > self.mine.saturating_add(40) {
            return Err("somebody took the mouse".into());
        }
        Ok(())
    }

    fn send(&mut self, flags: MOUSE_EVENT_FLAGS, x: i32, y: i32) {
        let (left, top, wide, high) = unsafe {
            (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN))
        };
        let mi = MOUSEINPUT {
            dx: ((x - left) * 65535 + wide / 2) / (wide - 1),
            dy: ((y - top) * 65535 + high / 2) / (high - 1),
            dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ..Default::default()
        };
        unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }], std::mem::size_of::<INPUT>() as i32) };
        self.mine = unsafe { GetTickCount() };
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        _ = std::fs::write(Self::note(), Self::last().max(self.mine).to_string());
    }
}

/// Real presses at one place, `across` and `down` from the strip's left upper corner in widths of the strip (without a
/// page: in parts of the window). Each is waited for until that place has changed on the screen.
fn press(pid: u32, times: usize, across: f64, down: f64) -> Said {
    let mut v = View::of(pid)?;
    v.whole(3000.0)?;
    let r = v.inside;
    let (x, y) = match v.strip {
        Some(s) => (r.left as f64 + s.left as f64 + s.wide as f64 * across, r.top as f64 + s.top as f64 + s.wide as f64 * down),
        None => (r.left as f64 + (r.right - r.left) as f64 * across, r.top as f64 + (r.bottom - r.top) as f64 * down),
    };
    let at = POINT { x: x as i32, y: y as i32 };
    let place = RECT { left: at.x - 12, top: at.y - 12, right: at.x + 12, bottom: at.y + 12 };
    if place.left < r.left || place.top < r.top || place.right > r.right || place.bottom > r.bottom {
        return Err("that place is not in the window".into());
    }
    let mut hand = Hand::free()?;
    let (front, mut was) = (unsafe { GetForegroundWindow() }, POINT::default());
    unsafe { _ = GetCursorPos(&mut was) };
    let result = presses(&mut v, &mut hand, pid, times, at, place);
    if hand.alone().is_ok() {
        hand.send(MOUSEEVENTF_MOVE, was.x, was.y);
        unsafe { _ = SetForegroundWindow(front) };
    }
    result
}

/// The mouse's messages put into the window's own queue, as Windows puts a real one's there: nobody's mouse is taken, and
/// nothing that lies over the window is in the way. `x`, `y`: parts of what is inside its edges.
struct Messages {
    hwnd: HWND,
    wide: f64,
    high: f64,
}

impl Messages {
    fn to(pid: u32) -> Result<Messages, String> {
        let (hwnd, r) = window(pid).ok_or("the window has gone")?;
        Ok(Messages { hwnd, wide: (r.right - r.left) as f64, high: (r.bottom - r.top) as f64 })
    }

    fn send(&self, what: u32, held: usize, x: f64, y: f64) -> Result<(), String> {
        let at = LPARAM(((y * self.high) as isize) << 16 | (x * self.wide) as isize);
        unsafe { PostMessageW(Some(self.hwnd), what, WPARAM(held), at) }.map_err(failed("the window takes no messages"))
    }
}

const HELD: usize = 1; // MK_LBUTTON

/// Presses at that place, and when each was made.
fn tap(pid: u32, times: usize, x: f64, y: f64) -> Said {
    let wait = |ms: f64| std::thread::sleep(std::time::Duration::from_secs_f64(ms / 1000.0));
    let (m, mut out, mut seed) = (Messages::to(pid)?, String::new(), 11u32);
    for i in 0..times {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        wait(380.0 + (seed >> 16) as f64 % 330.0);
        m.send(WM_MOUSEMOVE, 0, x, y)?;
        _ = write!(out, "{}{:.3}", if i == 0 { "" } else { "," }, now());
        m.send(WM_LBUTTONDOWN, HELD, x, y)?;
        wait(60.0);
        m.send(WM_LBUTTONUP, 0, x, y)?;
    }
    wait(400.0);
    Ok(format!("{{\"sent\":[{out}]}}"))
}

/// Ordinary mice say where they are 125 times a second.
const EVERY: f64 = 8.0;
/// Once along the way in this time is as fast as a hand goes without hurry.
const ALONG: f64 = 700.0;

/// [`drag`] by messages: from `from` to `to` and back, parts of the window's height.
fn pull(pid: u32, seconds: f64, x: f64, from: f64, to: f64) -> Said {
    let (m, mut moves) = (Messages::to(pid)?, String::new());
    m.send(WM_MOUSEMOVE, 0, x, from)?;
    m.send(WM_LBUTTONDOWN, HELD, x, from)?;
    let began = now();
    for i in 1.. {
        std::thread::sleep(std::time::Duration::from_secs_f64((began + i as f64 * EVERY - now()).max(0.0) / 1000.0));
        let t = now() - began;
        if t > seconds * 1000.0 {
            break;
        }
        let y = ((from + (to - from) * (1.0 - (t / ALONG % 2.0 - 1.0).abs())) * m.high).round() / m.high;
        _ = write!(moves, "{}[{:.3},{y:.5}]", if i == 1 { "" } else { "," }, now());
        m.send(WM_MOUSEMOVE, HELD, x, y)?;
    }
    m.send(WM_LBUTTONUP, 0, x, from)?;
    Ok(format!("{{\"moves\":[{moves}]}}"))
}

/// The mouse, held down, goes evenly up and down between two places over and over, as a hand does that drags a page: where
/// it was when, in the strip's widths below its upper edge, and the pictures that came meanwhile.
fn drag(pid: u32, seconds: f64, across: f64, from: f64, to: f64) -> Said {
    let mut v = View::of(pid)?;
    v.whole(3000.0)?;
    let (r, s) = (v.inside, v.strip.ok_or("the window does not show the page")?);
    let (x, top, wide) = (r.left + s.left as i32 + (s.wide as f64 * across) as i32, (r.top + s.top as i32) as f64, s.wide as f64);
    let mut hand = Hand::free()?;
    let (front, mut was) = (unsafe { GetForegroundWindow() }, POINT::default());
    unsafe { _ = GetCursorPos(&mut was) };
    let first = POINT { x, y: (top + wide * from) as i32 };
    hand.send(MOUSEEVENTF_MOVE, first.x, first.y);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut on = 0;
    unsafe { GetWindowThreadProcessId(GetAncestor(WindowFromPoint(first), GA_ROOT), Some(&mut on)) };
    if on != pid {
        return Err("another window lies over that place".into());
    }
    hand.send(MOUSEEVENTF_LEFTDOWN, first.x, first.y);
    let over = std::sync::atomic::AtomicBool::new(false);
    // The hand is a thread of its own, or it would wait for the pictures.
    let (moves, seen, taken) = std::thread::scope(|t| {
        let mover = t.spawn(|| {
            let (began, mut moves, mut taken) = (now(), String::new(), Ok(()));
            for i in 1.. {
                let due = began + i as f64 * EVERY;
                std::thread::sleep(std::time::Duration::from_secs_f64((due - now()).max(0.0) / 1000.0));
                taken = hand.alone();
                if taken.is_err() || over.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let along = (now() - began) / ALONG % 2.0;
                let y = (top + wide * (from + (to - from) * (1.0 - (along - 1.0).abs()))) as i32;
                hand.send(MOUSEEVENTF_MOVE, x, y);
                _ = write!(moves, "{}[{:.3},{:.5}]", if i == 1 { "" } else { "," }, now(), (y as f64 - top) / wide);
            }
            (moves, taken)
        });
        let seen = pictures(&mut v, seconds);
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        let (moves, taken) = mover.join().unwrap_or((String::new(), Err("the hand stopped".into())));
        (moves, seen, taken)
    });
    if taken.is_ok() {
        hand.send(MOUSEEVENTF_LEFTUP, x, first.y);
        hand.send(MOUSEEVENTF_MOVE, was.x, was.y);
        unsafe { _ = SetForegroundWindow(front) };
    }
    taken?;
    let (seen, unread) = seen?;
    Ok(format!("{{\"unread\":{unread},\"moves\":[{moves}],\"seen\":[{seen}]}}"))
}

fn presses(v: &mut View, hand: &mut Hand, pid: u32, times: usize, at: POINT, place: RECT) -> Said {
    let grey = |p: &Part| (0..p.h).flat_map(|y| (0..p.w).map(move |x| (x, y))).map(|(x, y)| p.grey(x, y)).sum::<u32>() as f64 / (p.w * p.h) as f64;
    let (mut out, mut missed, mut seed) = (String::new(), 0, 11u32);
    let mut is = None;
    hand.send(MOUSEEVENTF_MOVE, at.x, at.y);
    std::thread::sleep(std::time::Duration::from_millis(300));
    // The first one only takes the window to the front, and is not counted.
    for i in 0..=times {
        // At any moment between two pictures, here and on the phone, or all of them would come out alike.
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        let until = now() + 380.0 + (seed >> 16) as f64 % 330.0;
        while now() < until {
            if let Some(seen) = v.desk.next(8).map_err(failed("reading the screen"))? {
                is = v.desk.read(&seen, place).ok().map(|p| grey(&p)).or(is);
            }
        }
        hand.alone()?;
        let mut on = 0;
        unsafe { GetWindowThreadProcessId(GetAncestor(WindowFromPoint(at), GA_ROOT), Some(&mut on)) };
        if on != pid {
            return Err("another window lies over that place".into());
        }
        let was = is.ok_or("the place under the pointer was never seen")?;
        let sent = now();
        hand.send(MOUSEEVENTF_LEFTDOWN, at.x, at.y);
        let (mut found, mut up) = (None, false);
        while now() - sent < 1500.0 && found.is_none() {
            if !up && now() - sent > 60.0 {
                hand.send(MOUSEEVENTF_LEFTUP, at.x, at.y);
                up = true;
            }
            let Some(seen) = v.desk.next(8).map_err(failed("reading the screen"))? else { continue };
            let Ok(p) = v.desk.read(&seen, place) else { continue };
            let g = grey(&p);
            if (g - was).abs() > 25.0 && seen.at != 0 {
                found = Some((ms(seen.at), v.number(&seen)));
                is = Some(g);
            }
        }
        if !up {
            std::thread::sleep(std::time::Duration::from_millis(40));
            hand.send(MOUSEEVENTF_LEFTUP, at.x, at.y);
        }
        match found {
            _ if i == 0 => {}
            Some((t, n)) => _ = write!(out, "{}[{sent:.3},{t:.3},{}]", if out.is_empty() { "" } else { "," }, n.map_or("null".into(), |n| n.to_string())),
            None => missed += 1,
        }
    }
    Ok(format!("{{\"missed\":{missed},\"at\":[{},{}],\"presses\":[{out}]}}", at.x, at.y))
}

/// What a program and everything it started have used so far. The counter of cycles is the time-stamp counter, which runs
/// at one rate whatever the processor does: time, then, on a fine scale.
struct Cost {
    all: Vec<(u32, String, u64, usize, usize)>,
    ticks: u64,
}

impl Cost {
    fn of(pid: u32) -> Result<Cost, String> {
        let mut family = vec![pid];
        let mut names = std::collections::HashMap::new();
        unsafe {
            let shot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(failed("the list of programs"))?;
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut each = Process32FirstW(shot, &mut e);
            let mut list = vec![];
            while each.is_ok() {
                let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                names.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..end]));
                list.push((e.th32ProcessID, e.th32ParentProcessID));
                each = Process32NextW(shot, &mut e);
            }
            _ = CloseHandle(shot);
            let mut i = 0;
            while i < family.len() {
                family.extend(list.iter().filter(|(_, parent)| *parent == family[i]).map(|(own, _)| *own).collect::<Vec<_>>());
                i += 1;
            }
            let mut all = vec![];
            for p in family {
                let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p) else { continue };
                let (mut cycles, mut m) = (0, PROCESS_MEMORY_COUNTERS_EX2::default());
                _ = QueryProcessCycleTime(h, &mut cycles);
                let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
                _ = GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size);
                _ = CloseHandle(h);
                all.push((p, names.remove(&p).unwrap_or_default(), cycles, m.PrivateWorkingSetSize, m.WorkingSetSize));
            }
            if all.is_empty() {
                return Err("that program does not run".into());
            }
            Ok(Cost { all, ticks: std::arch::x86_64::_rdtsc() })
        }
    }

    /// As JSON: for each program the part of one processor core it had, in per cent, and its memory in MB (its own, as the
    /// Task Manager counts it, and with what it shares).
    fn since(&self, before: &Cost, took: f64) -> String {
        let ticks = (self.ticks - before.ticks) as f64;
        let mut s = format!("{{\"ms\":{took:.0},\"ticksPerMs\":{:.0},\"programs\":[", ticks / took);
        for (i, (pid, name, cycles, own, with)) in self.all.iter().enumerate() {
            let was = before.all.iter().find(|b| b.0 == *pid).map_or(0, |b| b.2);
            let mb = |n: usize| n as f64 / 1048576.0;
            _ = write!(
                s,
                "{}{{\"name\":\"{name}\",\"core\":{:.2},\"mcycles\":{:.1},\"own\":{:.1},\"with\":{:.1}}}",
                if i == 0 { "" } else { "," }, (cycles - was) as f64 / ticks * 100.0, (cycles - was) as f64 / 1e6, mb(*own), mb(*with)
            );
        }
        s + "]}"
    }
}

fn cost(pid: u32, seconds: f64) -> Said {
    let (before, began) = (Cost::of(pid)?, now());
    std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
    Ok(Cost::of(pid)?.since(&before, now() - began))
}

fn shot(pid: u32, file: &str) -> Said {
    let mut v = View::of(pid)?;
    let p = v.whole(1500.0)?;
    std::fs::write(file, &p.px).map_err(|e| e.to_string())?;
    let n = v.strip.and_then(|s| s.number(&p, 0, 0)).map_or("null".into(), |n| n.to_string());
    Ok(format!("{{\"w\":{},\"h\":{},\"strip\":{},\"n\":{n}}}", p.w, p.h, v.strip_said()))
}
