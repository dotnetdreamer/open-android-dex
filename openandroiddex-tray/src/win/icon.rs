//! The icon by the clock: itself, how far a copy is, its few words under the
//! mouse, and the notices that come out of it.

use std::ptr::null;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::canvas::{Canvas, Ink, Rect};
use super::{look, reg};
use crate::log;

/// What the taskbar sends to the window behind the icon.
pub const NEWS: u32 = WM_APP + 1;
const ID: u32 = 1;

pub struct Icon {
    window: HWND,
    /// What is shown now, so nothing is told the taskbar twice.
    words: String,
    /// How far, in the icon's own pixels.
    bar: Option<i32>,
    picture: HICON,
}

impl Icon {
    pub fn new(window: HWND) -> Icon {
        let mut i = Icon { window, words: "Open Android DeX".into(), bar: None, picture: picture(None) };
        i.add();
        i
    }

    fn data(&self) -> NOTIFYICONDATAW {
        // SAFETY: plain numbers, for which 0 is a value.
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.window;
        d.uID = ID;
        d
    }

    /// Puts it there: at the start, and again when the taskbar was started anew.
    pub fn add(&mut self) {
        let mut d = self.data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = NEWS;
        d.hIcon = self.picture;
        fill(&mut d.szTip, &self.words);
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: the structure says its size, and its texts end with a 0.
        unsafe {
            // One left behind by a run that was killed goes first.
            Shell_NotifyIconW(NIM_DELETE, &d);
            if Shell_NotifyIconW(NIM_ADD, &d) == 0 {
                log!("icon: the taskbar did not take it (error {})", super::last_error());
            }
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }

    /// `words` under the mouse, and `done` (0 to 1) of a copy as a bar in it.
    pub fn show(&mut self, words: &str, done: Option<f32>) {
        let size = side();
        let bar = done.map(|d| (d.clamp(0.0, 1.0) * size as f32).round() as i32);
        if self.words == words && self.bar == bar {
            return;
        }
        let mut d = self.data();
        d.uFlags = NIF_TIP | NIF_SHOWTIP;
        fill(&mut d.szTip, words);
        let mut old = None;
        if self.bar != bar {
            d.uFlags |= NIF_ICON;
            d.hIcon = picture(done);
            old = Some(std::mem::replace(&mut self.picture, d.hIcon));
        }
        self.words = words.into();
        self.bar = bar;
        // SAFETY: as above; the icon shown before is let go once it is shown no more.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
            if let Some(o) = old {
                DestroyIcon(o);
            }
        }
    }

    /// The taskbar turned dark or light, or its icons are another size now.
    pub fn renew(&mut self) {
        let old = std::mem::replace(&mut self.picture, picture(None));
        self.bar = None;
        let mut d = self.data();
        d.uFlags = NIF_ICON;
        d.hIcon = self.picture;
        // SAFETY: as above.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &d);
            DestroyIcon(old);
        }
    }

    /// A notice, where this Windows shows them. `wrong`: that something went wrong.
    pub fn say(&self, text: &str, wrong: bool) {
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        fill(&mut d.szInfoTitle, "Open Android DeX");
        fill(&mut d.szInfo, text);
        d.dwInfoFlags = if wrong { NIIF_WARNING } else { NIIF_INFO } | NIIF_RESPECT_QUIET_TIME;
        // SAFETY: as above.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    /// Where on the screen it is.
    pub fn place(&self) -> RECT {
        // SAFETY: the structure says its size.
        unsafe {
            let mut who: NOTIFYICONIDENTIFIER = std::mem::zeroed();
            who.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
            who.hWnd = self.window;
            who.uID = ID;
            let mut r: RECT = std::mem::zeroed();
            if Shell_NotifyIconGetRect(&who, &mut r) != 0 {
                // It is somewhere: the mouse is as good a guess.
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                r = RECT { left: p.x, top: p.y, right: p.x + 1, bottom: p.y + 1 };
            }
            r
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        let d = self.data();
        // SAFETY: as above.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            DestroyIcon(self.picture);
        }
    }
}

/// Where Windows 11 keeps, for every icon it has seen, whether it is shown
/// beside the clock. (Windows 10 has no such list, and then nothing happens.)
const SEEN: &str = "Control Panel\\NotifyIconSettings";

