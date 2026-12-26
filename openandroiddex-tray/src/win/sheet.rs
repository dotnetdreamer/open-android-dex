//! What the panel shows and where: one card for each phone, whatever state it
//! is in, and two buttons under them. No windows in here, only the picture and
//! the places in it that can be pressed (panel.rs has the window).
//!
//! The whole card is the button that opens the phone's files, so there is
//! nothing small to aim at. What else there is to do with a phone has a button
//! of its own on it. A phone is drawn as its own battery gauge: how full it is
//! stands in the phone and not in a sign beside it.
//!
//! The same window shows a small card by itself while something large is being
//! copied ([`Move`]): how far it is, how long it takes, and a way to stop it.

use windows_sys::Win32::Graphics::Gdi::HFONT;

use super::canvas::{measure, Canvas, Ink, Rect, Sit};
use super::look::Look;
use crate::screen::Standing;

/// What can be pressed, and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    Files(String),
    /// The phone's own screen in a window.
    Screen(String),
    /// Takes the phone's folder out of Explorer.
    Eject(String),
    /// Stops what is being copied to a phone, or from it.
    Stop(String, Way),
    Undo(String),
    /// Files that did not go: once more.
    Again(String),
    /// The search for phones: once more.
    Search,
    App,
    Quit,
    /// The small card: the panel instead of it.
    More,
    /// The small card: away with it, and the copy goes on.
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    To,
    From,
}

/// How a phone stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Its folder is on its way to Explorer, or out of it.
    Opening,
    Closing,
    /// It asks on its screen whether this computer may connect.
    Asking,
    /// It went, and files for it are still here.
    Away,
}

/// Files on their way.
#[derive(Debug, Clone, PartialEq)]
pub struct Copy {
    pub way: Way,
    /// "film.mp4", or "3 of 12 files".
    pub what: String,
    pub bytes_done: u64,
    pub bytes: u64,
    /// Bytes a second, once that can be said, and 0 before.
    pub speed: u64,
    /// "about 2 min left", once that can be said.
    pub left: String,
}

impl Copy {
    /// 0 to 1.
    pub fn done(&self) -> f32 {
        if self.bytes == 0 { 0.0 } else { (self.bytes_done as f32 / self.bytes as f32).min(1.0) }
    }
}

/// What the small card shows that comes by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    /// The phone, and what it is called.
    pub id: String,
    pub phone: String,
    pub copy: Copy,
    /// It has arrived.
    pub over: bool,
}

/// One sentence about something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    Copied(usize),
    Deleted(usize),
    /// What went wrong, and whether trying again is of use.
    Problem(String, bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub state: State,
    pub wifi: bool,
    pub battery: Option<u8>,
    pub charging: bool,
    /// Bytes free on it; 0 when not known.
    pub free: u64,
    /// Its folder is in Explorer.
    pub open: bool,
    /// The window with its screen.
    pub screen: Standing,
    /// One each way at most.
    pub copies: Vec<Copy>,
    pub note: Option<Note>,
}

/// Instead of cards, when there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    Looking,
    None,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub cards: Vec<Card>,
    pub search: Search,
    /// With anything in here it is the small card, and nothing else of this is shown.
    pub moves: Vec<Move>,
    /// "Quit" was chosen, and it only waits for the files on their way.
    pub leaving: bool,
}

impl View {
    /// Chosen again, nothing is waited for any more.
    pub fn quit(&self) -> &'static str {
        if self.leaving { "Quit now" } else { "Quit" }
    }
}

/// What the mouse and the keyboard are on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hand {
    pub over: Option<Do>,
    pub down: Option<Do>,
    /// Only once a key was used: a mouse needs no frame around things.
    pub focus: Option<Do>,
}

/// Something that can be pressed: what it does, its name for a screen reader, its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub what: Do,
    pub name: String,
    pub at: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub w: i32,
    pub h: i32,
    pub spots: Vec<Spot>,
}

// All in the design's own units, 1/96 of an inch, as Windows' design pages have them.
const WIDE: f32 = 360.0;
const EDGE: f32 = 12.0;
const HEAD: f32 = 46.0;
const FOOT: f32 = 52.0;
const GAP: f32 = 6.0;
const CARD: f32 = 66.0;
/// Its two buttons under that, when the phone is there.
const ACTS: f32 = 38.0;
/// Where the words in a card begin: right of the phone.
const WORDS: f32 = 50.0;
/// One copy in the small card.
const MOVE: f32 = 114.0;

/// Paints in design units, or only measures when there is no canvas.
struct Pen<'a> {
    c: Option<&'a mut Canvas>,
    look: &'a Look,
}

