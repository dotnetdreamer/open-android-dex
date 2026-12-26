//! How the panel looks on this Windows, right now: dark or light, the colour
//! the person chose for Windows, high contrast, the size of its screen.
//!
//! The colours are Windows 11's own (the "Fill", "Stroke" and "Text" colours
//! of its design), so the panel looks like the ones beside it by the clock. Read
//! each time it opens and forgotten when it closes: nothing is kept for it.

use windows_sys::Win32::Graphics::Gdi::{DeleteObject, GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, HFONT};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::canvas::{font, has_font, Ink};
use super::reg;

/// The colours, by what they are for.
#[derive(Clone, Copy, Debug)]
pub struct Inks {
    /// Under everything, where Windows does not blur what is behind.
    pub ground: Ink,
    pub card: Ink,
    pub card_over: Ink,
    pub card_down: Ink,
    pub card_edge: Ink,
    pub line: Ink,
    pub text: Ink,
    /// What stands beside the text and matters less. Readable all the same.
    pub quiet: Ink,
    pub accent: Ink,
    pub accent_over: Ink,
    pub accent_down: Ink,
    pub on_accent: Ink,
    /// A button that is not the first thing to do.
    pub button: Ink,
    pub button_over: Ink,
    pub button_down: Ink,
    pub button_edge: Ink,
    pub good: Ink,
    pub low: Ink,
    pub bad: Ink,
    /// The part of a bar that is not filled yet.
    pub track: Ink,
    pub focus: Ink,
}

const DARK: Inks = Inks {
    ground: Ink(0xFF2C_2C2C),
    card: Ink(0x0DFF_FFFF),
    card_over: Ink(0x15FF_FFFF),
    card_down: Ink(0x08FF_FFFF),
    card_edge: Ink(0x1900_0000),
    line: Ink(0x15FF_FFFF),
    text: Ink(0xFFFF_FFFF),
    quiet: Ink(0xC5FF_FFFF),
    accent: Ink(0xFF60_CDFF),
    accent_over: Ink(0xE660_CDFF),
    accent_down: Ink(0xD960_CDFF),
    on_accent: Ink(0xFF00_0000),
    button: Ink(0x0FFF_FFFF),
    button_over: Ink(0x15FF_FFFF),
    button_down: Ink(0x08FF_FFFF),
    button_edge: Ink(0x12FF_FFFF),
    good: Ink(0xFF6C_CB5F),
    low: Ink(0xFFFC_E100),
    bad: Ink(0xFFFF_99A4),
    track: Ink(0x33FF_FFFF),
    focus: Ink(0xFFFF_FFFF),
};

const LIGHT: Inks = Inks {
    ground: Ink(0xFFF9_F9F9),
    card: Ink(0xB3FF_FFFF),
    card_over: Ink(0x80F6_F6F6),
    card_down: Ink(0x4DF0_F0F0),
    card_edge: Ink(0x0F00_0000),
    line: Ink(0x1400_0000),
    text: Ink(0xE400_0000),
    quiet: Ink(0x9E00_0000),
    accent: Ink(0xFF00_5FB8),
    accent_over: Ink(0xE600_5FB8),
    accent_down: Ink(0xD900_5FB8),
    on_accent: Ink(0xFFFF_FFFF),
    button: Ink(0xB3FF_FFFF),
    button_over: Ink(0x80F9_F9F9),
    button_down: Ink(0x4DF9_F9F9),
    button_edge: Ink(0x2400_0000),
    good: Ink(0xFF0F_7B0F),
    low: Ink(0xFF9D_5D00),
    bad: Ink(0xFFC4_2B1C),
    track: Ink(0x3300_0000),
    focus: Ink(0xE400_0000),
};

pub struct Fonts {
    /// What a card is called.
    pub name: HFONT,
    pub body: HFONT,
    pub small: HFONT,
    /// Windows' own signs.
    pub signs: HFONT,
    pub small_signs: HFONT,
}

pub struct Look {
    pub dark: bool,
    pub inks: Inks,
    pub fonts: Fonts,
    /// Pixels for each of the design's: 1.5 on a screen set to 150 %.
    pub scale: f32,
    /// No blurred background, whatever this Windows can: the person wants none, or chose their own colours.
    pub solid: bool,
    pub still: bool,
}

impl Look {
    pub fn now(dpi: u32) -> Look {
        let dark = is_dark();
        let own = own_colours();
        let inks = own.unwrap_or_else(|| with_accent(if dark { DARK } else { LIGHT }, dark));
        Look { dark, inks, fonts: Fonts::new(dpi as f32 / 96.0), scale: dpi as f32 / 96.0, solid: own.is_some() || !see_through(), still: !animated() }
    }

