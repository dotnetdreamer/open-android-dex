//! Phone or tablet: the size a window's app is given — a phone's or a
//! tablet's — More's way to pick one, and each app's window kept as it closed
//! (doc/apps-on-pc.md, "Phone or tablet").
//!
//! An Android app lays itself out for the room it has. Most that have a
//! tablet layout take it from 600 dp on the shorter side (`sw600dp`); others
//! go by their width, at sizes of their own, and some have only the one. A
//! window's display is the window's own size at one dp to the point
//! (link::density), so the window is the device the app thinks it is on: a
//! phone-shaped window is a phone, and a window made big enough is a tablet's
//! size. A wide one a little short of a tablet's height is made one too
//! (link::layout_density). This module knows sizes, not what an app does
//! with them. Nothing on the phone is changed for any of it — not its own
//! screen, not the desktop's — so there is nothing to put back: each display,
//! and its density, goes with its window.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::Manager;

use super::link::DisplaySize;
use super::place::At;

/// The two sizes an app is given in a window: a phone's, or a tablet's from
/// 600 dp on the shorter side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Phone,
    Tablet,
}

/// A current phone's shape and size, in points: a window's first.
pub const PHONE: (f64, f64) = (412.0, 915.0);
/// A current tablet's, on its side: a Galaxy Tab's or a Pixel Tablet's, at its own density.
pub const TABLET: (f64, f64) = (1280.0, 800.0);
/// The smallest picture a kept window comes back at, in points: about the
/// least a window can be made (`WM_GETMINMAXINFO`, `setContentMinSize`).
const LEAST: (f64, f64) = (240.0, 240.0);

/// The size a picture `w`×`h` points big is to an app, at the density it is
/// given (link::layout_density).
pub fn layout_at(w: f64, h: f64) -> Layout {
    let px = |v: f64| v.max(0.0).round() as u32;
    if DisplaySize::for_app(px(w), px(h), 1.0).tablet() {
        Layout::Tablet
    } else {
        Layout::Phone
    }
}

/// `want` (points) as large as it fits on a screen whose free part is `room`
/// points, under a title bar `bar` points tall: no taller with the bar than 90 %
/// of it, no wider than 95 % — and no larger than asked.
pub fn fit(want: (f64, f64), room: (f64, f64), bar: f64) -> (f64, f64) {
    let k = ((room.1 * 0.9 - bar) / want.1).min(room.0 * 0.95 / want.0).clamp(0.0, 1.0);
    (want.0 * k, want.1 * k)
}

/// `want` (points) as large as it fits in the whole of a screen's free part,
/// `room` points, under a bar `bar` points tall — no larger than asked. A size
/// the person left a window at, which fitted there, is given back as it was.
fn fit_within(want: (f64, f64), room: (f64, f64), bar: f64) -> (f64, f64) {
    let k = ((room.1 - bar) / want.1).min(room.0 / want.0).clamp(0.0, 1.0);
    (want.0 * k, want.1 * k)
}

/// Where a picture `cw`×`ch` pixels big goes in an area of `aw`×`ah`, as large
/// as fits with its shape kept: x and y from the top left, width, height.
///
/// In whole pixels, and one for one where it can be: a picture half a pixel
/// off has every line of its text blurred into the next. A display's sides are
/// even and an area's may be odd (a phone's 915 points on a screen of one pixel
/// to the point), so the picture may be a pixel short of it. That pixel is left
/// empty, at the right or the bottom, not stretched over. One that has to be
/// made larger or smaller anyway is stretched over it: a last pixel is no
/// reason for a black line then.
pub fn place(cw: u32, ch: u32, aw: u32, ah: u32) -> (i32, i32, u32, u32) {
    if cw == 0 || ch == 0 {
        return (0, 0, aw, ah);
    }
    if (cw..=cw + 1).contains(&aw) && (ch..=ch + 1).contains(&ah) {
        return (0, 0, cw, ch);
    }
    let scale = (aw as f64 / cw as f64).min(ah as f64 / ch as f64);
    let side = |c: u32, a: u32| {
        let s = ((c as f64 * scale).round() as u32).min(a).max(1);
        if s + 1 == a { a } else { s }
    };
    let (w, h) = (side(cw, aw), side(ch, ah));
    ((aw.saturating_sub(w) / 2) as i32, (ah.saturating_sub(h) / 2) as i32, w, h)
}

