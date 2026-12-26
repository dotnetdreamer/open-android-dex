//! The panel's picture: pixels that each say how much they cover, painted here
//! and handed to Windows whole.
//!
//! The panel lies on the blurred background Windows 11 gives its own flyouts,
//! and GDI, which knows no transparency, cannot draw on that. What can
//! (Direct2D, GDI+) would take more memory than the rest of this program. A
//! panel is a few rounded rectangles and lines of text, so it is done by hand:
//! the shapes from their distance to each pixel, the text by GDI, white on
//! black, as a mask.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

/// A colour and how much it covers, 0xAARRGGBB, as the design pages of Windows write them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Ink(pub u32);

impl Ink {
    fn part(self, shift: u32) -> f32 {
        (self.0 >> shift & 0xFF) as f32
    }

    pub fn alpha(self) -> f32 {
        self.part(24) / 255.0
    }

    /// The same colour, covering `by` as much.
    pub fn faded(self, by: f32) -> Ink {
        Ink(self.0 & 0x00FF_FFFF | ((self.part(24) * by.clamp(0.0, 1.0)).round() as u32) << 24)
    }

    /// This one lying on `under`, which covers everything.
    #[cfg(test)]
    pub fn on(self, under: Ink) -> Ink {
        let a = self.alpha();
        let c = |shift| ((self.part(shift) * a + under.part(shift) * (1.0 - a)).round() as u32) << shift;
        Ink(0xFF00_0000 | c(16) | c(8) | c(0))
    }

