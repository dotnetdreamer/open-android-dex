//! A file that someone who copies will come to next: the beginning of it, here
//! before it is asked for (ahead.rs, which also has the threads).
//!
//! It waits in memory and not on this disk: whatever else is on the disk of a
//! file the program never comes to would have to be taken off it again, and
//! may be opened by someone else in that very moment.

use std::collections::BTreeMap;
use std::time::Instant;

use super::cloud::Mark;

/// The phone gives a file in these (phone.rs).
pub const PIECE: u64 = crate::phone::PIECE as u64;
/// How many of a large file are fetched before it is asked for: enough for the
/// cable until then. The rest is fetched, as of any file, when it is.
const AHEAD: u64 = 12;

/// A piece that nobody has asked for yet.
enum Piece {
    Coming,
    Here(Vec<u8>),
}

/// What there is of a piece for someone who asks.
#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    Bytes(Vec<u8>),
    /// It is on its way: worth waiting for.
    Soon,
    /// It was not fetched ahead, or did not arrive, or was taken before.
    Not,
}

/// One program and one file.
pub struct Stream {
    pub id: u64,
    pub by: u32,
    pub file: String,
    pub mark: Mark,
    /// Up to where pieces were fetched, or are on their way.
    begun: u64,
    pieces: BTreeMap<u64, Piece>,
    /// The program has come to it. What it has not found here it now asks the phone for itself.
    pub asked: bool,
    /// When it did, or when this was made.
    pub when: Instant,
    /// When the program went past it without reading it.
    pub passed: Option<Instant>,
}

impl Stream {
    pub fn new(id: u64, by: u32, file: String, mark: Mark) -> Stream {
        Stream { id, by, file, mark, begun: 0, pieces: BTreeMap::new(), asked: false, when: Instant::now(), passed: None }
    }

    /// How much of a file of this size is fetched before it is asked for.
    pub fn share(size: u64) -> u64 {
        size.min(AHEAD * PIECE)
    }

    pub fn is_asked(&mut self) {
        (self.asked, self.when) = (true, Instant::now());
    }

    /// The next piece to fetch, by its number and how much it is: the last one is shorter.
    pub fn next(&mut self) -> Option<(u64, u64)> {
        let (i, from) = (self.begun, self.begun * PIECE);
        if self.asked || i >= AHEAD || from >= self.mark.size {
            return None;
        }
        self.begun += 1;
        self.pieces.insert(i, Piece::Coming);
        Some((i, (self.mark.size - from).min(PIECE)))
    }

    /// Piece `i` is here, or will not come.
    pub fn came(&mut self, i: u64, bytes: Option<Vec<u8>>) {
        match bytes {
            Some(b) => self.pieces.insert(i, Piece::Here(b)),
            None => self.pieces.remove(&i),
        };
    }

    /// Piece `i` for the program. With that it leaves the memory.
    pub fn take(&mut self, i: u64) -> Taken {
        match self.pieces.remove(&i) {
            None => Taken::Not,
            Some(Piece::Here(b)) => Taken::Bytes(b),
            Some(Piece::Coming) => {
                self.pieces.insert(i, Piece::Coming);
                Taken::Soon
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = PIECE;

    fn file(size: u64) -> Stream {
        Stream::new(1, 7, r"DCIM\photo.jpg".into(), Mark { size, time: 0 })
    }

    fn all_next(s: &mut Stream) -> Vec<(u64, u64)> {
        std::iter::from_fn(|| s.next()).collect()
    }

    #[test]
    fn a_photo_is_fetched_whole_and_a_film_in_part() {
        assert_eq!(all_next(&mut file(2 * MB + 10)), [(0, MB), (1, MB), (2, 10)]);
        assert_eq!(all_next(&mut file(2 * MB)), [(0, MB), (1, MB)]);
        assert_eq!(all_next(&mut file(400 * MB + 1)), (0..12).map(|i| (i, MB)).collect::<Vec<_>>());
        assert_eq!((Stream::share(10), Stream::share(400 * MB)), (10, 12 * MB));
        // One without a byte in it has nothing to fetch.
        assert_eq!(file(0).next(), None);
    }

    #[test]
    fn once_it_is_asked_for_nothing_more_goes_ahead() {
        let mut s = file(400 * MB);
        assert_eq!((s.next(), s.next()), (Some((0, MB)), Some((1, MB))));
        s.is_asked();
        assert_eq!(s.next(), None);
        // What was on its way is worth waiting for, and the rest is not here.
        assert_eq!((s.take(0), s.take(1), s.take(2)), (Taken::Soon, Taken::Soon, Taken::Not));
    }

    #[test]
    fn a_piece_is_given_once() {
        let mut s = file(3 * MB);
        all_next(&mut s);
        assert_eq!(s.take(0), Taken::Soon);
        s.came(0, Some(vec![9; 5]));
        s.came(1, None);
        assert_eq!((s.take(0), s.take(0), s.take(1)), (Taken::Bytes(vec![9; 5]), Taken::Not, Taken::Not));
    }
}