impl Pen<'_> {
    /// On whole pixels, both ends: an edge between two is a smudge.
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let s = self.look.scale;
        let (l, t) = ((x * s).round(), (y * s).round());
        Rect::new(l, t, ((x + w) * s).round() - l, ((y + h) * s).round() - t)
    }
    fn shape(&mut self, r: Rect, radius: f32, ink: Ink, edge: Option<f32>) {
        let s = self.look.scale;
        if let Some(c) = &mut self.c {
            c.shape(r, radius * s, ink, edge.map(|e| (e * s).max(1.0)));
        }
    }
    fn text(&mut self, font: HFONT, r: Rect, text: &str, ink: Ink, sit: Sit) {
        if let Some(c) = &mut self.c {
            c.text(font, r, text, ink, sit);
        }
    }
    /// How wide a text is, in design units.
    fn wide(&self, font: HFONT, text: &str) -> f32 {
        measure(font, text, None).0 / self.look.scale
    }
    fn high(&self, font: HFONT, text: &str, within: f32) -> f32 {
        measure(font, text, Some(within * self.look.scale)).1 / self.look.scale
    }
}

/// The app's own picture, as wide as it is high.
pub type Logo<'a> = Option<&'a mut Canvas>;

/// And how wide it is wanted, in the design's units.
pub fn logo_wide(view: &View) -> f32 {
    if view.moves.is_empty() { 20.0 } else { 32.0 }
}

/// Draws the panel, or with no canvas only says how big it is and what is where.
pub fn draw(view: &View, look: &Look, hand: &Hand, canvas: Option<&mut Canvas>, logo: Logo) -> Sheet {
    let i = look.inks;
    let mut p = Pen { c: canvas, look };
    let mut spots = Vec::new();
    if !view.moves.is_empty() {
        return draw_moves(p, &view.moves, hand, logo);
    }

    let mark = p.at(EDGE + 4.0, 13.0, 20.0, 20.0);
    if let (Some(c), Some(l)) = (&mut p.c, logo) {
        put(c, l, mark);
    }
    let r = p.at(EDGE + 34.0, 13.0, 260.0, 20.0);
    p.text(look.fonts.name, r, "Open Android DeX", i.text, Sit::Left);

    let mut y = HEAD;
    for card in &view.cards {
        y += draw_card(&mut p, card, hand, y, &mut spots) + GAP;
    }
    if view.cards.is_empty() {
        y += draw_none(&mut p, &view.search, hand, y, &mut spots) + GAP;
    }

    // A line, and what is about the program and not about a phone.
    y += EDGE - GAP;
    let r = p.at(0.0, y, WIDE, 1.0);
    let r = Rect::new(r.x, r.y, r.w, 1.0);
    p.shape(r, 0.0, i.line, None);
    let f = look.fonts.body;
    let (open, quit) = ("Open the app", view.quit());
    let w = p.wide(f, open) + 24.0;
    let left = p.at(EDGE, y + 10.0, w, 32.0);
    text_button(&mut p, hand, Do::App, left, open, false);
    spots.push(Spot { what: Do::App, name: "Open the Open Android DeX window".into(), at: left });
    let w = p.wide(f, quit) + 24.0;
    let right = p.at(WIDE - EDGE - w, y + 10.0, w, 32.0);
    text_button(&mut p, hand, Do::Quit, right, quit, false);
    spots.push(Spot { what: Do::Quit, name: format!("Quit Open Android DeX{}", if view.leaving { " now" } else { "" }), at: right });

    let all = p.at(0.0, 0.0, WIDE, y + FOOT);
    Sheet { w: all.w as i32, h: all.h as i32, spots }
}