    /// How well two colours can be told apart, 1 to 21, as the web's rules
    /// count it. Both cover everything. Text needs 4.5.
    pub fn contrast(self, other: Ink) -> f32 {
        let light = |i: Ink| {
            let c = |shift| {
                let v = i.part(shift) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * c(16) + 0.7152 * c(8) + 0.0722 * c(0)
        };
        let (a, b) = (light(self), light(other));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Where something is, in pixels.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    /// Smaller by `by` on every side.
    pub fn inner(self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }
}

/// How text sits in its place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sit {
    Left,
    Middle,
    Right,
    /// Over as many lines as there is room for, from the top.
    Lines,
}

/// A picture of 32-bit pixels.
pub struct Canvas {
    pub dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    px: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Canvas> {
        let (w, h) = (w.max(1), h.max(1));
        // SAFETY: the header says its size; what is made is freed in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut i: BITMAPINFO = std::mem::zeroed();
            i.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            i.bmiHeader.biWidth = w;
            i.bmiHeader.biHeight = -h; // the top line first
            i.bmiHeader.biPlanes = 1;
            i.bmiHeader.biBitCount = 32;
            let mut px = null_mut();
            let bitmap = CreateDIBSection(dc, &i, DIB_RGB_COLORS, &mut px, null_mut(), 0);
            if bitmap.is_null() || px.is_null() {
                DeleteDC(dc);
                return None;
            }
            let before = SelectObject(dc, bitmap);
            Some(Canvas { dc, bitmap, before, px: px as *mut u32, w, h })
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap has exactly this many, for as long as it lives, and GDI has finished with it.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize)
        }
    }

    pub fn bitmap(&self) -> HBITMAP {
        self.bitmap
    }

    pub fn clear(&mut self, ink: Ink) {
        let v = ready(ink, 1.0);
        self.pixels().fill(v);
    }

    /// A rounded rectangle, or only its edge, so wide. A circle and a pill are some too.
    pub fn shape(&mut self, r: Rect, radius: f32, ink: Ink, edge: Option<f32>) {
        self.shape_in(r, radius, ink, edge, r.inner(-1.0));
    }

    /// The part of it that lies in `only`.
    pub fn shape_in(&mut self, r: Rect, radius: f32, ink: Ink, edge: Option<f32>, only: Rect) {
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let (hw, hh) = (r.w / 2.0 - radius, r.h / 2.0 - radius);
        self.cover(only, ink, |x, y| {
            let (dx, dy) = ((x - cx).abs() - hw, (y - cy).abs() - hh);
            // How far outside the edge the pixel's middle is; less than 0 is inside.
            let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            0.5 - edge.map_or(d, |w| (d + w / 2.0).abs() - w / 2.0)
        });
    }

    /// A shape with corners, for the few small signs no font of Windows has.
    pub fn corners(&mut self, at: &[(f32, f32)], ink: Ink) {
        let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in at {
            (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
        }
        self.cover(Rect::new(l, t, r - l, b - t), ink, |x, y| {
            // Sixteen looks at each pixel.
            let mut n = 0;
            for i in 0..16 {
                let (px, py) = (x - 0.375 + (i % 4) as f32 * 0.25, y - 0.375 + (i / 4) as f32 * 0.25);
                let mut inside = false;
                let mut j = at.len() - 1;
                for i in 0..at.len() {
                    let ((x1, y1), (x2, y2)) = (at[i], at[j]);
                    if (y1 > py) != (y2 > py) && px < (x2 - x1) * (py - y1) / (y2 - y1) + x1 {
                        inside = !inside;
                    }
                    j = i;
                }
                n += inside as u32;
            }
            n as f32 / 16.0
        });
    }

    /// Paints `ink` wherever `how_much` says more than 0, asked with each pixel's middle.
    fn cover(&mut self, only: Rect, ink: Ink, how_much: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w, self.h);
        let (l, t) = ((only.x.floor() as i32).max(0), (only.y.floor() as i32).max(0));
        let (r, b) = ((only.right().ceil() as i32).min(w), (only.bottom().ceil() as i32).min(h));
        let px = self.pixels();
        for y in t..b {
            for x in l..r {
                let c = how_much(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
                if c > 0.0 {
                    let p = &mut px[(y * w + x) as usize];
                    *p = lay(*p, ready(ink, c));
                }
            }
        }
    }

    /// One text, and where it ended to the right. Too long, it ends in "…".
    pub fn text(&mut self, font: HFONT, r: Rect, text: &str, ink: Ink, sit: Sit) -> f32 {
        // Windows reads a letter even of a text that has none.
        if text.is_empty() {
            return r.x;
        }
        let size = measure(font, text, if sit == Sit::Lines { Some(r.w) } else { None });
        // A little more than it says: the slope of an italic or the end of an "f" reaches out.
        let (w, h) = (r.w.ceil() as i32, r.h.ceil() as i32);
        let Some(mut mask) = Canvas::new(w, h) else { return r.x };
        let mut t: Vec<u16> = text.encode_utf16().collect();
        let how = match sit {
            Sit::Left => DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            Sit::Middle => DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            Sit::Right => DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            Sit::Lines => DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL,
        };
        // SAFETY: the mask's own pieces; the text's length is passed with it.
        unsafe {
            let before = SelectObject(mask.dc, font);
            SetBkMode(mask.dc, TRANSPARENT as _);
            SetTextColor(mask.dc, 0x00FF_FFFF);
            let mut place = RECT { left: 0, top: 0, right: w, bottom: h };
            DrawTextW(mask.dc, t.as_mut_ptr(), t.len() as i32, &mut place, how | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(mask.dc, before);
        }
        let (left, top) = (r.x.round() as i32, r.y.round() as i32);
        let (cw, ch) = (self.w, self.h);
        let from = mask.pixels();
        let px = self.pixels();
        for y in 0..h.min(ch - top) {
            for x in 0..w.min(cw - left) {
                let c = from[(y * w + x) as usize] >> 8 & 0xFF;
                if c > 0 && left + x >= 0 && top + y >= 0 {
                    let p = &mut px[((top + y) * cw + left + x) as usize];
                    *p = lay(*p, ready(ink, c as f32 / 255.0));
                }
            }
        }
        match sit {
            Sit::Left | Sit::Lines => r.x + size.0.min(r.w),
            Sit::Middle => r.x + (r.w + size.0.min(r.w)) / 2.0,
            Sit::Right => r.right(),
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`, and nobody else has them.
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// How wide and how high a text is; with `within`, when it is broken into lines that wide.
pub fn measure(font: HFONT, text: &str, within: Option<f32>) -> (f32, f32) {
    if text.is_empty() {
        return (0.0, 0.0);
    }
    let mut t: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: a device context for measuring only, given back at once.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let before = SelectObject(dc, font);
        let size = match within {
            Some(w) => {
                let mut r = RECT { left: 0, top: 0, right: w as i32, bottom: 0 };
                DrawTextW(dc, t.as_mut_ptr(), t.len() as i32, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
                (r.right as f32, r.bottom as f32)
            }
            None => {
                let mut s = SIZE { cx: 0, cy: 0 };
                GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut s);
                (s.cx as f32, s.cy as f32)
            }
        };
        SelectObject(dc, before);
        DeleteDC(dc);
        size
    }
}

/// Whether this Windows has a font of that name.
pub fn has_font(name: &str) -> bool {
    unsafe extern "system" fn found(_: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, l: isize) -> i32 {
        *(l as *mut bool) = true;
        0
    }
    let mut yes = false;
    // SAFETY: the name fits its field with a 0 after it; the callback runs before this returns.
    unsafe {
        let mut f: LOGFONTW = std::mem::zeroed();
        f.lfCharSet = DEFAULT_CHARSET as _;
        for (to, c) in f.lfFaceName.iter_mut().take(31).zip(name.encode_utf16()) {
            *to = c;
        }
        let dc = CreateCompatibleDC(null_mut());
        EnumFontFamiliesExW(dc, &f, Some(found), &mut yes as *mut bool as isize, 0);
        DeleteDC(dc);
    }
    yes
}

/// A font of Windows, `px` high. Smoothed in greys: what lies under the text is not known, so its colours cannot be.
pub fn font(name: &str, px: f32, weight: i32) -> HFONT {
    let name = super::wide(name);
    // SAFETY: the name ends with a 0.
    unsafe {
        CreateFontW(
            -(px.round() as i32),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            ANTIALIASED_QUALITY as _,
            DEFAULT_PITCH as _,
            if name.len() > 1 { name.as_ptr() } else { null() },
        )
    }
}

/// A colour as the pixels have it: multiplied by how much it covers.
fn ready(ink: Ink, cover: f32) -> u32 {
    let a = ink.alpha() * cover;
    let c = |shift| ((ink.part(shift) * a).round() as u32) << shift;
    ((a * 255.0).round() as u32) << 24 | c(16) | c(8) | c(0)
}

/// `over` on `under`, both multiplied already.
pub fn lay(under: u32, over: u32) -> u32 {
    let left = 255 - (over >> 24);
    let c = |shift: u32| {
        let u = under >> shift & 0xFF;
        ((over >> shift & 0xFF) + (u * left + 127) / 255).min(255) << shift
    };
    c(24) | c(16) | c(8) | c(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_lie_on_each_other() {
        assert_eq!(Ink(0xFFFF_FFFF).on(Ink(0xFF00_0000)), Ink(0xFFFF_FFFF));
        assert_eq!(Ink(0x00FF_FFFF).on(Ink(0xFF20_2020)), Ink(0xFF20_2020));
        assert_eq!(Ink(0x80FF_FFFF).on(Ink(0xFF00_0000)), Ink(0xFF80_8080));
        assert_eq!(Ink(0xFF10_2030).faded(0.5), Ink(0x8010_2030));
        assert_eq!(lay(0xFF20_2020, ready(Ink(0xFFAA_BBCC), 1.0)), 0xFFAA_BBCC);
        assert_eq!(lay(0xFF20_2020, 0), 0xFF20_2020);
        assert_eq!(lay(0, ready(Ink(0x80FF_FFFF), 1.0)), 0x8080_8080, "on glass it stays half there");
        assert!((Ink(0xFFFF_FFFF).contrast(Ink(0xFF00_0000)) - 21.0).abs() < 0.1);
    }

    #[test]
    fn a_shape_covers_its_inside_and_nothing_else() {
        let mut c = Canvas::new(40, 20).unwrap();
        c.clear(Ink(0));
        c.shape(Rect::new(5.0, 5.0, 30.0, 10.0), 4.0, Ink(0xFFFF_FFFF), None);
        let px = c.pixels();
        assert_eq!(px[10 * 40 + 20], 0xFFFF_FFFF, "the middle");
        assert_eq!(px[5 * 40 + 20], 0xFFFF_FFFF, "its first line is a whole one");
        assert_eq!(px[4 * 40 + 20], 0, "above it");
        assert_eq!(px[10 * 40 + 36], 0, "right of it");
        assert!(px[5 * 40 + 5] >> 24 < 60, "the corner is round");
        let mut c = Canvas::new(40, 20).unwrap();
        c.clear(Ink(0));
        c.shape(Rect::new(5.0, 5.0, 30.0, 10.0), 4.0, Ink(0xFFFF_FFFF), Some(1.0));
        let px = c.pixels();
        assert_eq!((px[5 * 40 + 20], px[10 * 40 + 20]), (0xFFFF_FFFF, 0), "an edge is only an edge");
    }
}
