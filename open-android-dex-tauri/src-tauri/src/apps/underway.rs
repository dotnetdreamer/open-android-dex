//! What is on its way between a phone and this computer: files dropped on a
//! window, dragged out of one, copied on the phone. A window can be closed in
//! the middle of that. The app goes on then, and so does this. The program of a
//! phone's own screen (screen/) is there for its window alone, and a film that
//! was half over would be lost without a word: so it ends only once nothing is
//! on its way any more, and says how it went to whoever still listens.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Who hears how each of them went, once no window is there to say it.
type Hears = Box<dyn Fn(&str) + Send>;

struct All {
    /// Each by a number of its own, and when it moved last: ahead of now while it waits for the phone ([`Underway::waits`]).
    going: Vec<(u64, Instant)>,
    begun: u64,
    hears: Option<Hears>,
}

struct Board {
    all: Mutex<All>,
    changed: Condvar,
}

static HERE: Board = Board::new();

/// One of them, for as long as this is kept.
pub struct Underway(&'static Board, u64);

pub fn begin() -> Underway {
    HERE.begin()
}

/// From now on `hears` is told how each went, in the words of a window's note.
pub fn tell(hears: impl Fn(&str) + Send + 'static) {
    HERE.all().hears = Some(Box::new(hears));
}

/// Whether anything is on its way that has moved within `limit`.
pub fn moves(limit: Duration) -> bool {
    HERE.moves(limit)
}

/// Waits until nothing is, or nothing has moved for `limit`: a phone that is gone brings no more. Whether all is through.
pub fn finish(limit: Duration) -> bool {
    HERE.finish(limit)
}

impl Underway {
    /// Some more of it is there.
    pub fn moved(&self) {
        self.moved_at(Instant::now());
    }

    /// The phone has all of it and works on that: it installs it, an app opens it, it copies it on to Download. Nothing is
    /// seen to move meanwhile, for `limit` at most.
    pub fn waits(&self, limit: Duration) {
        self.moved_at(Instant::now() + limit);
    }

    fn moved_at(&self, at: Instant) {
        if let Some(it) = self.0.all().going.iter_mut().find(|it| it.0 == self.1) {
            it.1 = at;
        }
    }

    /// How it went.
    pub fn went(&self, how: &str) {
        if let Some(hears) = &self.0.all().hears {
            hears(how);
        }
    }
}

impl Drop for Underway {
    fn drop(&mut self) {
        let mut all = self.0.all();
        all.going.retain(|it| it.0 != self.1);
        // One that waited for its turn behind this one only begins now (drops.rs, `sending`).
        let now = Instant::now();
        all.going.iter_mut().for_each(|it| it.1 = it.1.max(now));
        drop(all);
        self.0.changed.notify_all();
    }
}

impl Board {
    const fn new() -> Board {
        Board { all: Mutex::new(All { going: Vec::new(), begun: 0, hears: None }), changed: Condvar::new() }
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&'static self) -> Underway {
        let mut all = self.all();
        all.begun += 1;
        let number = all.begun;
        all.going.push((number, Instant::now()));
        Underway(self, number)
    }

    fn moves(&self, limit: Duration) -> bool {
        !self.all().left(limit).is_zero()
    }

    fn finish(&self, limit: Duration) -> bool {
        let mut all = self.all();
        loop {
            let left = all.left(limit);
            if left.is_zero() {
                return all.going.is_empty();
            }
            all = self.changed.wait_timeout(all, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

impl All {
    /// How long there is still something to wait for, unless it moves again.
    fn left(&self, limit: Duration) -> Duration {
        self.going.iter().map(|it| limit.saturating_sub(it.1.elapsed())).max().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_closed_windows_files_are_waited_for_while_they_move() {
        static BOARD: Board = Board::new();
        // Long, and moved often in it: on a computer that is at its limit a short sleep takes many times as long.
        const LIMIT: Duration = Duration::from_millis(1000);
        assert!(!BOARD.moves(LIMIT), "nothing is on its way");
        assert!(BOARD.finish(LIMIT));

        let (says, heard) = mpsc::channel();
        BOARD.all().hears = Some(Box::new(move |how| says.send(how.to_string()).unwrap()));
        let film = BOARD.begin();
        assert!(BOARD.moves(LIMIT));
        let began = Instant::now();
        let carries = std::thread::spawn(move || {
            for _ in 0..17 {
                std::thread::sleep(LIMIT / 8);
                film.moved();
            }
            film.went("film.mp4 is on your phone");
        });
        assert!(BOARD.finish(LIMIT));
        assert!(began.elapsed() >= LIMIT * 2, "longer than the limit, for it moved");
        assert_eq!(heard.try_recv().as_deref(), Ok("film.mp4 is on your phone"));
        carries.join().unwrap();
        assert!(!BOARD.moves(LIMIT));

        let stuck = BOARD.begin();
        let began = Instant::now();
        assert!(!BOARD.finish(LIMIT) && began.elapsed() >= LIMIT / 2, "and one that stands still is given up");
        drop(stuck);

        let (app, film) = (BOARD.begin(), BOARD.begin());
        app.waits(LIMIT * 2);
        film.moved();
        let began = Instant::now();
        assert!(!BOARD.finish(LIMIT));
        assert!(began.elapsed() >= LIMIT * 5 / 2, "the phone installs one: nothing moves, and that is as it is to be");
        app.moved();
        std::thread::sleep(LIMIT);
        assert!(!BOARD.moves(LIMIT), "that is over with the next word of it");
        drop(app);
        assert!(BOARD.moves(LIMIT), "the next one's turn");
        drop(film);
        assert!(!BOARD.moves(LIMIT));
    }
}