/// One phone. Answers how high its card is.
fn draw_card(p: &mut Pen, card: &Card, hand: &Hand, y: f32, spots: &mut Vec<Spot>) -> f32 {
    let i = p.look.inks;
    let fonts = &p.look.fonts;
    let (name_font, small, body) = (fonts.name, fonts.small, fonts.body);
    let files = Do::Files(card.id.clone());
    let can_open = card.state == State::Ready;
    // Also while its folder comes or goes: the card keeps its height then.
    let is_here = !matches!(card.state, State::Asking | State::Away);
    let wide = WIDE - 2.0 * EDGE;

    // How high, before anything is drawn: the card lies under it all.
    let act = match &card.note {
        Some(Note::Deleted(_)) => Some((Do::Undo(card.id.clone()), "Undo")),
        Some(Note::Problem(_, true)) => Some((Do::Again(card.id.clone()), "Try again")),
        _ => None,
    };
    let act_wide = act.as_ref().map_or(0.0, |(_, t)| p.wide(body, t) + 24.0);
    let note = card.note.as_ref().map(|n| match n {
        Note::Copied(1) => "1 file copied to the phone".to_string(),
        Note::Copied(n) => format!("{n} files copied to the phone"),
        Note::Deleted(1) => "1 item went to Recently deleted".to_string(),
        Note::Deleted(n) => format!("{n} items went to Recently deleted"),
        Note::Problem(what, _) => what.clone(),
    });
    let note_wide = wide - WORDS - 14.0 - if act.is_some() { act_wide + 8.0 } else { 0.0 };
    let note_high = note.as_ref().map_or(0.0, |t| p.high(small, t, note_wide).max(if act.is_some() { 32.0 } else { 16.0 }) + 12.0);
    let copy_high = 42.0;
    let head = if is_here { CARD + ACTS } else { CARD };
    let high = head + copy_high * card.copies.len() as f32 + note_high;

    let r = p.at(EDGE, y, wide, high);
    let on = |d: &Option<Do>| *d == Some(files.clone());
    let fill = if !can_open {
        i.card
    } else if on(&hand.down) {
        i.card_down
    } else if on(&hand.over) {
        i.card_over
    } else {
        i.card
    };
    p.shape(r, 6.0, fill, None);
    p.shape(r, 6.0, i.card_edge, Some(1.0));

    draw_phone(p, EDGE + 14.0, y + 15.0, card);

    let mut right = EDGE + wide - 12.0;
    let facts = facts(card);
    if can_open || card.open {
        spots.push(Spot { what: files.clone(), name: format!("Files on {}. {}", card.name, facts.replace(" · ", ", ")), at: r });
    }
    if card.open && matches!(card.state, State::Ready | State::Away) {
        let eject = Do::Eject(card.id.clone());
        let r = p.at(right - 32.0, y + 17.0, 32.0, 32.0);
        sign_button(p, hand, &eject, r);
        // A triangle on a bar, as on every player and every USB stick's menu.
        let (cx, cy, s) = (r.x + r.w / 2.0, r.y + r.h / 2.0, p.look.scale);
        if let Some(c) = &mut p.c {
            c.corners(&[(cx, cy - 6.0 * s), (cx + 6.5 * s, cy + 1.5 * s), (cx - 6.5 * s, cy + 1.5 * s)], i.text);
        }
        let bar = Rect::new((cx - 6.5 * s).round(), (cy + 3.5 * s).round(), (13.0 * s).round(), (1.6 * s).round().max(1.0));
        p.shape(bar, 0.0, i.text, None);
        spots.push(Spot { what: eject, name: format!("Take {} out of Explorer", card.name), at: r });
        right -= 36.0;
    }
    if is_here {
        // Side by side under its name, and as wide as each other.
        let w = (wide - WORDS - 12.0 - 8.0) / 2.0;
        let (left, top) = (EDGE + WORDS, y + 60.0);
        // Drawn only: the whole card is this one.
        let (fill, ink) = if !can_open {
            (i.button_down, i.quiet.faded(0.55))
        } else if card.open {
            // Its folder is there already: this only brings it to the front.
            (if on(&hand.over) { i.button_over } else { i.button }, i.text)
        } else {
            (if on(&hand.down) { i.accent_down } else if on(&hand.over) { i.accent_over } else { i.accent }, i.on_accent)
        };
        // The folder that lies: Windows 10 draws the usual one (E8B7) standing, and nobody would see a folder in it.
        act_button(p, (left, top, w), "\u{F12B}", "Files", fill, ink, !can_open || card.open, card.open);
        let screen = Do::Screen(card.id.clone());
        let me = Some(screen.clone());
        let fill = if hand.down == me { i.button_down } else if hand.over == me { i.button_over } else { i.button };
        let coming = card.screen == Standing::Opening;
        let (label, ink) = if coming { ("Opening…", i.quiet) } else { ("Phone screen", i.text) };
        let r = act_button(p, (left + w + 8.0, top, w), "\u{E8EA}", label, fill, ink, true, card.screen == Standing::Open);
        if hand.focus == me {
            focus(p, r, 4.0);
        }
        spots.push(Spot { what: screen, name: format!("{label}: {} in a window", card.name), at: r });
    }

    let words = right - 6.0 - (EDGE + WORDS);
    let r1 = p.at(EDGE + WORDS, y + 13.0, words, 20.0);
    p.text(name_font, r1, &card.name, i.text, Sit::Left);
    let r2 = p.at(EDGE + WORDS, y + 34.0, words, 18.0);
    p.text(small, r2, &facts, i.quiet, Sit::Left);

    let mut at = y + head;
    for copy in &card.copies {
        let stop = Do::Stop(card.id.clone(), copy.way);
        let x = p.at(EDGE + wide - 12.0 - 32.0, at - 6.0, 32.0, 32.0);
        let long = wide - WORDS - 12.0 - 32.0 - 10.0;
        draw_bar(p, EDGE + WORDS, at, long, copy.done(), i.accent);
        // What at the left, how long at the right: both ends of one line.
        let left = if copy.left.is_empty() { 0.0 } else { p.wide(small, &copy.left) + 1.0 };
        let r = p.at(EDGE + WORDS + long - left, at + 9.0, left, 18.0);
        p.text(small, r, &copy.left, i.quiet, Sit::Right);
        let r = p.at(EDGE + WORDS, at + 9.0, long - left - 10.0, 18.0);
        p.text(small, r, &format!("Copying {}", copy.what), i.text, Sit::Left);
        sign_button(p, hand, &stop, x);
        p.text(p.look.fonts.small_signs, x, "\u{E711}", i.text, Sit::Middle);
        spots.push(Spot { what: stop, name: stop_name(copy.way, &card.name), at: x });
        at += copy_high;
    }
    if let Some(note) = note {
        let ink = if matches!(card.note, Some(Note::Problem(..))) { i.bad } else { i.quiet };
        let h = p.high(small, &note, note_wide);
        let room = note_high - 12.0;
        let r = p.at(EDGE + WORDS, at - 2.0 + (room - h) / 2.0, note_wide + 2.0, h + 1.0);
        p.text(small, r, &note, ink, Sit::Lines);
        if let Some((what, label)) = act {
            let r = p.at(EDGE + wide - 12.0 - act_wide, at - 2.0 + (room - 32.0) / 2.0, act_wide, 32.0);
            text_button(p, hand, what.clone(), r, label, true);
            let name = match &what {
                Do::Undo(_) => format!("Undo: put back what was deleted on {}", card.name),
                _ => format!("Try again: {note}"),
            };
            spots.push(Spot { what, name, at: r });
        }
    }
    if on(&hand.focus) {
        focus(p, r, 6.0);
    }
    high
}

