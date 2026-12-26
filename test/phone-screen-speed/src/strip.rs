//! The strip of page.html in a picture of a window: where it is, and which number it says. It is found by its two ends,
//! magenta and cyan, so nothing has to be known of the window's bar, its edges or its scale.

/// A part of a picture: four bytes for each pixel, blue first.
pub struct Part {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Part {
    /// How bright a pixel is, 0 to 255.
    pub fn grey(&self, x: usize, y: usize) -> u32 {
        let i = (y.min(self.h - 1) * self.w + x.min(self.w - 1)) * 4;
        (self.px[i] as u32 * 29 + self.px[i + 1] as u32 * 150 + self.px[i + 2] as u32 * 77) >> 8
    }
}

/// Magenta, 20 bits, cyan.
const CELLS: usize = 22;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub left: usize,
    pub top: usize,
    pub wide: usize,
    pub high: usize,
}

fn end(p: &Part, x: usize, y: usize) -> Option<bool> {
    let i = (y.min(p.h - 1) * p.w + x.min(p.w - 1)) * 4;
    let (b, g, r) = (p.px[i], p.px[i + 1], p.px[i + 2]);
    match (r > 170, g > 170, b > 170) {
        (true, false, true) if g < 90 => Some(true),
        (false, true, true) if r < 90 => Some(false),
        _ => None,
    }
}

impl Strip {
    pub fn find(p: &Part) -> Option<Strip> {
        // The first row, looked at every third, in which one end stands left of the other.
        for y in (0..p.h).step_by(3) {
            let Some(m) = (0..p.w).step_by(3).find(|x| end(p, *x, y) == Some(true)) else { continue };
            let Some(c) = (m..p.w).step_by(3).rev().find(|x| end(p, *x, y) == Some(false)) else { continue };
            let left = (0..=m).rev().take_while(|x| end(p, *x, y) == Some(true)).last()?;
            let right = (c..p.w).take_while(|x| end(p, *x, y) == Some(false)).last()? + 1;
            let top = (0..=y).rev().take_while(|y| end(p, m, *y) == Some(true)).last()?;
            let high = (y..p.h).take_while(|y| end(p, m, *y) == Some(true)).last()? + 1 - top;
            if right - left < CELLS * 4 || high < 4 {
                continue;
            }
            return Some(Strip { left, top, wide: right - left, high });
        }
        None
    }

    /// The number it says, if both its ends are where they were and its four bits to check by agree: after the phone was turned
    /// something else stands there, and four bits agree by chance now and then. `dx`, `dy`: where the part that was read begins.
    pub fn number(&self, p: &Part, dx: usize, dy: usize) -> Option<u16> {
        let y = self.top + self.high / 2 - dy;
        let x = |cell: usize| self.left + (self.wide * (2 * cell + 1)) / (2 * CELLS) - dx;
        if end(p, x(0), y) != Some(true) || end(p, x(CELLS - 1), y) != Some(false) {
            return None;
        }
        let all = (1..CELLS - 1).fold(0u32, |all, i| all << 1 | (p.grey(x(i), y) > 127) as u32);
        let v = all >> 4;
        ((v ^ v >> 4 ^ v >> 8 ^ v >> 12) & 15 == all & 15).then_some(v as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window's picture with the strip at that place, drawn as page.html draws it.
    fn drawn(number: u32, left: usize, top: usize, cell: usize) -> Part {
        let (w, h) = (left + cell * CELLS + 9, top + 40);
        let mut p = Part { w, h, px: vec![200; w * h * 4] };
        let all = number << 4 | (number ^ number >> 4 ^ number >> 8 ^ number >> 12) & 15;
        for (x, y) in (0..cell * CELLS).flat_map(|x| (0..12).map(move |y| (x, y))) {
            let bgr = match x / cell {
                0 => [255, 0, 255],
                21 => [255, 255, 0],
                i => [if all >> (20 - i) & 1 == 1 { 255 } else { 0 }; 3],
            };
            let at = ((top + y) * w + left + x) * 4;
            p.px[at..at + 3].copy_from_slice(&bgr);
        }
        p
    }

    #[test]
    fn a_picture_says_its_number_wherever_the_strip_is() {
        for (number, left, top, cell) in [(1, 0, 0, 5), (0x5a5a, 37, 31, 14), (0xffff, 8, 100, 33)] {
            let p = drawn(number, left, top, cell);
            let s = Strip::find(&p).unwrap();
            assert_eq!(s, Strip { left, top, wide: cell * CELLS, high: 12 });
            assert_eq!(s.number(&p, 0, 0), Some(number as u16));
        }
    }

    #[test]
    fn a_picture_that_is_half_of_the_next_one_says_nothing() {
        let (mut p, next) = (drawn(0x1234, 10, 10, 10), drawn(0x1235, 10, 10, 10));
        // The right half of it has been drawn over already: its last bits, and those to check them by, are the next one's.
        for y in 0..p.h {
            for i in (y * p.w + 10 + 19 * 10) * 4..(y + 1) * p.w * 4 {
                p.px[i] = next.px[i];
            }
        }
        let s = Strip::find(&p).unwrap();
        assert_eq!(s.number(&p, 0, 0), None);
        assert_eq!(s.number(&next, 0, 0), Some(0x1235));
    }

    #[test]
    fn what_stands_where_the_strip_was_says_nothing() {
        let p = drawn(0x5a5a, 37, 31, 14);
        let s = Strip::find(&p).unwrap();
        // Black all over: sixteen noughts, and the four to check them by are right.
        assert_eq!(s.number(&Part { w: p.w, h: p.h, px: vec![0; p.px.len()] }, 0, 0), None);
    }
}
