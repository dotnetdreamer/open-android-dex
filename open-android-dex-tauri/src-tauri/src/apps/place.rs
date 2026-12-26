//! Where the window of a phone's own screen stands on this computer's
//! (doc/phone-screen.md). It needs nothing of the app, because the icon's
//! program is built with this same file (openandroiddex-tray): when it has to
//! open scrcpy's window instead of ours, that one stands where ours would.

use std::fmt;

/// A part of the computer's screen, in the numbers windows are placed with
/// there: pixels in Windows, points on a Mac, counted from the top left corner
/// of its first screen. The Mac's half hands it over as it is
/// (openandroiddex-tray/mac/oadx.h).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct At {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl At {
    /// "x,y,w,h", as the two programs tell each other a place.
    pub fn parse(text: &str) -> Option<At> {
        let n = text.trim().split(',').map(|n| n.trim().parse::<i32>().ok()).collect::<Option<Vec<i32>>>()?;
        match n[..] {
            [x, y, w, h] if w > 0 && h > 0 => Some(At { x, y, w, h }),
            _ => None,
        }
    }
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{},{}", self.x, self.y, self.w, self.h)
    }
}

/// Of the computer's screen, how much a window may take of its height and its width.
const MOST: f32 = 0.8;

/// Where the picture of a phone of that `shape` goes in `room`, which is all of
/// the computer's screen but its taskbar or menus: in the middle, and those of
/// other phones beside it, right and left in turn (`slot` 0 is the middle).
/// Where there is no room beside it they lie on each other, each a step further
/// down. `bar` is how high the window's title bar is: it is above the picture
/// and not in its place.
pub fn place_for(room: At, (wide, high): (u32, u32), slot: u32, bar: i32) -> At {
    let shape = wide.max(1) as f32 / high.max(1) as f32;
    let h = (room.h as f32 * MOST).min(room.w as f32 * MOST / shape);
    let (w, h) = ((h * shape) as i32, h as i32);
    let (x, y) = (room.x + (room.w - w) / 2, room.y + (room.h - h + bar) / 2);
    let n = slot.div_ceil(2) as i32 * if slot % 2 == 1 { 1 } else { -1 };
    let beside = x + n * (w + 24);
    if beside >= room.x && beside + w <= room.x + room.w {
        return At { x: beside, y, w, h };
    }
    let step = 36 * (slot as i32 % 4);
    At { x: x + step, y: y + step, w, h }
}

#[cfg(test)]
mod place_tests {
    use super::*;

    const SCREEN: At = At { x: 0, y: 0, w: 1920, h: 1032 };
    const BAR: i32 = 32;

    #[test]
    fn the_windows_stand_side_by_side() {
        let at = |slot| place_for(SCREEN, (1080, 2408), slot, BAR);
        let first = at(0);
        assert_eq!((first.h, first.w), (825, 370), "as high as four fifths of the screen, and of the phone's shape");
        assert!((first.x + first.w / 2 - 960).abs() <= 1, "in the middle");
        let all: Vec<At> = (0..3).map(at).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= 0 && a.y >= BAR && a.x + a.w <= SCREEN.w && a.y + a.h <= SCREEN.h, "{a:?} is on the screen");
            assert!(all[i + 1..].iter().all(|b| a.x + a.w <= b.x || b.x + b.w <= a.x), "{a:?} and another one");
        }
        // There is no more room beside these: the next one lies on the first, a step down.
        assert_eq!((at(3).x - first.x, at(3).y - first.y), (108, 108));
        // Held sideways it is as wide as four fifths; a second one has no room beside it.
        let (one, two) = (place_for(SCREEN, (2408, 1080), 0, BAR), place_for(SCREEN, (2408, 1080), 1, BAR));
        assert_eq!((one.w, two.x - one.x, two.y - one.y), (1536, 36, 36));
        // Not the first screen of the computer: its numbers do not begin at 0.
        let other = place_for(At { x: -1280, y: 200, w: 1280, h: 680 }, (720, 1600), 0, BAR);
        assert!(other.x >= -1280 && other.x + other.w <= 0 && other.y >= 200 + BAR && other.y + other.h <= 880, "{other:?}");
    }

    #[test]
    fn a_place_as_it_is_told() {
        let at = At { x: -1280, y: 40, w: 370, h: 825 };
        assert_eq!(at.to_string(), "-1280,40,370,825");
        assert_eq!(At::parse(&at.to_string()), Some(at));
        assert_eq!(At::parse(" 1, 2, 3, 4\n"), Some(At { x: 1, y: 2, w: 3, h: 4 }));
        for wrong in ["", "1,2,3", "1,2,3,4,5", "1,2,0,4", "1,2,3,-4", "a,b,c,d"] {
            assert_eq!(At::parse(wrong), None, "{wrong}");
        }
    }
}