fn stop_name(way: Way, phone: &str) -> String {
    format!("Stop copying {} {phone}", if way == Way::To { "to" } else { "from" })
}

/// How far something is.
fn draw_bar(p: &mut Pen, x: f32, y: f32, long: f32, done: f32, ink: Ink) {
    let track = p.at(x, y, long, 4.0);
    p.shape(track, 2.0, p.look.inks.track, None);
    let done = Rect::new(track.x, track.y, (track.w * done.clamp(0.0, 1.0)).max(track.h), track.h);
    p.shape(done, 2.0, ink, None);
}

/// The small card. What is copied is its title, as the person knows that best,
/// then the phone, the bar, and under it what can be done.
fn draw_moves(mut p: Pen, moves: &[Move], hand: &Hand, mut logo: Logo) -> Sheet {
    let i = p.look.inks;
    let fonts = &p.look.fonts;
    let (name_font, small, body, signs) = (fonts.name, fonts.small, fonts.body, fonts.small_signs);
    let mut spots = Vec::new();
    // Under the buttons in it, as the cards of the panel are.
    let all = p.at(0.0, 0.0, WIDE, MOVE * moves.len() as f32);
    spots.push(Spot { what: Do::More, name: "Open Open Android DeX's panel".into(), at: all });
    let (left, words) = (EDGE + 6.0, EDGE + 50.0);
    let right = WIDE - EDGE;
    for (n, m) in moves.iter().enumerate() {
        let y = MOVE * n as f32;
        if n > 0 {
            let r = p.at(0.0, y, WIDE, 1.0);
            p.shape(Rect::new(r.x, r.y, r.w, 1.0), 0.0, i.line, None);
        }
        let mark = p.at(left, y + 16.0, 32.0, 32.0);
        if let (Some(c), Some(l)) = (&mut p.c, logo.as_deref_mut()) {
            put(c, l, mark);
        }
        // Away with the card, at its corner as on every notice.
        let mut end = right - 6.0;
        if n == 0 {
            let r = p.at(right - 32.0, y + 8.0, 32.0, 32.0);
            sign_button(&mut p, hand, &Do::Hide, r);
            p.text(signs, r, "\u{E711}", i.quiet, Sit::Middle);
            spots.push(Spot { what: Do::Hide, name: "Hide this. The copy goes on".into(), at: r });
            end = right - 40.0;
        }
        let r = p.at(words, y + 13.0, end - words, 20.0);
        p.text(name_font, r, &m.copy.what, i.text, Sit::Left);
        let to = match (m.over, m.copy.way) {
            (true, Way::To) => "Copied to",
            (true, Way::From) => "Copied from",
            (false, Way::To) => "To",
            (false, Way::From) => "From",
        };
        // What a long name of a phone may push out is at the end.
        let mut below = format!("{to} {}", m.phone);
        if !m.over && m.copy.speed >= 1024 {
            below += &format!(" · {}/s", size(m.copy.speed));
        }
        let r = p.at(words, y + 33.0, end - words, 18.0);
        p.text(small, r, &below, i.quiet, Sit::Left);
        draw_bar(&mut p, left, y + 62.0, right - 6.0 - left, m.copy.done(), if m.over { i.good } else { i.accent });
        let mut far = if m.over { size(m.copy.bytes) } else { size_of(m.copy.bytes_done, m.copy.bytes) };
        if !m.copy.left.is_empty() {
            far += &format!(" · {}", m.copy.left);
        }
        let r = p.at(left, y + 79.0, 254.0, 18.0);
        p.text(small, r, &far, i.quiet, Sit::Left);
        if m.over {
            let r = p.at(right - 6.0 - 20.0, y + 78.0, 20.0, 20.0);
            p.text(signs, r, "\u{E73E}", i.good, Sit::Middle);
        } else {
            let stop = Do::Stop(m.id.clone(), m.copy.way);
            let w = p.wide(body, "Stop") + 32.0;
            let r = p.at(right - 6.0 - w, y + 74.0, w, 28.0);
            text_button(&mut p, hand, stop.clone(), r, "Stop", true);
            spots.push(Spot { what: stop, name: stop_name(m.copy.way, &m.phone), at: r });
        }
    }
    Sheet { w: all.w as i32, h: all.h as i32, spots }
}