    /// Only for the tests' pictures: this one, whatever the computer is set to.
    #[cfg(test)]
    pub fn of(dark: bool, dpi: u32) -> Look {
        let scale = dpi as f32 / 96.0;
        Look { dark, inks: if dark { DARK } else { LIGHT }, fonts: Fonts::new(scale), scale, solid: true, still: true }
    }
}

impl Fonts {
    fn new(scale: f32) -> Fonts {
        // Windows 11's, else Windows 10's.
        let new = has_font("Segoe UI Variable Text");
        let (body, name, small) = if new {
            ("Segoe UI Variable Text", "Segoe UI Variable Text Semibold", "Segoe UI Variable Small")
        } else {
            ("Segoe UI", "Segoe UI Semibold", "Segoe UI")
        };
        let signs = if has_font("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
        Fonts {
            name: font(name, 14.0 * scale, 600),
            body: font(body, 14.0 * scale, 400),
            small: font(small, 12.0 * scale, 400),
            signs: font(signs, 16.0 * scale, 400),
            small_signs: font(signs, 12.0 * scale, 400),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in [self.name, self.body, self.small, self.signs, self.small_signs] {
            // SAFETY: made in `new`, and in no device context any more.
            unsafe { DeleteObject(f) };
        }
    }
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// The taskbar's colour, which the panel goes with, and not that of the programs.
pub fn is_dark() -> bool {
    reg::number(PERSONALIZE, "SystemUsesLightTheme") == Some(0)
}

fn see_through() -> bool {
    reg::number(PERSONALIZE, "EnableTransparency") != Some(0)
}

fn animated() -> bool {
    let mut on = 1i32;
    // SAFETY: the setting is one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as *mut _, 0) };
    on != 0
}

/// With the colour the person chose for Windows. Windows keeps eight shades of
/// it; its own buttons take the second lighter one in the dark, the first
/// darker one in the light.
fn with_accent(mut i: Inks, dark: bool) -> Inks {
    let shades = reg::bytes(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentPalette").unwrap_or_default();
    // Lightest first: 3, 2 and 1 lighter, the colour, 1, 2 and 3 darker.
    let at = if dark { 1 } else { 4 } * 4;
    if let Some([r, g, b, _]) = shades.get(at..at + 4) {
        let c = (*r as u32) << 16 | (*g as u32) << 8 | *b as u32;
        i.accent = Ink(0xFF00_0000 | c);
        i.accent_over = Ink(0xE600_0000 | c);
        i.accent_down = Ink(0xD900_0000 | c);
        // Black or white on it, whichever can be read: people choose yellow too.
        let (black, white) = (Ink(0xFF00_0000), Ink(0xFFFF_FFFF));
        i.on_accent = if black.contrast(i.accent) > white.contrast(i.accent) { black } else { white };
    }
    i
}

/// A contrast theme's colours, when one is on: then they are the only ones.
fn own_colours() -> Option<Inks> {
    // SAFETY: the structure says its size.
    unsafe {
        let mut h: HIGHCONTRASTW = std::mem::zeroed();
        h.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        if SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, &mut h as *mut _ as *mut _, 0) == 0 || h.dwFlags & HCF_HIGHCONTRASTON == 0 {
            return None;
        }
        // 0x00BBGGRR, turned around.
        let c = |n| {
            let v = GetSysColor(n);
            Ink(0xFF00_0000 | (v & 0xFF) << 16 | v & 0xFF00 | v >> 16 & 0xFF)
        };
        let (ground, text, mark, on) = (c(COLOR_WINDOW), c(COLOR_WINDOWTEXT), c(COLOR_HIGHLIGHT), c(COLOR_HIGHLIGHTTEXT));
        Some(Inks {
            ground,
            card: ground,
            card_over: ground,
            card_down: ground,
            card_edge: text,
            line: text,
            text,
            quiet: text,
            accent: mark,
            accent_over: mark,
            accent_down: mark,
            on_accent: on,
            button: ground,
            button_over: ground,
            button_down: ground,
            button_edge: text,
            good: text,
            low: text,
            bad: c(COLOR_HOTLIGHT),
            track: ground,
            focus: text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_can_be_read() {
        for (name, i) in [("dark", DARK), ("light", LIGHT)] {
            for (card, on) in [("card", i.card), ("under the mouse", i.card_over), ("pressed", i.card_down), ("no card", Ink(0))] {
                let under = on.on(i.ground);
                for (what, ink) in [("text", i.text), ("quiet", i.quiet), ("good", i.good), ("low", i.low), ("bad", i.bad)] {
                    let c = ink.on(under).contrast(under);
                    assert!(c >= 4.5, "{name}, {card}: {what} has {c:.1}");
                }
            }
            for a in [i.accent, i.accent_over, i.accent_down] {
                let under = a.on(i.card.on(i.ground));
                let c = i.on_accent.on(under).contrast(under);
                assert!(c >= 4.5, "{name}: text on the button has {c:.1}");
            }
        }
    }
}