// ── a window of the phone's own screen (doc/phone-screen.md) ──
//
// It has the phone's shape, whatever is done with it: pulled at an edge,
// turned with the phone, on a smaller screen. What it is given is only how
// long its longer side is. Where it first stands is place.rs's.

/// The largest picture of `shape` that fits in `room`.
pub fn fit_shape(shape: (u32, u32), room: (f64, f64)) -> (f64, f64) {
    let (sw, sh) = (shape.0.max(1) as f64, shape.1.max(1) as f64);
    let k = (room.0.max(1.0) / sw).min(room.1.max(1.0) / sh);
    (sw * k, sh * k)
}

/// A picture of `shape` with its longer side `long`, or as large as fits in
/// `room` where that is less. So a phone that is turned keeps the size of its
/// picture as far as there is room, and has it back when it is turned back.
pub fn sized(long: f64, shape: (u32, u32), room: (f64, f64)) -> (f64, f64) {
    fit_shape(shape, (room.0.min(long), room.1.min(long)))
}

/// What the phone's picture of its screen, `shape`, has of that screen where
/// there is room for `w`×`h` pixels: reckoned as the phone does it
/// (openandroiddex-wmd's ScreenSize), for a window to be exactly as large. An
/// encoder wants both sides even, and a shape seldom has two that suit it: one
/// side of what is shown may be a pixel less than the picture's, and odd. It
/// may be one more than the room, which was rounded to whole pixels itself.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn shown_by_phone((sw, sh): (u32, u32), (w, h): (u32, u32)) -> (u32, u32) {
    let (sw, sh) = (sw.max(1) as u64, sh.max(1) as u64);
    let (most_w, most_h) = (sw.min(w as u64 + 1), sh.min(h as u64 + 1));
    let mut w = most_w & !1;
    while w > 2 {
        let below = (sh * w / sw) & !1;
        for h in [below + 2, below] {
            if h < 2 || h > most_h {
                continue;
            }
            // Android fits the screen into the picture and leaves the rest
            // black: a line of it at most, behind the screen, or the size is not taken.
            let (across, down) = (w * sh, h * sw);
            let (sees_w, sees_h) = if across < down { (w, across / sw) } else { (down / sh, h) };
            if w - sees_w <= 1 && h - sees_h <= 1 {
                return (sees_w as u32, sees_h as u32);
            }
        }
        w -= 2;
    }
    (2, 2)
}

/// `at` moved as little as it takes to lie in `room`; one that is larger than
/// that begins at its top left.
pub fn within(at: At, room: At) -> At {
    At {
        x: at.x.min(room.x + room.w - at.w).max(room.x),
        y: at.y.min(room.y + room.h - at.h).max(room.y),
        ..at
    }
}

/// Whether two shapes are the same but for the rounding to whole pixels.
pub fn same_shape(a: (u32, u32), b: (u32, u32)) -> bool {
    let (aw, ah, bw, bh) = (a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
    // How far off b's shorter side is from what a's shape would make it.
    let off = if bw >= bh { (bw * ah / aw.max(1.0) - bh).abs() } else { (bh * aw / ah.max(1.0) - bw).abs() };
    off <= 2.0
}

/// Whether a picture `cw`×`ch` big can be one of a screen of that `shape`. An
/// encoder that takes the phone's picture only smaller wants each side a
/// multiple of up to 16, cut for itself, and the picture made to fit: its own
/// shape is the screen's only nearly then, and [`same_shape`] says no to most.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn shows(shape: (u32, u32), (cw, ch): (u32, u32)) -> bool {
    /// What the encoder cuts off a side, and what is lost in rounding it twice.
    const CUT: f64 = 16.0 + 2.0;
    // As much smaller than the screen as its width allows, and as its height does.
    let smaller = |cut: u32, side: u32| {
        let (cut, side) = (cut as f64, side.max(1) as f64);
        ((cut - 1.0) / side, (cut + CUT) / side)
    };
    let (w, h) = (smaller(cw, shape.0), smaller(ch, shape.1));
    w.0.max(h.0) <= w.1.min(h.1)
}