/// "Cable · 84% · 23 GB free", as much of it as is known.
fn facts(card: &Card) -> String {
    match card.state {
        State::Asking => return "Tap Allow on its screen".into(),
        State::Opening => return "Opening its files…".into(),
        State::Closing => return "Leaving Explorer…".into(),
        State::Away => return "Not connected".into(),
        State::Ready => {}
    }
    let mut f = vec![if card.wifi { "Wi-Fi" } else { "Cable" }.to_string()];
    if let Some(b) = card.battery {
        f.push(format!("{b}%"));
    }
    if card.free > 0 {
        f.push(format!("{} free", size(card.free)));
    }
    f.join(" · ")
}

/// A phone, 22 by 36, filled as far as its battery is.
fn draw_phone(p: &mut Pen, x: f32, y: f32, card: &Card) {
    let i = p.look.inks;
    let there = !matches!(card.state, State::Away);
    let ink = if there { i.text.faded(0.9) } else { i.quiet.faded(0.6) };
    let body = p.at(x, y, 22.0, 36.0);
    let s = p.look.scale;
    if let (Some(level), true, Some(c)) = (card.battery, there, &mut p.c) {
        let fill = if level > 20 { i.good } else if level > 10 { i.low } else { i.bad };
        let inside = body.inner(3.0 * s);
        let high = (inside.h * level as f32 / 100.0).round().max(2.0);
        let only = Rect::new(inside.x - 1.0, inside.bottom() - high, inside.w + 2.0, high);
        c.shape_in(inside, 2.0 * s, fill.faded(0.85), None, only);
    }
    p.shape(body, 4.5, ink, Some(1.5));
    let (cx, cy) = (body.x + body.w / 2.0, body.y + body.h / 2.0);
    if card.state == State::Asking {
        p.text(p.look.fonts.signs, body, "?", i.text, Sit::Middle);
    } else if card.charging && there {
        // A bolt, over the fill and over the empty part alike: dark at its edge, light inside.
        let bolt = |k: f32| {
            [(1.6, -8.0), (-4.2, 1.4), (-0.7, 1.4), (-1.8, 8.0), (4.2, -1.8), (0.7, -1.8)].map(|(a, b): (f32, f32)| (cx + a * k * s, cy + b * k * s))
        };
        let (under, over) = if p.look.dark { (Ink(0xC000_0000), Ink(0xFFFF_FFFF)) } else { (Ink(0xE0FF_FFFF), Ink(0xFF1A_1A1A)) };
        if let Some(c) = &mut p.c {
            c.corners(&bolt(1.28), under);
            c.corners(&bolt(0.92), over);
        }
    }
}

/// Where the cards would be, when there is no phone.
fn draw_none(p: &mut Pen, search: &Search, hand: &Hand, y: f32, spots: &mut Vec<Spot>) -> f32 {
    let i = p.look.inks;
    let (name, body, small) = (p.look.fonts.name, p.look.fonts.body, p.look.fonts.small);
    let wide = WIDE - 2.0 * EDGE;
    let (title, help) = match search {
        Search::Looking => ("Looking for phones…", ""),
        Search::None => ("No phone connected", "Plug one in with its cable. A phone you have used here over Wi-Fi is found by itself."),
        Search::Failed => ("Can't look for phones", "Another program on this PC may be in the way."),
    };
    let words = wide - WORDS - 14.0;
    let h = if help.is_empty() { 0.0 } else { p.high(small, help, words) };
    let again = *search == Search::Failed;
    let high = (36.0 + h + 14.0).max(CARD) + if again { 40.0 } else { 0.0 };
    let r = p.at(EDGE, y, wide, high);
    p.shape(r, 6.0, i.card, None);
    p.shape(r, 6.0, i.card_edge, Some(1.0));
    let phone = p.at(EDGE + 14.0, y + 15.0, 22.0, 36.0);
    p.shape(phone, 4.5, i.quiet.faded(0.6), Some(1.5));
    // With nothing under it, in the middle of the card's height.
    let r = p.at(EDGE + WORDS, if help.is_empty() { y + 23.0 } else { y + 13.0 }, words, 20.0);
    p.text(name, r, title, i.text, Sit::Left);
    let r = p.at(EDGE + WORDS, y + 34.0, words + 2.0, h + 1.0);
    p.text(small, r, help, i.quiet, Sit::Lines);
    if again {
        let w = p.wide(body, "Try again") + 24.0;
        let r = p.at(EDGE + WORDS, y + high - 44.0, w, 32.0);
        text_button(p, hand, Do::Search, r, "Try again", true);
        spots.push(Spot { what: Do::Search, name: "Look for phones again".into(), at: r });
    }
    high
}