/// Windows 11 puts a new icon under the arrow "Show hidden icons". A person who
/// just answered "Keep it there" saw it beside the clock in the question, and
/// would look for it in vain. So it goes there, once: only while nobody has
/// decided about it. Dragged under the arrow later, it stays there.
pub fn beside_the_clock() {
    std::thread::spawn(|| {
        let Ok(us) = std::env::current_exe() else { return };
        let us = us.to_string_lossy().into_owned();
        // Its entry is written a moment after the icon came.
        for _ in 0..20 {
            for k in reg::keys(false, SEEN) {
                let key = format!("{SEEN}\\{k}");
                if !reg::get(&key, "ExecutablePath").is_some_and(|p| is_us(&p, &us)) {
                    continue;
                }
                if reg::number(&key, "IsPromoted").is_none() {
                    log!("icon: put beside the clock ({})", reg::set_number(&key, "IsPromoted", 1));
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    });
}

/// Whether Windows means this program: under some folders of its own it writes
/// a number in braces in their place.
fn is_us(written: &str, us: &str) -> bool {
    let (written, us) = (written.to_lowercase(), us.to_lowercase());
    match written.strip_prefix('{').and_then(|p| p.split_once('}')) {
        Some((_, rest)) => rest.len() > 1 && us.ends_with(rest),
        None => written == us,
    }
}

fn side() -> i32 {
    // SAFETY: a number for a number.
    unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16)
}

/// The icon as wide as the taskbar wants it, with `done` of a bar in its foot.
fn picture(done: Option<f32>) -> HICON {
    let px = side();
    // SAFETY: what is made is let go here, but for the icon, which is the caller's.
    unsafe {
        // This program's third icon: the logo, simple enough for 16 pixels.
        let plain = LoadImageW(GetModuleHandleW(null()), 3 as *const u16, IMAGE_ICON, px, px, 0) as HICON;
        let (Some(done), false) = (done, plain.is_null()) else { return plain };
        let Some(mut c) = Canvas::new(px, px) else { return plain };
        c.clear(Ink(0));
        DrawIconEx(c.dc, 0, 0, plain, px, px, 0, std::ptr::null_mut(), windows_sys::Win32::UI::WindowsAndMessaging::DI_NORMAL);
        let (w, h) = (px as f32, (px as f32 / 5.0).round().max(3.0));
        let all = Rect::new(0.0, w - h, w, h);
        let dark = look::is_dark();
        // The bar cuts itself free of the picture, whatever is behind the two.
        c.shape(all, 1.0, if dark { Ink(0xFF20_2020) } else { Ink(0xFFFF_FFFF) }, None);
        c.shape(all, 1.0, if dark { Ink(0x59FF_FFFF) } else { Ink(0x5900_0000) }, None);
        let part = Rect::new(0.0, w - h, (w * done.clamp(0.0, 1.0)).max(1.0), h);
        c.shape(part, 1.0, if dark { Ink(0xFF6C_CB5F) } else { Ink(0xFF0F_7B0F) }, None);
        c.pixels();
        let mask = CreateBitmap(px, px, 1, 1, null());
        let i = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: c.bitmap() };
        let with = CreateIconIndirect(&i);
        DeleteObject(mask);
        if with.is_null() {
            return plain;
        }
        DestroyIcon(plain);
        with
    }
}

/// Text into a field of Windows', cut where it ends, never in the middle of a letter.
fn fill(field: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let mut b = [0u16; 2];
        let c = c.encode_utf16(&mut b);
        if at + c.len() >= field.len() {
            break;
        }
        field[at..at + c.len()].copy_from_slice(c);
        at += c.len();
    }
    field[at..].fill(0);
}

#[cfg(test)]
mod tests {
    /// As Windows writes the paths of icons it has seen.
    #[test]
    fn which_icon_is_ours() {
        let us = r"C:\Users\a\Open Android DeX\resources\bin\openandroiddex-tray.exe";
        assert!(super::is_us(&us.to_uppercase(), us));
        assert!(!super::is_us(r"D:\old\resources\bin\openandroiddex-tray.exe", us));
        let store = r"C:\Program Files\WindowsApps\x\resources\bin\openandroiddex-tray.exe";
        assert!(super::is_us(r"{6D809377-6AF0-444B-8957-A3773F02200E}\WindowsApps\x\resources\bin\openandroiddex-tray.exe", store));
        assert!(!super::is_us(r"{6D809377-6AF0-444B-8957-A3773F02200E}\WindowsApps\y\resources\bin\openandroiddex-tray.exe", store));
        assert!(!super::is_us("{6D809377-6AF0-444B-8957-A3773F02200E}", store));
    }

    #[test]
    fn words_are_cut_between_letters() {
        let mut f = [1u16; 4];
        super::fill(&mut f, "ab😀");
        assert_eq!(f, [97, 98, 0, 0]);
        super::fill(&mut f, "abcdef");
        assert_eq!(f, [97, 98, 99, 0]);
        super::fill(&mut f, "");
        assert_eq!(f, [0; 4]);
    }
}