/// Where a `picture` of the phone's screen, which has that `shape`, goes in an
/// area of `aw`×`ah` ([`place`]). One the encoder took only smaller has the
/// screen's own shape again there, rather than a black line beside it.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn place_screen(shape: (u32, u32), picture: (u32, u32), aw: u32, ah: u32) -> (i32, i32, u32, u32) {
    let placed = place(picture.0, picture.1, aw, ah);
    if (placed.2, placed.3) == picture || !shows(shape, picture) {
        placed
    } else {
        place(shape.0, shape.1, aw, ah)
    }
}

/// What a window does to give its app a size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Plan {
    /// Its picture this many points big, where the window is.
    Size(f64, f64),
    /// Maximised: a tablet's shape fitted to this screen is a phone's size.
    Maximize,
    /// No window on this screen is a tablet's size. Full screen is, or not.
    NoRoom { full_screen: bool },
}

/// How a window gives its app `layout`'s size on a screen `screen` points big
/// whose free part (less the taskbar or the Dock) is `room`, under a bar `bar`
/// points tall.
pub fn plan(layout: Layout, room: (f64, f64), screen: (f64, f64), bar: f64) -> Plan {
    let want = match layout {
        Layout::Phone => PHONE,
        Layout::Tablet => TABLET,
    };
    let (w, h) = fit(want, room, bar);
    if layout == Layout::Phone || layout_at(w, h) == Layout::Tablet {
        Plan::Size(w, h)
    } else if layout_at(room.0, room.1 - bar) == Layout::Tablet {
        Plan::Maximize
    } else {
        Plan::NoRoom { full_screen: layout_at(screen.0, screen.1) == Layout::Tablet }
    }
}

/// A window as it closed, kept for its app: the next opens the same way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    /// Its picture, in points: as it was before it was maximised or made full screen.
    pub w: f64,
    pub h: f64,
    /// It was maximised.
    #[serde(default)]
    pub max: bool,
}

/// How a window opens on a screen whose free part is `room` points, under a
/// bar `bar` points tall: its picture in points, and whether it is maximised.
/// As `kept` closed, where that fits on this screen, else as large as fits; a
/// phone's shape, fitted as a new window is, the first time. One that was a
/// tablet's size and would be a phone's here is maximised instead, where that
/// makes it a tablet's; where it does not, it opens as large as fits.
pub fn opening(kept: Option<Shape>, room: (f64, f64), bar: f64) -> (f64, f64, bool) {
    let Some(k) = kept.filter(|k| k.w.is_finite() && k.h.is_finite()) else {
        let (w, h) = fit(PHONE, room, bar);
        return (w, h, false);
    };
    let (w, h) = fit_within((k.w.max(LEAST.0), k.h.max(LEAST.1)), room, bar);
    let shrunk = layout_at(k.w, k.h) == Layout::Tablet && layout_at(w, h) == Layout::Phone;
    let max = k.max || (shrunk && layout_at(room.0, room.1 - bar) == Layout::Tablet);
    (w, h, max)
}

fn store_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("app-windows.json"))
}