/// A button with a word on it. `seen`: with an edge, else only under the mouse.
fn text_button(p: &mut Pen, hand: &Hand, what: Do, r: Rect, label: &str, seen: bool) {
    let i = p.look.inks;
    let me = Some(what);
    let fill = if hand.down == me { i.button_down } else if hand.over == me { i.button_over } else { i.button };
    if seen || hand.over == me || hand.down == me {
        p.shape(r, 4.0, fill, None);
    }
    if seen {
        p.shape(r, 4.0, i.button_edge, Some(1.0));
    }
    p.text(p.look.fonts.body, r, label, i.text, Sit::Middle);
    if hand.focus == me {
        focus(p, r, 4.0);
    }
}

/// One of a card's two buttons, at `x` and `y` and as wide as `w`: a sign and
/// a word, together in its middle. What is open has a short line under it, as
/// the programs in the taskbar have.
#[allow(clippy::too_many_arguments)]
fn act_button(p: &mut Pen, (x, y, w): (f32, f32, f32), sign: &str, label: &str, fill: Ink, ink: Ink, edge: bool, open: bool) -> Rect {
    let i = p.look.inks;
    let (signs, body) = (p.look.fonts.signs, p.look.fonts.body);
    let r = p.at(x, y, w, 32.0);
    p.shape(r, 4.0, fill, None);
    if edge {
        p.shape(r, 4.0, i.button_edge, Some(1.0));
    }
    let words = p.wide(body, label);
    let left = x + (w - 24.0 - words) / 2.0;
    let at = p.at(left, y, 16.0, 32.0);
    p.text(signs, at, sign, ink, Sit::Middle);
    let at = p.at(left + 24.0, y, words + 2.0, 32.0);
    p.text(body, at, label, ink, Sit::Left);
    if open {
        let line = p.at(x + w / 2.0 - 8.0, y + 27.0, 16.0, 3.0);
        p.shape(line, 1.5, i.accent, None);
    }
    r
}

/// Under a sign that can be pressed.
fn sign_button(p: &mut Pen, hand: &Hand, what: &Do, r: Rect) {
    let i = p.look.inks;
    let me = Some(what.clone());
    if hand.down == me {
        p.shape(r, 4.0, i.button_down, None);
    } else if hand.over == me {
        p.shape(r, 4.0, i.button_over, None);
    }
    if hand.focus == me {
        focus(p, r, 4.0);
    }
}

fn focus(p: &mut Pen, r: Rect, radius: f32) {
    p.shape(r, radius, p.look.inks.focus, Some(2.0));
}

/// A picture with its own transparency, laid at `at`.
fn put(c: &mut Canvas, from: &mut Canvas, at: Rect) {
    let (w, h, fw) = (c.w, c.h, from.w);
    let (left, top) = (at.x as i32, at.y as i32);
    let rows = from.h;
    let src = from.pixels();
    let dst = c.pixels();
    for y in 0..rows.min(h - top) {
        for x in 0..fw.min(w - left) {
            let d = &mut dst[((top + y) * w + left + x) as usize];
            *d = super::canvas::lay(*d, src[(y * fw + x) as usize]);
        }
    }
}

/// Bytes as Explorer says them, in fewer letters: "23 GB", "4.8 GB", "640 MB".
pub fn size(bytes: u64) -> String {
    let mut v = bytes as f64;
    let mut unit = "bytes";
    for u in ["KB", "MB", "GB", "TB"] {
        if v < 1000.0 {
            break;
        }
        v /= 1024.0;
        unit = u;
    }
    if v < 9.95 && unit != "bytes" { format!("{v:.1} {unit}") } else { format!("{v:.0} {unit}") }
}

/// "172 of 400 MB": both as large units as the whole of it has.
pub fn size_of(done: u64, all: u64) -> String {
    let whole = size(all);
    let Some((_, unit)) = whole.split_once(' ') else { return whole };
    let by = ["bytes", "KB", "MB", "GB", "TB"].iter().position(|u| *u == unit).unwrap_or(0);
    let v = done as f64 / 1024f64.powi(by as i32);
    // As exact as the whole of it: "0.4 of 4.8 GB", "4 of 23 GB".
    if whole.contains('.') { format!("{v:.1} of {whole}") } else { format!("{v:.0} of {whole}") }
}

/// How long is left, as somebody would say it.
pub fn left(seconds: f64) -> String {
    let s = seconds.max(0.0);
    match s {
        s if s < 5.0 => "a few seconds left".into(),
        s if s < 57.5 => format!("about {:.0} s left", (s / 5.0).round() * 5.0),
        s if s < 3570.0 => format!("about {:.0} min left", (s / 60.0).round().max(1.0)),
        s => {
            let m = (s / 300.0).round() as u64 * 5;
            if m % 60 == 0 { format!("about {} h left", m / 60) } else { format!("about {} h {} min left", m / 60, m % 60) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str) -> Card {
        Card {
            id: id.into(),
            name: format!("Phone {id}"),
            state: State::Ready,
            wifi: false,
            battery: Some(84),
            charging: false,
            free: 23 << 30,
            open: false,
            screen: Standing::Closed,
            copies: vec![],
            note: None,
        }
    }

    fn copy(way: Way, done: f32, what: &str, left: &str) -> Copy {
        let bytes = 400 << 20;
        Copy { way, what: what.into(), bytes_done: (bytes as f32 * done) as u64, bytes, speed: 38 << 20, left: left.into() }
    }

    #[test]
    fn sizes_and_times_as_people_say_them() {
        let said: Vec<String> = [0, 512, 2048, 640 << 20, 5 << 30, 23 << 30, 1000 << 30].map(size).into();
        assert_eq!(said, ["0 bytes", "512 bytes", "2.0 KB", "640 MB", "5.0 GB", "23 GB", "1.0 TB"]);
        let said: Vec<String> = [2.0, 12.0, 54.0, 58.0, 130.0, 3600.0, 5000.0].map(left).into();
        assert_eq!(said, ["a few seconds left", "about 10 s left", "about 55 s left", "about 1 min left", "about 2 min left", "about 1 h left", "about 1 h 25 min left"]);
        let said: Vec<String> = [(172 << 20, 400 << 20), (400 << 20, 5 << 30), (4 << 30, 23 << 30), (0, 512), (5 << 30, 5 << 30)].map(|(d, a)| size_of(d, a)).into();
        assert_eq!(said, ["172 of 400 MB", "0.4 of 5.0 GB", "4 of 23 GB", "0 of 512 bytes", "5.0 of 5.0 GB"]);
    }

    #[test]
    fn everything_that_can_be_pressed_is_inside_and_apart() {
        let film = "a film with a very long name indeed, longer than the card is wide.mp4";
        let copies = vec![copy(Way::To, 0.4, film, "about 2 min left"), copy(Way::From, 0.1, film, "about 2 min left")];
        let long = "Galaxy A13 is full. a film with a very long name indeed.mp4 was not copied.".to_string();
        let view = View {
            cards: vec![
                card("1"),
                Card { open: true, screen: Standing::Open, copies: copies.clone(), ..card("2") },
                Card { open: true, note: Some(Note::Deleted(3)), ..card("3") },
                Card { open: true, note: Some(Note::Problem(long, true)), ..card("4") },
                Card { state: State::Asking, ..card("5") },
                Card { state: State::Away, open: true, ..card("6") },
            ],
            search: Search::None,
            moves: vec![],
            leaving: false,
        };
        let one = |copy: &Copy, over| Move { id: "2".into(), phone: "Phone 2".into(), copy: copy.clone(), over };
        let small = View { cards: vec![], search: Search::None, moves: vec![one(&copies[0], false), one(&copies[1], false), one(&copies[1], true)], leaving: false };
        for (dpi, view) in [96, 120, 144, 192, 240].into_iter().flat_map(|d| [(d, &view), (d, &small)]) {
            let look = Look::of(true, dpi);
            let s = draw(view, &look, &Hand::default(), None, None);
            for (i, a) in s.spots.iter().enumerate() {
                assert!(a.at.x >= 0.0 && a.at.y >= 0.0 && a.at.right() <= s.w as f32 && a.at.bottom() <= s.h as f32, "{a:?} is outside at {dpi}");
                assert!(!a.name.is_empty());
                for b in &s.spots[i + 1..] {
                    let apart = a.at.right() <= b.at.x || b.at.right() <= a.at.x || a.at.bottom() <= b.at.y || b.at.bottom() <= a.at.y;
                    let on_its_card = matches!(a.what, Do::Files(_) | Do::More);
                    assert!(apart || on_its_card, "{a:?} and {b:?} at {dpi}");
                }
            }
            let of = |f: fn(&Do) -> bool| s.spots.iter().filter(|s| f(&s.what)).count();
            assert_eq!(of(|d| matches!(d, Do::Stop(..))), 2);
            if !view.moves.is_empty() {
                assert_eq!((s.spots.len(), of(|d| *d == Do::More), of(|d| *d == Do::Hide)), (4, 1, 1));
                continue;
            }
            assert_eq!(of(|d| matches!(d, Do::Files(_))), 5, "not the one that asks");
            assert_eq!(of(|d| matches!(d, Do::Screen(_))), 4, "nor the one that is away");
            assert_eq!((of(|d| matches!(d, Do::Eject(_))), of(|d| matches!(d, Do::Undo(_))), of(|d| matches!(d, Do::Again(_)))), (4, 1, 1));
        }
    }

    /// Not a check: pictures of the panel to look at, into the folder that OADX_PICTURES names.
    #[test]
    #[ignore]
    fn pictures() {
        let to = std::path::PathBuf::from(std::env::var("OADX_PICTURES").expect("OADX_PICTURES"));
        let phone = |id: &str, name: &str| Card { name: name.into(), ..card(id) };
        let one = View { cards: vec![Card { charging: true, ..phone("1", "Galaxy A13") }], search: Search::None, moves: vec![], leaving: false };
        let many = View {
            cards: vec![
                Card { open: true, screen: Standing::Open, copies: vec![copy(Way::To, 0.42, "3 of 12 files", "about 2 min left")], charging: true, ..phone("1", "Galaxy A13") },
                Card { wifi: true, battery: Some(17), free: 5_000_000_000, open: true, screen: Standing::Opening, note: Some(Note::Deleted(3)), ..phone("2", "DOOGEE N55") },
                Card { battery: Some(8), free: 0, open: true, note: Some(Note::Problem("Redmi 9A is full. film é.mp4 was not copied.".into(), true)), ..phone("3", "Redmi 9A") },
                Card { state: State::Asking, battery: None, ..phone("4", "SM S921B") },
                Card { state: State::Away, open: true, ..phone("5", "小米 14 Ultra von Jörg 😀") },
                Card {
                    wifi: true,
                    battery: None,
                    open: true,
                    copies: vec![copy(Way::To, 0.9, "A film with a rather long name (2026).mp4", "a few seconds left"), copy(Way::From, 0.2, "film.mp4", "about 1 min left")],
                    ..phone("6", "A phone whose owner gave it a very long name")
                },
            ],
            search: Search::None,
            moves: vec![],
            leaving: false,
        };
        let empty = |search| View { cards: vec![], search, moves: vec![], leaving: false };
        let small = |moves| View { cards: vec![], search: Search::None, moves, leaving: false };
        let film = |over| Move {
            id: "1".into(),
            phone: "Galaxy A13".into(),
            copy: if over { copy(Way::To, 1.0, "12 files", "") } else { copy(Way::From, 0.43, "Holiday in Portugal.mp4", "about 10 s left") },
            over,
        };
        let other = Move { id: "2".into(), phone: "小米 14 Ultra von Jörg 😀".into(), copy: copy(Way::To, 0.08, "A film with a rather long name indeed (2026, uncut).mp4", "about 1 h 25 min left"), over: false };
        for (dark, theme) in [(true, "dark"), (false, "light")] {
            for (dpi, zoom) in [(96, "100"), (192, "200")] {
                let look = Look::of(dark, dpi);
                let three = View {
                    cards: vec![
                        Card { charging: true, screen: Standing::Open, ..phone("1", "Galaxy A13") },
                        Card { wifi: true, battery: Some(52), ..phone("2", "Galaxy S24") },
                        Card { state: State::Opening, battery: Some(31), ..phone("3", "Redmi 9A") },
                    ],
                    ..one.clone()
                };
                let views = [
                    ("one", &one),
                    ("three", &three),
                    ("many", &many),
                    ("none", &empty(Search::None)),
                    ("looking", &empty(Search::Looking)),
                    ("failed", &empty(Search::Failed)),
                    ("copying", &small(vec![film(false)])),
                    ("copied", &small(vec![film(true)])),
                    ("copying-two", &small(vec![film(false), other.clone()])),
                ];
                for (name, view) in views {
                    let hand = match name {
                        "one" => Hand { over: Some(Do::Files("1".into())), ..Default::default() },
                        "three" => Hand { over: Some(Do::Screen("2".into())), focus: Some(Do::Screen("3".into())), ..Default::default() },
                        "many" => Hand { over: Some(Do::Eject("1".into())), focus: Some(Do::Files("2".into())), ..Default::default() },
                        "copying" | "copied" => Hand::default(),
                        "copying-two" => Hand { over: Some(Do::Hide), down: Some(Do::Stop("2".into(), Way::To)), ..Default::default() },
                        _ => Hand { focus: Some(Do::Search), over: Some(Do::App), ..Default::default() },
                    };
                    let size = draw(view, &look, &hand, None, None);
                    let mut c = Canvas::new(size.w, size.h).unwrap();
                    c.clear(look.inks.ground);
                    let mut logo = super::super::panel::logo((logo_wide(view) * look.scale) as i32);
                    draw(view, &look, &hand, Some(&mut c), logo.as_mut());
                    bmp(&to.join(format!("{name}-{theme}-{zoom}.bmp")), &mut c);
                }
            }
        }
    }

    fn bmp(path: &std::path::Path, c: &mut Canvas) {
        let (w, h) = (c.w, c.h);
        let data: Vec<u8> = c.pixels().iter().flat_map(|p| p.to_le_bytes()).collect();
        let mut f = b"BM".to_vec();
        for v in [54 + data.len() as u32, 0, 54, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, data.len() as u32, 0, 0, 0, 0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        f.extend(data);
        std::fs::write(path, f).unwrap();
    }
}