/// Every app's window as it last closed, by package. A file that cannot be
/// read is none: windows open as phones until one closes and writes it again.
fn load(app: &tauri::AppHandle) -> HashMap<String, Shape> {
    store_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// How `pkg`'s window last closed, if one has.
pub fn kept(app: &tauri::AppHandle, pkg: &str) -> Option<Shape> {
    load(app).remove(pkg)
}

/// `pkg`'s window closed as `shape`: its next opens the same way. Written to
/// a file beside the last and moved over it, so a write cut short leaves the
/// last one whole.
pub fn keep(app: &tauri::AppHandle, pkg: &str, shape: Shape) {
    static SAVING: Mutex<()> = Mutex::new(());
    let _one = SAVING.lock().unwrap();
    let shape = Shape { w: shape.w.round(), h: shape.h.round(), max: shape.max };
    let mut all = load(app);
    if all.get(pkg) == Some(&shape) {
        return;
    }
    all.insert(pkg.to_string(), shape);
    let Some(path) = store_path(app) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(&all) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Windows 11 screen of `w`×`h` pixels at `scale`, in points: the whole
    /// of it, and the work area above its 48-point taskbar. The bar is 32.
    fn screen_at(w: f64, h: f64, scale: f64) -> (f64, f64) {
        (w / scale, h / scale)
    }
    fn work_at(w: f64, h: f64, scale: f64) -> (f64, f64) {
        (w / scale, h / scale - 48.0)
    }
    /// 1080p, the commonest, at `scale`.
    fn work(scale: f64) -> (f64, f64) {
        work_at(1920.0, 1080.0, scale)
    }
    fn screen(scale: f64) -> (f64, f64) {
        screen_at(1920.0, 1080.0, scale)
    }
    const BAR: f64 = 32.0;

    #[test]
    fn a_window_is_the_device_its_app_thinks_it_is_on() {
        assert_eq!(layout_at(412.0, 915.0), Layout::Phone);
        assert_eq!(layout_at(1280.0, 800.0), Layout::Tablet);
        // Snapped to a half at 100 %: a tablet stood up.
        assert_eq!(layout_at(960.0, 1000.0), Layout::Tablet);
        // A quarter at 100 %: a phone on its side.
        assert_eq!(layout_at(960.0, 484.0), Layout::Phone);
        // Maximised at 175 %: short of 600 points, a tablet by the lean.
        assert_eq!(layout_at(1097.0, 537.0), Layout::Tablet);
    }

    #[test]
    fn a_picture_goes_one_for_one_where_it_can() {
        assert_eq!(place(412, 892, 412, 892), (0, 0, 412, 892));
        // A side of the area odd, or both: the display is a pixel short of it, and is not stretched.
        assert_eq!(place(412, 914, 412, 915), (0, 0, 412, 914));
        assert_eq!(place(1170, 996, 1171, 996), (0, 0, 1170, 996));
        assert_eq!(place(1110, 914, 1111, 915), (0, 0, 1110, 914));
        // Drawn smaller than the window, for an encoder that takes no more: over all of it.
        assert_eq!(place(1920, 1050, 2560, 1400), (0, 0, 2560, 1400));
    }

    #[test]
    fn a_picture_of_another_shape_is_letterboxed() {
        // the window made wider, the phone not there yet: bars at the sides
        assert_eq!(place(400, 800, 800, 800), (200, 0, 400, 800));
        // taller: bars above and below
        assert_eq!(place(800, 400, 800, 800), (0, 200, 800, 400));
        // an odd one is whole pixels all the same
        assert_eq!(place(400, 800, 405, 800), (2, 0, 400, 800));
        // no picture yet, and no room
        assert_eq!(place(0, 0, 300, 200), (0, 0, 300, 200));
        assert_eq!(place(400, 800, 0, 0), (0, 0, 1, 1));
    }

    #[test]
    fn a_turned_phone_keeps_its_size_where_there_is_room_and_has_it_back() {
        let room = (1920.0, 1008.0);
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        assert!(near(sized(900.0, (1080, 2400), room), (405.0, 900.0)));
        assert!(near(sized(900.0, (2400, 1080), room), (900.0, 405.0)));
        // Lying down it was pulled wider than the screen is high: standing up it is as high as that is…
        assert!(near(sized(1600.0, (2400, 1080), room), (1600.0, 720.0)));
        assert!(near(sized(1600.0, (1080, 2400), room), (453.6, 1008.0)));
        // …and lying down again it is as wide as before, since the size kept is the one it was given.
        assert!(near(sized(1600.0, (2400, 1080), room), (1600.0, 720.0)));
    }

    #[test]
    fn the_phones_picture_has_as_much_of_its_screen_as_the_phone_says() {
        let phone = (720, 1612);
        // Its own pixels, where there is room for all of them, and never more.
        assert_eq!(shown_by_phone(phone, phone), phone);
        assert_eq!(shown_by_phone(phone, (1512, 1700)), phone);
        // 392×878 is the picture, the last line of it black: the phone's screen is 877 of it.
        assert_eq!(shown_by_phone(phone, (392, 878)), (392, 877));
        assert_eq!(shown_by_phone(phone, (392, 877)), (392, 877), "asked for what it said, it says the same");
        // On its side it is the other way about.
        assert_eq!(shown_by_phone((1612, 720), (878, 392)), (877, 392));
        // No room to speak of is no reason to divide by nothing.
        assert_eq!(shown_by_phone(phone, (0, 0)), (2, 2));
    }

    /// The pictures encoders make of phones' screens that are taken only smaller:
    /// each side cut to a multiple of the encoder's own, 2 to 16.
    fn cut_by_encoders() -> impl Iterator<Item = ((u32, u32), (u32, u32))> {
        let phones = [(1080, 2340), (1080, 2400), (1080, 2408), (1200, 2670), (1220, 2712), (1440, 3120), (720, 1600), (720, 1612), (1200, 1920)];
        phones.into_iter().flat_map(|(w, h)| [(w, h), (h, w)]).flat_map(|shape: (u32, u32)| {
            [2u32, 8, 16].into_iter().flat_map(move |by| {
                (280..=1080).step_by(7).filter_map(move |short| {
                    let k = short as f64 / shape.0.min(shape.1) as f64;
                    let cut = |side: u32| ((side as f64 * k).round() as u32) / by * by;
                    (k <= 1.0).then(|| (shape, (cut(shape.0), cut(shape.1))))
                })
            })
        })
    }

    #[test]
    fn a_picture_an_encoder_has_cut_is_the_phones_screen_and_not_a_turned_one() {
        let mut other_shape = 0;
        for (shape, cut) in cut_by_encoders() {
            assert!(shows(shape, cut), "{cut:?} is {shape:?}'s");
            assert!(!shows((shape.1, shape.0), cut), "{cut:?} is not {shape:?}'s turned");
            other_shape += !same_shape(shape, cut) as u32;
        }
        // Which is no more than the shape alone could say of them.
        assert!(other_shape > 1000, "{other_shape}");
        // Another screen's picture is not this one's, however large it is shown.
        assert!(!shows((1080, 2400), (832, 832)));
        assert!(!shows((1080, 2400), (374, 780)));
        // The phone's own size, and a size of the window's own, a line of it black.
        assert!(shows((720, 1612), (720, 1612)) && shows((720, 1612), (392, 878)));
    }

    #[test]
    fn a_picture_an_encoder_has_cut_leaves_no_black_beside_it() {
        for (shape, cut) in cut_by_encoders() {
            // The window has the screen's shape, whatever the encoder made of it.
            let short = 400.0 / shape.0.min(shape.1) as f64;
            let (w, h) = ((shape.0 as f64 * short).round() as u32, (shape.1 as f64 * short).round() as u32);
            let (x, y, pw, ph) = place_screen(shape, cut, w, h);
            if (pw, ph) != cut {
                assert_eq!((x, y, pw, ph), (0, 0, w, h), "{cut:?} of {shape:?}");
            }
        }
        // One that fits as it is keeps its pixels, and a turned one its shape.
        assert_eq!(place_screen((720, 1612), (392, 877), 392, 877), (0, 0, 392, 877));
        assert_eq!(place_screen((1612, 720), (392, 877), 877, 392), place(392, 877, 877, 392));
    }

    #[test]
    fn a_window_is_moved_onto_the_screen_no_further_than_it_takes() {
        let room = At { x: 1920, y: 0, w: 1920, h: 1040 };
        let at = |x, y| At { x, y, w: 900, h: 437 };
        assert_eq!(within(at(2000, 100), room), at(2000, 100));
        assert_eq!(within(at(3500, 900), room), at(2940, 603));
        assert_eq!(within(at(1500, -50), room), at(1920, 0));
        // Larger than the screen: its beginning is on it.
        assert_eq!(within(At { x: 5000, y: 0, w: 3000, h: 500 }, room).x, 1920);
    }

    #[test]
    fn a_shape_is_the_same_but_for_whole_pixels() {
        assert!(same_shape((1080, 2400), (374, 832)));
        assert!(same_shape((1080, 2400), (374, 830)));
        assert!(!same_shape((1080, 2400), (832, 374)));
        assert!(!same_shape((1080, 2400), (374, 800)));
        assert!(same_shape((2400, 1080), (900, 405)));
    }

    #[test]
    fn a_phone_is_fitted_as_it_always_was() {
        // 1440p at 100 %: room for a phone as it is.
        assert_eq!(fit(PHONE, work_at(2560.0, 1440.0, 1.0), BAR), PHONE);
        // 1080p: 90 % of the work area less the bar, a phone's shape.
        for scale in [1.0, 1.5] {
            let (w, h) = fit(PHONE, work(scale), BAR);
            assert!((h - (work(scale).1 * 0.9 - BAR)).abs() < 1e-9);
            assert!((w / h - PHONE.0 / PHONE.1).abs() < 1e-9);
            assert_eq!(plan(Layout::Phone, work(scale), screen(scale), BAR), Plan::Size(w, h));
        }
    }

    #[test]
    fn a_tablet_is_a_tablets_shape_where_it_fits_and_maximised_where_not() {
        // 100 % and 125 %: the shape fits as a tablet.
        assert_eq!(plan(Layout::Tablet, work(1.0), screen(1.0), BAR), Plan::Size(1280.0, 800.0));
        assert!(matches!(plan(Layout::Tablet, work(1.25), screen(1.25), BAR), Plan::Size(_, h) if h >= 600.0));
        // 150 %: 573 points tall, a tablet by the lean, still a window.
        assert!(matches!(plan(Layout::Tablet, work(1.5), screen(1.5), BAR), Plan::Size(_, h) if h < 600.0));
        // 175 %: fitted, a phone on its side; maximised, a tablet.
        assert_eq!(plan(Layout::Tablet, work(1.75), screen(1.75), BAR), Plan::Maximize);
        // 200 %: no window is; full screen, 540 points tall, is.
        assert_eq!(plan(Layout::Tablet, work(2.0), screen(2.0), BAR), Plan::NoRoom { full_screen: true });
        // 250 %: not even full screen.
        assert_eq!(plan(Layout::Tablet, work(2.5), screen(2.5), BAR), Plan::NoRoom { full_screen: false });
    }

    #[test]
    fn a_window_opens_as_it_closed() {
        // The first time: a phone.
        assert_eq!(opening(None, work_at(2560.0, 1440.0, 1.0), BAR), (412.0, 915.0, false));
        // As it closed, where it fits.
        let tab = Shape { w: 1280.0, h: 800.0, max: false };
        assert_eq!(opening(Some(tab), work(1.0), BAR), (1280.0, 800.0, false));
        assert_eq!(opening(Some(Shape { max: true, ..tab }), work(1.0), BAR), (1280.0, 800.0, true));
        // Snapped to half the screen, as tall as it: back as it was, not shrunk
        // to the 90 % a new window is fitted to.
        let half = Shape { w: 960.0, h: 1000.0, max: false };
        assert_eq!(opening(Some(half), work(1.0), BAR), (960.0, 1000.0, false));
        // A tablet on a smaller screen, as large as fits: at 175 % as tall as
        // the screen, a tablet's size still by the lean, not maximised.
        let (w, h, max) = opening(Some(tab), work(1.75), BAR);
        assert!((h - (work(1.75).1 - BAR)).abs() < 1e-9);
        assert_eq!((layout_at(w, h), max), (Layout::Tablet, false));
        // A tablet stood up, which as large as fits there is a phone's size:
        // maximised, where that is a tablet's.
        let (w, h, max) = opening(Some(Shape { w: 800.0, h: 1100.0, max: false }), work(1.75), BAR);
        assert_eq!((layout_at(w, h), max), (Layout::Phone, true));
        // At 200 % only full screen is a tablet's size: as large as fits, a phone's.
        let (w, h, max) = opening(Some(tab), work(2.0), BAR);
        assert_eq!((layout_at(w, h), max), (Layout::Phone, false));
        // A phone made smaller stays a phone, never maximised.
        assert!(!opening(Some(Shape { w: 360.0, h: 700.0, max: false }), work(1.75), BAR).2);
        // Nonsense in the file is no smaller than a window can be.
        let (w, h, _) = opening(Some(Shape { w: 1.0, h: -5.0, max: false }), work(1.0), BAR);
        assert_eq!((w, h), LEAST);
    }

    #[test]
    fn a_kept_window_reads_back_without_what_it_did_not_say() {
        let read: HashMap<String, Shape> = serde_json::from_str(r#"{"com.whatsapp": {"w": 900, "h": 640}}"#).unwrap();
        assert_eq!(read["com.whatsapp"], Shape { w: 900.0, h: 640.0, max: false });
    }
}
