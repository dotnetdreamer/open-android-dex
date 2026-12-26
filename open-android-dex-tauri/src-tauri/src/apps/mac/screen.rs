//! What is a window of the phone's own screen's alone (doc/phone-screen.md).
//!
//! It is the same window as an app's (mod.rs), with one difference that
//! everything here comes from: nothing on the phone gets the window's size. The
//! phone's screen has a shape of its own, so the window has that shape, keeps it
//! while it is pulled at an edge or zoomed, and turns when the phone is turned.
//! And what is under the pointer is a touchscreen: the first button is a
//! finger, and a pinch on the trackpad is two.
//!
//! Places are in points from the top left of this Mac's first screen ([`At`]),
//! and always the picture's: the title bar is above it. AppKit counts up from
//! the bottom; [`at_of`] and [`rect_of`] stand between the two.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, Sel};
use objc2::{sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSEventPhase, NSScreen, NSWindow, NSWindowTitleVisibility};
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::CATransaction;

use super::super::game::engine::Finger;
use super::super::keys::code;
use super::super::link::{self, Host, Launcher, Link, Panel, Room, ScreenSpec, Surface};
use super::super::place::{place_for, At};
use super::super::{shape, wire};
use super::{
    activate, build, mods, on_main, parts, screen_under_pointer, video, with_window, AppView, Look, Parts, Shared, Window,
    BUTTON_PRIMARY, BUTTON_SECONDARY, BUTTON_TERTIARY, OPEN,
};

/// A phone's shape, until the phone has said its own.
const A_PHONE: (u32, u32) = (1080, 2340);
/// How long a window that was told no place waits for the phone to say its
/// shape. After that it shows itself in a usual one, with a line about what it
/// waits for: a click that nothing follows looks like a click that was missed.
const SHOW_ANYWAY: Duration = Duration::from_millis(600);
/// How long a picture of a new shape waits for the window to have that shape.
const READY_WAIT: Duration = Duration::from_millis(500);
/// How long the window has to stand still before the app hears where it is.
const STANDS_STILL: Duration = Duration::from_millis(300);
/// How long after the first picture of a turned phone the last one from before
/// is let go of, which lies under it: longer than any takes to be decoded.
const LAST_GOES: Duration = Duration::from_millis(500);
/// A picture this many pixels short of the window, or less, is shown one for
/// one in the middle of it: stretched over so few it would only be blurred.
const SPARE: i64 = 4;
/// Two places this near each other, in points, are the same one.
const NEAR: i32 = 4;
/// How much of a window's bar has to be on a screen for a hand to take hold of it, in points.
const HOLD: i32 = 80;
/// The least a window can be made: as wide as its bar's buttons need, and its
/// longer side long enough to be of use.
const LEAST_WIDE: f64 = 220.0;
const LEAST_LONG: f64 = 320.0;
/// From this width on the bar has room for more of the phone's name than a letter or two.
const NAME_FROM: f64 = 250.0;
/// A press this little beside the picture, full screen, was meant for its edge:
/// a finger that comes in from there is how the phone's own gestures begin.
const EDGE: f64 = 12.0;

/// More's entries for the phone itself. Its own edges give them too, but not
/// easily to a mouse. "Phone's own screen off" is not among them: only some can.
pub fn entries() -> [(&'static str, Sel); 3] {
    [
        ("Recent apps", sel!(showRecents:)),
        ("Notifications", sel!(showNotifications:)),
        ("Quick settings", sel!(showQuickSettings:)),
    ]
}

/// How the window stands. Main thread only.
pub struct Stand {
    /// Where it opens, as it was asked for ([`ScreenSpec`]).
    slot: u32,
    behind: bool,
    /// It was told no place: its first one is reckoned from the phone's shape.
    anywhere: bool,
    /// The free part of the screen it opens on.
    free: Cell<At>,
    /// It has come onto the screen.
    shown: Cell<bool>,
    /// The shape of its picture: the phone's screen, as that was held for it.
    shape: Cell<(u32, u32)>,
    /// How long the longer side of the picture is, in points, as the window was
    /// opened or pulled. A turn does not change it, so that a window which had
    /// no room for it lying down has it again standing up.
    long: Cell<f64>,
    /// As large as its screen lets it be: the green button with ⌥, a double
    /// click on the bar, or the Window menu.
    zoomed: Cell<bool>,
    /// The room its screen had for it then.
    zoomed_in: Cell<At>,
    /// Where it was before it was zoomed, and before the phone was last turned.
    unzoomed: Cell<Option<At>>,
    unturned: Cell<Option<Before>>,
    /// It is being placed from here: what AppKit then says of its moves is no hand's doing.
    placing: Cell<bool>,
    /// Counts its moves, so that only the last of them is told.
    moves: Cell<u64>,
    /// Where the finger was last, on the phone.
    finger: Cell<(u16, u16)>,
    /// Scrolling that has not come to a whole pixel of the phone's yet.
    scrolled: Cell<(f64, f64)>,
    pinch: Cell<Option<Pinch>>,
    /// The mouse's buttons that went down for game controls (apps/game): theirs until they are let go.
    for_game: Cell<u8>,
    /// The phone's own panel is dark while its screen goes on here, or is not. None where it cannot be.
    dark: Cell<Option<bool>>,
    /// How things stand with the launcher on the phone, which hands files over. None until it is known.
    launcher: Cell<Option<Launcher>>,
    /// How often the phone was turned.
    turns: Cell<u64>,
}

/// Where the window was before the phone was turned, to have it there again.
#[derive(Clone, Copy)]
struct Before {
    at: At,
    /// Where the turn put it. If it is there no more, somebody moved it since, and it stays about there.
    then: At,
}

impl Stand {
    fn new(spec: &ScreenSpec) -> Stand {
        Stand {
            slot: spec.slot,
            behind: spec.behind,
            anywhere: spec.at.is_none(),
            free: Cell::new(At::default()),
            shown: Cell::new(false),
            shape: Cell::new(A_PHONE),
            long: Cell::new(0.0),
            zoomed: Cell::new(false),
            zoomed_in: Cell::new(At::default()),
            unzoomed: Cell::new(None),
            unturned: Cell::new(None),
            placing: Cell::new(false),
            moves: Cell::new(0),
            finger: Cell::new((0, 0)),
            scrolled: Cell::new((0.0, 0.0)),
            pinch: Cell::new(None),
            for_game: Cell::new(0),
            dark: Cell::new(None),
            launcher: Cell::new(None),
            turns: Cell::new(0),
        }
    }
}

/// Open a window of the phone's own screen; it runs until it is closed. It
/// comes onto the screen once the phone has said its shape, or at once where it
/// was told its place.
pub fn open(spec: ScreenSpec, host: Arc<dyn Host>) -> Result<Arc<Window>, String> {
    video::warm_up();
    let (link, out) = Link::new(spec.clicked, host);
    let shared = Arc::new(Shared::new(link, spec.id, &spec.name, "", false, spec.game.clone(), Some(Mutex::new(Room::default()))));
    if let Some(g) = &shared.game {
        g.attach(shared.link.clone(), shared.clone());
    }
    let look = Look {
        id: spec.id,
        label: spec.name.clone(),
        subtitle: link::way_line("", spec.via),
        waiting: format!("Connecting to {}…", if spec.name.is_empty() { "your phone" } else { &spec.name }),
        icon_png: spec.icon_png.clone(),
    };
    {
        let shared = shared.clone();
        let (stand, at, room) = (Stand::new(&spec), spec.at, spec.room);
        on_main(move |mtm| make(mtm, &look, stand, at, room, &shared))?;
    }
    link::start_screen(shared.link.clone(), shared.clone(), &spec, out);
    Ok(Arc::new(Window { id: spec.id, pkg: String::new(), label: spec.name, linux: None, shared }))
}

/// The window, made and placed: `at` where it is told, else in the middle of
/// `room`, or of what the pointer's screen has free.
fn make(mtm: MainThreadMarker, look: &Look, stand: Stand, at: Option<At>, room: Option<At>, shared: &Arc<Shared>) {
    let high = first_screen_height(mtm);
    let screen = at.or(room).and_then(|a| screen_at(a, high, mtm)).or_else(|| screen_under_pointer(mtm));
    let free = room.filter(|_| at.is_none()).or_else(|| screen.as_ref().map(|s| at_of(s.visibleFrame(), high)));
    let free = free.unwrap_or(At { x: 0, y: 25, w: 1440, h: 875 });
    stand.free.set(free);
    let (window, view) = build(mtm, look, NSSize::new(360.0, 780.0), shared, Some(stand));
    let Some(st) = view.stand() else { return };
    let bar = bar_of(&window);
    let under = under_bar(free, bar);
    let place = match at {
        // What is told is the place of a window that was here, in the shape its phone had then.
        Some(at) => {
            st.shape.set((at.w.max(1) as u32, at.h.max(1) as u32));
            st.long.set(at.w.max(at.h) as f64);
            about(at, st.long.get(), st.shape.get(), under)
        }
        None => place_for(free, A_PHONE, st.slot, bar),
    };
    if at.is_none() {
        st.long.set(place.w.max(place.h) as f64);
    }
    view.put(&window, place, false);
    let either = room_for_either(at, free, bar, screen.as_ref().map_or(2.0, |s| s.backingScaleFactor()));
    if let Some(room) = &shared.room {
        let fps = screen.as_deref().map_or(60, rate_of);
        *room.lock().unwrap() = Room { w: either.0, h: either.1, turned: either, fps };
    }
    OPEN.with(|o| o.borrow_mut().insert(look.id, Parts { window, view: view.clone() }));
    super::watch_the_session();
    if at.is_some() {
        view.show();
    } else {
        later(look.id, SHOW_ANYWAY, |_, v| v.show());
    }
}

impl Shared {
    /// The picture is about to come in another size, and in another shape if
    /// the phone was turned. This thread, which brings it, waits until the
    /// window is ready: shown sooner, it would be squeezed into the last one's shape.
    pub(super) fn make_ready(&self, coded: (u32, u32), content: (u32, u32)) {
        let (tx, rx) = mpsc::channel::<()>();
        // Whichever comes first: the main thread at it, or this giving up on
        // it. The new pictures get a layer of their own only while none of them
        // can be in the last one's already.
        let begun = Arc::new(AtomicBool::new(false));
        let starting = begun.clone();
        with_window(self.id, move |_, v| {
            v.take_picture(coded, content, !starting.swap(true, Ordering::SeqCst));
            let _ = tx.send(());
        });
        if rx.recv_timeout(READY_WAIT) == Err(mpsc::RecvTimeoutError::Timeout) && begun.swap(true, Ordering::SeqCst) {
            let _ = rx.recv();
        }
    }
}

impl AppView {
    /// How the window stands, if it is one of the phone's screen.
    pub(super) fn stand(&self) -> Option<&Stand> {
        self.ivars().screen.as_ref()
    }

    /// The shape of the picture here, in a window of the phone's screen: that screen's.
    pub(super) fn shape_of_phone(&self) -> Option<(u32, u32)> {
        self.stand().map(|st| st.shape.get())
    }

    // ── where it is, and its shape ──

    /// The window onto the screen: in front with the keyboard, unless it comes back by itself.
    fn show(&self) {
        let (Some(st), Some(window)) = (self.stand(), self.window()) else { return };
        if st.shown.replace(true) {
            return;
        }
        if st.behind {
            window.orderFront(None);
        } else {
            window.makeKeyAndOrderFront(None);
            activate(self.mtm());
        }
    }

    /// The phone said how its screen is held. A window that has shown nothing
    /// of it yet takes that shape at once; one that has, with the first picture
    /// of that shape ([`take_picture`](Self::take_picture)).
    pub(super) fn phone_is(&self, shape: (u32, u32)) {
        let (Some(st), Some(window)) = (self.stand(), self.window()) else { return };
        if self.ivars().shared.link.is_live() {
            return;
        }
        if st.anywhere {
            st.shape.set(shape);
            let bar = bar_of(&window);
            let place = place_for(st.free.get(), shape, st.slot, bar);
            st.long.set(sharp(place.w.max(place.h) as f64, shape, self.ivars().shared.scale()));
            self.put(&window, about(place, st.long.get(), shape, under_bar(st.free.get(), bar)), false);
        } else {
            self.turn_to(&window, shape);
        }
        self.reckon_room();
        self.show();
    }

    /// The next picture is `content` pixels big in one of `coded`: the window
    /// takes its shape, if the phone was turned, and its size to the pixel.
    fn take_picture(&self, coded: (u32, u32), content: (u32, u32), anew: bool) {
        let ui = self.ivars();
        let (Some(st), Some(window)) = (self.stand(), self.window()) else { return };
        // As the phone said it, which it does ahead of each picture of a new
        // shape. The picture's own is that but for whole pixels, and for the
        // sides an encoder takes: a smaller one may be off by a dozen of them.
        let shape = ui.shared.link.screen().map_or(content, |s| s.shape());
        // One step on the screen: the window, and what is in it.
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let turned = !shape::same_shape(st.shape.get(), shape);
        let last = (turned && anew && ui.shared.link.is_live()).then(|| self.picture_anew(&window));
        *ui.shared.picture.lock().unwrap() = (coded, content);
        if turned {
            self.turn_to(&window, shape);
        }
        self.fit_to_picture(&window);
        self.lay_out_picture();
        if let Some((layer, was)) = last {
            // Where it was on the screen, whatever the window around it does.
            let clip = self.on_the_screen(&window, NSRect::ZERO).origin;
            layer.setFrame(NSRect::new(NSPoint::new(was.origin.x - clip.x, was.origin.y - clip.y), was.size));
            *ui.last_picture.borrow_mut() = Some(layer);
            st.turns.set(st.turns.get() + 1);
        }
        CATransaction::commit();
        self.reckon_room();
    }

    /// The pictures from now on in a layer of their own, over the one with the
    /// last picture, which comes back with its place on the screen: until the
    /// first new one is there it stays where it is, rather than be squeezed
    /// into another shape or leave the window black.
    fn picture_anew(&self, window: &NSWindow) -> (Retained<AVSampleBufferDisplayLayer>, NSRect) {
        let ui = self.ivars();
        self.forget_last();
        let next = video::new_layer();
        let was = self.on_the_screen(window, ui.picture.borrow().frame());
        ui.clip.addSublayer(&next);
        ui.shared.feed.lock().unwrap().set_layer(Some(video::Layer(next.clone())));
        ui.shared.turned.store(true, Ordering::SeqCst);
        (ui.picture.replace(next), was)
    }

    /// Where a part of the clip is on the screen, as AppKit counts there.
    fn on_the_screen(&self, window: &NSWindow, part: NSRect) -> NSRect {
        let clip = self.ivars().clip.frame().origin;
        let in_view = NSRect::new(NSPoint::new(clip.x + part.origin.x, clip.y + part.origin.y), part.size);
        window.convertRectToScreen(self.convertRect_toView(in_view, None))
    }

    /// The first picture since the phone was turned is on its way to the glass: the last from before goes.
    pub(super) fn last_goes(&self) {
        let turn = self.stand().map(|st| st.turns.get());
        later(self.ivars().shared.id, LAST_GOES, move |_, v| {
            // Unless the phone was turned again: another one lies there now.
            if v.stand().map(|st| st.turns.get()) == turn {
                v.forget_last();
            }
        });
    }

    fn forget_last(&self) {
        if let Some(layer) = self.ivars().last_picture.take() {
            layer.removeFromSuperlayer();
        }
    }

    /// The phone's screen has this shape now, and so has the window. Full
    /// screen only the picture changes; the window follows when it is out of
    /// there ([`left_full_screen`](Self::left_full_screen)).
    fn turn_to(&self, window: &NSWindow, shape: (u32, u32)) {
        let Some(st) = self.stand() else { return };
        let was = st.shape.replace(shape);
        if !shape::same_shape(was, shape) && !self.ivars().full_screen.get() {
            self.turn(window, false);
        }
    }

    /// The window turned as the phone was: about where it is, as long as it was
    /// before, as far as its screen has room, and where it was before if the
    /// phone is turned back.
    fn turn(&self, window: &NSWindow, slide: bool) {
        let Some(st) = self.stand() else { return };
        let (now, shape, room) = (self.at(window), st.shape.get(), self.room_here(window));
        let to = if st.zoomed.get() {
            st.zoomed_in.set(room);
            largest(now, shape, room)
        } else {
            match st.unturned.take() {
                Some(b) if has_shape(b.at, shape) && near(b.then, now) && self.within_reach(window, b.at) => b.at,
                _ => about(now, st.long.get(), shape, room),
            }
        };
        st.unturned.set(Some(Before { at: now, then: to }));
        self.put(window, to, slide);
        self.stands();
    }

    /// The phone is turned already, and the picture here is still the one from
    /// before: what is pressed on that would land somewhere else on the phone.
    fn is_turning(&self) -> bool {
        let now = self.ivars().shared.link.screen().map(|s| s.shape());
        self.stand().zip(now).is_some_and(|(st, now)| !shape::same_shape(now, st.shape.get()))
    }

    fn fit_to_picture(&self, window: &NSWindow) {
        if self.ivars().full_screen.get() || window.inLiveResize() {
            return;
        }
        let now = self.at(window);
        let to = self.fitted(now);
        if to != now {
            self.put(window, to, false);
        }
    }

    /// A window at `at`, fitted to the picture there is.
    fn fitted(&self, at: At) -> At {
        let shared = &self.ivars().shared;
        let content = shared.picture.lock().unwrap().1;
        self.shape_of_phone().map_or(at, |phone| fitted(at, phone, content, shared.scale()))
    }

    /// The window with its picture at `at`: pulled at an edge from there, it keeps that picture's shape.
    fn put(&self, window: &NSWindow, at: At, slide: bool) {
        let Some(st) = self.stand() else { return };
        self.keep_shape(window);
        let frame = window.frameRectForContentRect(rect_of(at, first_screen_height(self.mtm())));
        st.placing.set(true);
        window.setFrame_display_animate(frame, true, slide);
        st.placing.set(false);
    }

    fn keep_shape(&self, window: &NSWindow) {
        let Some(st) = self.stand() else { return };
        let (w, h) = st.shape.get();
        window.setContentAspectRatio(NSSize::new(w as f64, h as f64));
        window.setContentMinSize(least((w, h)));
    }

    /// Where its picture is.
    fn at(&self, window: &NSWindow) -> At {
        at_of(window.contentRectForFrameRect(window.frame()), first_screen_height(self.mtm()))
    }

    /// The room for a picture on the screen the window is on: what that has free, less the bar.
    fn room_here(&self, window: &NSWindow) -> At {
        let Some(st) = self.stand() else { return At::default() };
        let high = first_screen_height(self.mtm());
        // Not on any screen yet, it is placed for the one it will be on.
        let here = window.screen().filter(|_| st.shown.get()).map(|s| at_of(s.visibleFrame(), high));
        under_bar(here.unwrap_or(st.free.get()), bar_of(window))
    }

    /// Whether the picture at `at` is a window that can be seen and moved, on the screens there are now.
    fn within_reach(&self, window: &NSWindow, at: At) -> bool {
        let high = first_screen_height(self.mtm());
        let free: Vec<At> = NSScreen::screens(self.mtm()).iter().map(|s| at_of(s.visibleFrame(), high)).collect();
        within_reach(at, bar_of(window), &free)
    }

    /// The room for the picture in this Mac's pixels, as it is and as it would
    /// be with the phone turned, kept for the link, which asks from threads of
    /// its own. Until the phone has said its shape it stays what it opened with.
    pub(super) fn reckon_room(&self) {
        let ui = self.ivars();
        let (Some(st), Some(window), Some(told)) = (self.stand(), self.window(), &ui.shared.room) else { return };
        if ui.shared.link.screen().is_none() {
            return;
        }
        let scale = ui.shared.scale();
        let px = |w: f64, h: f64| ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32);
        let size = self.bounds().size;
        let (w, h) = asked_for(px(size.width, size.height), ui.shared.picture.lock().unwrap().1);
        let turned = if ui.full_screen.get() {
            (w, h)
        } else {
            let (sw, sh) = st.shape.get();
            let (now, room) = (self.at(&window), self.room_here(&window));
            let to = if st.zoomed.get() { largest(now, (sh, sw), room) } else { about(now, st.long.get(), (sh, sw), room) };
            px(to.w as f64, to.h as f64)
        };
        let fps = window.screen().as_deref().map_or(60, rate_of);
        *told.lock().unwrap() = Room { w, h, turned, fps };
    }

    /// The phone's name goes from a bar that is too narrow for it.
    pub(super) fn name_fits(&self) {
        let (Some(_), Some(window)) = (self.stand(), self.window()) else { return };
        let fits = self.bounds().size.width >= NAME_FROM;
        let name = if fits { NSWindowTitleVisibility::Visible } else { NSWindowTitleVisibility::Hidden };
        if window.titleVisibility() != name {
            window.setTitleVisibility(name);
        }
    }

    /// Pulled at an edge, or given a size by macOS itself (its tiles): that is
    /// how large its picture is from now on, however the phone is held.
    pub(super) fn pulled(&self) {
        let (Some(st), Some(window)) = (self.stand(), self.window()) else { return };
        if st.placing.get() || !st.shown.get() || self.ivars().full_screen.get() {
            return;
        }
        if st.zoomed.get() && NSEvent::pressedMouseButtons() & 1 == 0 {
            // No hand's doing. It may be another screen it is on, or its own at another size, and
            // it is zoomed all the same: that is seen once everything there has found its place.
            return self.stands();
        }
        self.takes_size(&window);
    }

    /// As large as the window is now, its picture is from now on.
    fn takes_size(&self, window: &NSWindow) {
        let Some(st) = self.stand() else { return };
        let now = self.at(window);
        let (w, h) = shape::fit_shape(st.shape.get(), (now.w as f64, now.h as f64));
        // A hand cannot make it smaller than its least size; a tile might.
        let least = least(st.shape.get());
        st.long.set(w.max(h).max(least.width.max(least.height)));
        st.zoomed.set(false);
        st.unturned.set(None);
        self.fit_to_picture(window);
        self.reckon_room();
        self.stands();
    }

    /// Moved by the hand on its bar, or by macOS.
    pub(super) fn moved(&self) {
        let Some(st) = self.stand() else { return };
        if st.placing.get() || !st.shown.get() || self.ivars().full_screen.get() {
            return;
        }
        if st.zoomed.get() {
            // As large as it was zoomed, it is an ordinary window again.
            return self.pulled();
        }
        self.stands();
    }

    /// Once the window stands still, the app hears where, for the phone's next
    /// one to open there, and the phone what room it has, on another screen
    /// perhaps. Before that it is made right where macOS's idea of it was
    /// another: a half of the screen is a place to fit into in the phone's
    /// shape, and a screen that is smaller than the last one, too. On a larger
    /// one it has its size back. A zoomed one is zoomed on whichever it is on.
    fn stands(&self) {
        let Some(st) = self.stand() else { return };
        let n = st.moves.get() + 1;
        st.moves.set(n);
        later(self.ivars().shared.id, STANDS_STILL, move |w, v| {
            let Some(st) = v.stand().filter(|st| st.moves.get() == n) else { return };
            if !(v.ivars().full_screen.get() || w.inLiveResize()) {
                let (now, shape, room) = (v.at(w), st.shape.get(), v.room_here(w));
                if st.zoomed.get() {
                    let to = largest(now, shape, room);
                    if st.zoomed_in.replace(room) != room {
                        v.put(w, to, true);
                    } else if !near(now, to) {
                        // Its screen is the same: macOS gave it another place there, as a tile. An ordinary window again.
                        return v.takes_size(w);
                    }
                } else {
                    let to = v.fitted(about(now, st.long.get(), shape, room));
                    if !has_shape(now, shape) || (to.w - now.w).abs().max((to.h - now.h).abs()) > NEAR {
                        v.put(w, to, true);
                    }
                }
            }
            v.reckon_room();
            let shared = &v.ivars().shared;
            shared.ask_size();
            if let Some(at) = v.place() {
                shared.link.host().moved(at);
            }
        });
    }

    /// Where the picture is, if the window stands somewhere the next one can
    /// open: not minimised, zoomed or full screen.
    pub(super) fn place(&self) -> Option<At> {
        let (st, window) = (self.stand()?, self.window()?);
        let out = !st.shown.get() || st.zoomed.get() || window.isMiniaturized() || self.ivars().full_screen.get();
        (!out).then(|| self.at(&window))
    }

    /// The green button with ⌥, a double click on the bar, the Window menu: as
    /// large as its screen lets a picture of that shape be, and back.
    pub(super) fn switch_zoom(&self, window: &NSWindow) {
        let Some(st) = self.stand() else { return };
        let (now, shape, room) = (self.at(window), st.shape.get(), self.room_here(window));
        st.unturned.set(None);
        let to = if !st.zoomed.get() {
            st.unzoomed.set(Some(now));
            st.zoomed_in.set(room);
            largest(now, shape, room)
        } else {
            let was = st.unzoomed.take().unwrap_or(now);
            if has_shape(was, shape) && self.within_reach(window, was) {
                was
            } else {
                // The phone was turned meanwhile, or the screen has gone: about
                // where it was, and just there once the phone is turned back.
                let to = about(was, st.long.get(), shape, room);
                st.unturned.set(Some(Before { at: was, then: to }));
                to
            }
        };
        st.zoomed.set(!st.zoomed.get());
        self.put(window, to, true);
        self.reckon_room();
        self.stands();
    }

    /// How large the window may become as it is pulled at an edge: no larger than its screen has room for.
    pub(super) fn no_larger(&self, window: &NSWindow, frame: NSSize) -> NSSize {
        let Some(st) = self.stand() else { return frame };
        if self.ivars().full_screen.get() {
            return frame;
        }
        let (bar, room) = (bar_of(window) as f64, self.room_here(window));
        if frame.width <= room.w as f64 && frame.height - bar <= room.h as f64 {
            return frame;
        }
        let (w, h) = shape::fit_shape(st.shape.get(), (room.w as f64, room.h as f64));
        NSSize::new(w.round(), h.round() + bar)
    }

    /// Going full screen it fills the screen, whatever the phone's shape: what is beside the picture is black.
    pub(super) fn goes_full_screen(&self) {
        if let (Some(_), Some(window)) = (self.stand(), self.window()) {
            // Any size, a point at a time: what AppKit takes instead of a shape to keep.
            window.setContentResizeIncrements(NSSize::new(1.0, 1.0));
        }
    }

    /// Leaving full screen AppKit gives it back the size it had, which is no hand's doing either.
    pub(super) fn leaves_full_screen(&self, leaves: bool) {
        if let Some(st) = self.stand() {
            st.placing.set(leaves);
        }
    }

    /// Out of full screen it has a shape to keep again: another one than it had, if the phone was turned meanwhile.
    pub(super) fn left_full_screen(&self) {
        let (Some(st), Some(window)) = (self.stand(), self.window()) else { return };
        st.placing.set(false);
        if has_shape(self.at(&window), st.shape.get()) {
            self.keep_shape(&window);
            self.stands();
        } else {
            self.turn(&window, true);
        }
        self.reckon_room();
    }

    // ── the hand on it ──

    /// What is pressed or typed now reaches the phone as it was meant: the
    /// phone answers, and what is on the glass here is what it shows. While the
    /// window waits for it, its first picture included, nothing is begun: all
    /// of it would be carried out at once when the phone answers, on whatever it
    /// shows by then ([`Link::waits`]). An app's window has no such state.
    pub(super) fn answers(&self) -> bool {
        let link = &self.ivars().shared.link;
        self.stand().is_none() || (link.is_live() && !link.waits())
    }

    /// The phone does not answer: a line over its last picture says so, and
    /// what is held on it is let go. Not if it has answered since this was on
    /// its way here: that was said already, and the line would stay.
    pub(super) fn phone_is_away(&self) {
        let shared = &self.ivars().shared;
        if self.stand().is_none() || !shared.link.waits() {
            return;
        }
        let phone = shared.label();
        self.say(Some(&format!("Waiting for {}…", if phone.is_empty() { "your phone" } else { &phone })));
        self.let_go();
    }

    /// Its first picture is there, or it answers again: nothing is said over
    /// it any more. What was copied on this Mac while the window waited could
    /// not go to the phone, and does now, as if the window came to the front.
    pub(super) fn phone_is_back(&self) {
        self.say(None);
        let shared = &self.ivars().shared;
        if self.stand().is_some() && shared.front.load(Ordering::SeqCst) {
            shared.link.in_front();
        }
    }

    /// What is held on the phone is let go, which is the first it hears if it
    /// answers again, and a hand that still holds here has to press anew.
    fn let_go(&self) {
        let ui = self.ivars();
        let Some(st) = self.stand() else { return };
        let link = &ui.shared.link;
        // What is held for game controls they let go of themselves (game::Session::blur).
        let held = ui.buttons.replace(0) & !st.for_game.replace(0);
        if held & BUTTON_PRIMARY != 0 {
            let (x, y) = st.finger.get();
            link.send(wire::pointer(0, x, y, 0));
        }
        for (bit, key) in [(BUTTON_SECONDARY, code::BACK), (BUTTON_TERTIARY, code::HOME)] {
            if held & bit != 0 {
                link.send(wire::key(false, 0, key, 0));
            }
        }
        for (_, key) in ui.keys_down.borrow_mut().drain() {
            link.send(wire::key(false, 0, key, 0));
        }
        self.let_go_of_pinch();
    }

    /// A button of the mouse, as it goes down or is let go, is the phone's own
    /// screen's ([`touch`](Self::touch)): not while the controls of the game
    /// there are on, which have it as in an app's window (mod.rs, "game
    /// controls"), and it is theirs until it is let go, also where they went off meanwhile.
    pub(super) fn is_for_phone(&self, bit: u8, down: bool) -> bool {
        let Some(st) = self.stand() else { return false };
        let was = st.for_game.get();
        let theirs = if down { self.game_on().is_some() } else { was & bit != 0 };
        st.for_game.set(if down && theirs { was | bit } else { was & !bit });
        !theirs
    }

    /// The mouse's finger is on the phone.
    pub(super) fn finger_is_down(&self) -> bool {
        self.stand().is_some_and(|st| self.ivars().buttons.get() & !st.for_game.get() & BUTTON_PRIMARY != 0)
    }

    /// A button on the picture, or at its edge: the first is a finger, the right
    /// one Back and the middle one Home. Beside it, full screen, there is no phone.
    pub(super) fn touch(&self, event: &NSEvent, bit: u8, down: bool) {
        let ui = self.ivars();
        if down {
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            let r = ui.clip.frame();
            let beside = |v: f64, from: f64, long: f64| (from - v).max(v - from - long);
            let off = beside(p.x, r.origin.x, r.size.width).max(beside(p.y, r.origin.y, r.size.height));
            if off > EDGE || self.is_turning() || !self.answers() {
                return;
            }
            ui.caret.set(p);
            ui.buttons.set(ui.buttons.get() | bit);
        } else {
            if ui.buttons.get() & bit == 0 {
                return;
            }
            ui.buttons.set(ui.buttons.get() & !bit);
        }
        match bit {
            BUTTON_PRIMARY => self.finger(event),
            BUTTON_SECONDARY => ui.shared.link.send(wire::key(down, 0, code::BACK, 0)),
            _ => ui.shared.link.send(wire::key(down, 0, code::HOME, 0)),
        }
    }

    /// The finger where the pointer is, down or just let go. With Control or ⌘
    /// held the phone puts a second one opposite, for zooming.
    pub(super) fn finger(&self, event: &NSEvent) {
        let Some(st) = self.stand() else { return };
        let (x, y) = self.on_display(event);
        let held = self.ivars().buttons.get() & BUTTON_PRIMARY;
        st.finger.set((x, y));
        self.ivars().shared.link.send(wire::pointer(held, x, y, mods(event).meta()));
    }

    /// The wheel by its notches; a trackpad by what it moved, so that what is
    /// on the phone stays under the fingers as it does everywhere on a Mac.
    pub(super) fn scroll_phone(&self, event: &NSEvent) {
        let ui = self.ivars();
        let Some(st) = self.stand() else { return };
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        if !self.on_picture(p) || self.is_turning() || !self.answers() {
            return;
        }
        let (dx, dy) = (-event.scrollingDeltaX(), event.scrollingDeltaY());
        let (h, v) = if !event.hasPreciseScrollingDeltas() {
            (dx, dy)
        } else {
            let Some(screen) = ui.shared.link.screen() else { return };
            if event.phase().contains(NSEventPhase::Began) {
                st.scrolled.set((0.0, 0.0));
            }
            let per_point = screen.w as f64 / ui.clip.frame().size.width.max(1.0);
            let left = st.scrolled.get();
            let (x, left_x) = whole(left.0 + dx * per_point);
            let (y, left_y) = whole(left.1 + dy * per_point);
            st.scrolled.set((left_x, left_y));
            (notches(x, screen.dpi), notches(y, screen.dpi))
        };
        if h == 0.0 && v == 0.0 {
            return;
        }
        let (x, y) = self.on_display(event);
        ui.shared.link.send(wire::scroll(x, y, h as f32, v as f32, mods(event).meta()));
    }

    /// A pinch on the trackpad: two fingers on the phone, around the pointer.
    pub(super) fn pinch(&self, event: &NSEvent) {
        let ui = self.ivars();
        let Some(st) = self.stand() else { return };
        // Game controls have the phone's fingers while they are on, and lifted these as they came on.
        if self.game_on().is_some() {
            st.pinch.set(None);
            return;
        }
        if event.phase().intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
            self.let_go_of_pinch();
            return;
        }
        let by = event.magnification();
        let Some(screen) = ui.shared.link.screen() else { return };
        let pinch = match st.pinch.get() {
            Some(p) => p.by(by),
            // It begins once it says which way it goes, and never beside a finger that is down.
            None if by == 0.0 || ui.buttons.get() != 0 => return,
            None => {
                let p = self.convertPoint_fromView(event.locationInWindow(), None);
                if !self.on_picture(p) || self.is_turning() || !self.answers() {
                    return;
                }
                Pinch::begin(self.at_display(p), screen, by > 0.0)
            }
        };
        st.pinch.set(Some(pinch));
        ui.shared.link.send(wire::touch(&pinch.fingers(screen)));
    }

    /// Its two fingers, if they are down, are not any more.
    pub(super) fn let_go_of_pinch(&self) {
        if self.stand().is_some_and(|st| st.pinch.take().is_some()) {
            self.ivars().shared.link.send(wire::touch(&[]));
        }
    }

    /// A button of the bar or an entry of More for the phone itself.
    pub(super) fn press_key(&self, key: u16) {
        if self.answers() {
            self.ivars().shared.link.press(key, 0);
        }
    }

    pub(super) fn pull_down(&self, which: Panel) {
        if self.answers() {
            self.ivars().shared.link.panel(which);
        }
    }

    /// The phone said whether its own panel is dark, and whether it can be while its screen goes on here.
    pub(super) fn panel_is(&self, dark: bool, can: bool) {
        if let Some(st) = self.stand() {
            st.dark.set(can.then_some(dark));
        }
    }

    pub(super) fn panel_dark(&self) -> Option<bool> {
        self.stand().and_then(|st| st.dark.get())
    }

    pub(super) fn launcher_is(&self, state: Launcher) {
        if let Some(st) = self.stand() {
            st.launcher.set(Some(state));
        }
    }

    /// Files can neither go to an app nor come out of one yet, and setting it up is all that is missing.
    pub(super) fn files_want_launcher(&self) -> bool {
        self.stand().is_some_and(|st| st.launcher.get() == Some(Launcher::Missing))
    }

    /// More's "Phone's own screen off", and on again. The phone says once it is.
    pub(super) fn switch_panel(&self) {
        if let Some(dark) = self.panel_dark() {
            self.ivars().shared.link.dark(!dark);
        }
    }
}

/// Where window `id`'s picture is ([`AppView::place`]), from any thread.
pub fn place_of(id: u64) -> Option<At> {
    dispatch2::run_on_main(move |_| parts(id).and_then(|(_, v)| v.place()))
}

/// Where a picture of `content` goes in a view of `view`, both in pixels: x and
/// y from the top left, width, height. One for one in the middle where it all
/// but fills it (the phone's may be a pixel larger than the room it was told),
/// else as large as fits, and over the last pixels too where that leaves no
/// more. As large as fits it has the shape of the `phone`'s screen: all of that
/// is in it, however an encoder that takes only less had it squeezed.
pub fn picture_in(content: (u32, u32), phone: (u32, u32), view: (u32, u32)) -> (i32, i32, u32, u32) {
    let ((cw, ch), (vw, vh)) = (content, view);
    let (beside, below) = (vw as i64 - cw as i64, vh as i64 - ch as i64);
    if cw > 0 && ch > 0 && (-1..=SPARE).contains(&beside.min(below)) {
        return ((beside.max(0) / 2) as i32, (below.max(0) / 2) as i32, cw, ch);
    }
    let placed = if cw > 0 && ch > 0 { shape::place(phone.0, phone.1, vw, vh) } else { (0, 0, vw, vh) };
    if [vw - placed.2, vh - placed.3].iter().all(|over| *over as i64 <= SPARE) {
        return (0, 0, vw, vh);
    }
    placed
}

/// The picture is whole pixels and the window whole points: where one is a
/// pixel or two off the other, the window takes the picture's size, which is
/// then shown one for one with nothing beside it. Of an odd number of pixels
/// the last goes under the window's edge: nobody misses it there, where room
/// left for it would be a black line down a white page.
///
/// Not a picture the phone's encoder got made smaller, each side by itself:
/// the window would lose its shape to that, a little more each time.
fn fitted(at: At, phone: (u32, u32), content: (u32, u32), scale: f64) -> At {
    let (cw, ch) = content;
    let to = At { w: (cw as f64 / scale).floor() as i32, h: (ch as f64 / scale).floor() as i32, ..at };
    let as_it_is = shape::shown_by_phone(phone, (cw.next_multiple_of(2), ch.next_multiple_of(2))) == content;
    if as_it_is && near(at, to) { to } else { at }
}

/// The room in this Mac's pixels until the phone says how it is held: what a
/// window of either shape would have, whether it is told a place (`at`) or finds
/// one in what is `free`. The first picture is then the right size whichever it is.
fn room_for_either(at: Option<At>, free: At, bar: i32, scale: f64) -> (u32, u32) {
    let most = match at {
        Some(at) => {
            let (long, under) = (at.w.max(at.h), under_bar(free, bar));
            (long.min(under.w), long.min(under.h))
        }
        None => {
            let most = place_for(free, (free.w.max(1) as u32, free.h.max(1) as u32), 0, bar);
            (most.w, most.h)
        }
    };
    let px = |points: i32| (points as f64 * scale).round() as u32;
    (px(most.0), px(most.1))
}

/// The room a window of `view` tells the phone, in pixels: its own, or that of
/// the picture it has where it was fitted to that ([`fitted`]),
/// whose sides are even as an encoder wants them. Told a line less, the phone
/// would make the next picture smaller, the window would follow, and so on.
fn asked_for(view: (u32, u32), content: (u32, u32)) -> (u32, u32) {
    let fitted = |view: u32, content: u32| content.checked_sub(view).is_some_and(|over| over <= 1);
    if fitted(view.0, content.0) && fitted(view.1, content.1) {
        (content.0.next_multiple_of(2), content.1.next_multiple_of(2))
    } else {
        view
    }
}

// ── a pinch ──

/// Two fingers a pinch on the trackpad puts on the phone, one above the other
/// or, on a phone lying down, beside: along the longer side there is most room
/// for them. In the phone's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pinch {
    x: f64,
    y: f64,
    /// How far each finger is from the middle between them.
    half: f64,
}

impl Pinch {
    /// Android sees two fingers as a pinch from 27 mm between them on (170 dp).
    /// So one that opens begins a little wider than that, and one that closes
    /// with as much room to close as the screen has.
    fn begin(at: (u16, u16), screen: link::Screen, opens: bool) -> Pinch {
        let dp = screen.dpi.max(80) as f64 / 160.0;
        let (w, h) = (screen.w as f64, screen.h as f64);
        // Neither finger begins at an edge, where the phone's own gestures do.
        let edge = 48.0 * dp;
        let half = (if opens { 100.0 } else { 240.0 } * dp).min(w.max(h) / 2.0 - edge).max(1.0);
        let inside = |v: f64, side: f64, need: f64| v.min(side - edge - need).max(edge + need);
        let (nx, ny) = if w > h { (half, 0.0) } else { (0.0, half) };
        Pinch { x: inside(at.0 as f64, w, nx), y: inside(at.1 as f64, h, ny), half }
    }

    /// The trackpad's fingers further apart by this part of what they were, as AppKit says it.
    fn by(self, by: f64) -> Pinch {
        Pinch { half: (self.half * (1.0 + by)).max(1.0), ..self }
    }

    fn fingers(&self, screen: link::Screen) -> [Finger; 2] {
        let (w, h) = (screen.w as f64, screen.h as f64);
        let (dx, dy) = if w > h { (self.half, 0.0) } else { (0.0, self.half) };
        let on = |v: f64, side: f64| v.clamp(0.0, side - 1.0) as u16;
        [
            Finger { id: 0, x: on(self.x - dx, w), y: on(self.y - dy, h) },
            Finger { id: 1, x: on(self.x + dx, w), y: on(self.y + dy, h) },
        ]
    }
}

// ── scrolling ──

/// `v` in whole pixels, and what is left over for the next time: an app scrolls
/// by whole pixels and forgets the rest, which would make slow scrolling stand still.
fn whole(v: f64) -> (f64, f64) {
    (v.trunc(), v.fract())
}

/// So many of the phone's pixels as the wheel's notches, of which Android makes
/// 64 dp each. A little more than that, or an app that cuts the product off
/// after the point ends up a pixel short.
fn notches(px: f64, dpi: u32) -> f64 {
    if px == 0.0 {
        return 0.0;
    }
    (px + 0.05 * px.signum()) / (64.0 * dpi.max(1) as f64 / 160.0)
}

// ── places ──

/// How high this Mac's first screen is: where counting down from its top and up from its bottom meet.
fn first_screen_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height)
}

fn at_of(r: NSRect, high: f64) -> At {
    let n = |v: f64| v.round() as i32;
    At { x: n(r.origin.x), y: n(high - r.origin.y - r.size.height), w: n(r.size.width), h: n(r.size.height) }
}

fn rect_of(at: At, high: f64) -> NSRect {
    NSRect::new(NSPoint::new(at.x as f64, high - (at.y + at.h) as f64), NSSize::new(at.w as f64, at.h as f64))
}

/// The screen a place is on, by its middle.
fn screen_at(at: At, high: f64, mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let (x, y) = (at.x + at.w / 2, at.y + at.h / 2);
    NSScreen::screens(mtm).iter().find(|s| {
        let s = at_of(s.frame(), high);
        (s.x..s.x + s.w).contains(&x) && (s.y..s.y + s.h).contains(&y)
    })
}

/// How many pictures a second a screen shows, as far as macOS says it: from version 12 on.
fn rate_of(screen: &NSScreen) -> u32 {
    if screen.respondsToSelector(sel!(maximumFramesPerSecond)) {
        (screen.maximumFramesPerSecond().max(0) as u32).clamp(60, 120)
    } else {
        60
    }
}

/// How high the window's title bar is.
fn bar_of(window: &NSWindow) -> i32 {
    let content = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 400.0));
    (window.frameRectForContentRect(content).size.height - content.size.height).ceil() as i32
}

/// What is left of `free` for a picture whose bar is above it.
fn under_bar(free: At, bar: i32) -> At {
    At { y: free.y + bar, h: (free.h - bar).max(1), ..free }
}

/// A picture of `shape` about where `now` is, its longer side `long`, or as large as fits in `room`.
fn about(now: At, long: f64, shape: (u32, u32), room: At) -> At {
    let (w, h) = shape::sized(long, shape, (room.w as f64, room.h as f64));
    let (w, h) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
    shape::within(At { x: now.x + (now.w - w) / 2, y: now.y + (now.h - h) / 2, w, h }, room)
}

/// A window this long, in points, or a little shorter where the phone has
/// hardly fewer pixels than that: each of them is one of this Mac's then, and
/// none has to be stretched over more than one.
fn sharp(long: f64, shape: (u32, u32), scale: f64) -> f64 {
    let own = shape.0.max(shape.1) as f64 / scale.max(1.0);
    if (long * 0.9..long).contains(&own) { own } else { long }
}

/// The largest picture of `shape` that fits in `room`.
fn largest(now: At, shape: (u32, u32), room: At) -> At {
    about(now, f64::INFINITY, shape, room)
}

/// Whether a window with its picture at `at` can be seen and taken hold of: its
/// bar, `bar` high, on a screen that is there, and the whole no larger than that
/// has room for. `free` is what each screen has free.
fn within_reach(at: At, bar: i32, free: &[At]) -> bool {
    free.iter().any(|s| {
        let across = (at.x + at.w).min(s.x + s.w) - at.x.max(s.x);
        let top = at.y - bar;
        across >= HOLD.min(at.w) && (s.y - NEAR..s.y + s.h - bar).contains(&top) && at.w <= s.w + NEAR && at.h + bar <= s.h + NEAR
    })
}

/// Whether a window at `at` has the shape `shape`, to the point.
fn has_shape(at: At, shape: (u32, u32)) -> bool {
    shape::same_shape(shape, (at.w.max(1) as u32, at.h.max(1) as u32))
}

fn near(a: At, b: At) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() <= NEAR)
}

/// The least size of a picture of `shape`, in points.
fn least((w, h): (u32, u32)) -> NSSize {
    let (w, h) = (w.max(1) as f64, h.max(1) as f64);
    let k = (LEAST_WIDE / w).max(LEAST_LONG / w.max(h));
    NSSize::new((w * k).ceil(), (h * k).ceil())
}

/// `f` with window `id`, if it is still open `after` this long.
fn later(id: u64, after: Duration, f: impl FnOnce(&NSWindow, &AppView) + Send + 'static) {
    if let Ok(when) = DispatchTime::try_from(after) {
        let _ = DispatchQueue::main().after(when, move || with_window(id, f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: At = At { x: 0, y: 57, w: 1512, h: 900 };
    const UP: (u32, u32) = (1080, 2400);
    const LYING: (u32, u32) = (2400, 1080);

    #[test]
    fn a_place_goes_to_appkit_and_back() {
        let at = At { x: -300, y: 40, w: 380, h: 844 };
        let r = rect_of(at, 1440.0);
        assert_eq!((r.origin.x, r.origin.y, r.size.width, r.size.height), (-300.0, 556.0, 380.0, 844.0));
        assert_eq!(at_of(r, 1440.0), at);
    }

    #[test]
    fn a_turned_phone_turns_its_window_about_its_middle() {
        let now = At { x: 500, y: 100, w: 360, h: 800 };
        let lying = about(now, 800.0, LYING, ROOM);
        assert_eq!(lying, At { x: 280, y: 320, w: 800, h: 360 });
        assert_eq!(about(lying, 800.0, UP, ROOM), now);
        // At the side of the screen there is no room for it: it moves in just as far as it takes.
        let aside = At { x: 1152, y: 100, w: 360, h: 800 };
        assert_eq!(about(aside, 800.0, LYING, ROOM), At { x: 712, y: 320, w: 800, h: 360 });
        // As wide as the screen lying down, and as high standing up.
        assert_eq!(largest(now, LYING, ROOM), At { x: 0, y: 160, w: 1512, h: 680 });
        assert_eq!(largest(now, UP, ROOM).h, 900);
    }

    #[test]
    fn a_phone_with_few_pixels_has_them_shown_one_for_one() {
        // 720x1612 on a Retina screen, in a window 832 points high: 1664 pixels for 1612.
        assert_eq!(sharp(832.0, (720, 1612), 2.0), 806.0);
        assert_eq!(sharp(832.0, (1612, 720), 2.0), 806.0, "lying down as well");
        assert_eq!(sharp(832.0, (1080, 2340), 2.0), 832.0, "a phone with more is made smaller by itself");
        assert_eq!(sharp(1200.0, (720, 1612), 2.0), 1200.0, "too small a window is worse than a soft one");
    }

    #[test]
    fn a_window_goes_back_only_to_where_it_can_be_seen() {
        let (first, second) = (At { x: 0, y: 33, w: 1512, h: 949 }, At { x: 1512, y: 25, w: 2560, h: 1415 });
        let there = At { x: 3000, y: 200, w: 540, h: 1200 };
        assert!(within_reach(there, 32, &[first, second]));
        // Its screen was unplugged.
        assert!(!within_reach(there, 32, &[first]));
        // Half over the edge is where somebody put it; by a hand's breadth it could not be taken hold of.
        assert!(within_reach(At { x: 1300, y: 65, w: 400, h: 889 }, 32, &[first]));
        assert!(!within_reach(At { x: 1450, y: 65, w: 400, h: 889 }, 32, &[first]));
        // The screen has fewer points now than the window is high, or its bar would be under the menu bar.
        assert!(!within_reach(At { x: 100, y: 65, w: 400, h: 930 }, 32, &[first]));
        assert!(!within_reach(At { x: 100, y: 20, w: 400, h: 889 }, 32, &[first]));
        // As high as there is room for, to the point.
        assert!(within_reach(largest(there, UP, under_bar(first, 32)), 32, &[first]));
    }

    #[test]
    fn a_window_that_was_moved_is_not_put_back() {
        let at = At { x: 280, y: 320, w: 800, h: 360 };
        assert!(near(at, At { x: 281, y: 318, w: 802, h: 361 }), "a pixel or two is the picture's rounding");
        assert!(!near(at, At { x: 290, ..at }));
    }

    #[test]
    fn a_picture_is_shown_one_for_one_where_it_can_be() {
        assert_eq!(picture_in((758, 1684), UP, (758, 1686)), (0, 1, 758, 1684));
        // The nearest even size to an odd side is a pixel over it.
        assert_eq!(picture_in((380, 844), UP, (379, 844)), (0, 0, 380, 844));
        // Full screen on a screen just as high: black at both sides.
        assert_eq!(picture_in((884, 1964), UP, (3024, 1964)), (1070, 0, 884, 1964));
        // A phone with fewer pixels than the window has is made larger.
        assert_eq!(picture_in((720, 1600), (720, 1600), (900, 2000)), (0, 0, 900, 2000));
        // Zoomed on a large screen: stretched it is anyway, and then over the last two lines as well.
        assert_eq!(picture_in((2400, 1080), LYING, (3024, 1360)), (0, 0, 3024, 1360));
        // Half way through a resize it is made smaller.
        assert_eq!(picture_in((900, 2000), UP, (720, 1600)), (0, 0, 720, 1600));
        // Nothing yet, and no room.
        assert_eq!(picture_in((0, 0), UP, (300, 200)), (0, 0, 300, 200));
    }

    /// An encoder that takes no more than 1920 pixels, and those only in 16s:
    /// what the phone then makes of a window's picture (AppVideo.coded), a 16th
    /// less each time, each side cut to its alignment by itself.
    fn made_smaller(phone: (u32, u32), room: (u32, u32), align: u32) -> (u32, u32) {
        let shown = shape::shown_by_phone(phone, room);
        let (w, h) = (shown.0.next_multiple_of(2), shown.1.next_multiple_of(2));
        for step in (4..16).rev() {
            let (ew, eh) = (w * step / 16 / align * align, h * step / 16 / align * align);
            if ew.max(eh) <= 1920 {
                return (shown.0 * ew / w, shown.1 * eh / h);
            }
        }
        unreachable!()
    }

    #[test]
    fn a_picture_an_encoder_made_smaller_fills_the_window_and_leaves_it_alone() {
        for phone in [UP, LYING, (1080, 2340), (1440, 3120), (1812, 2176)] {
            for align in [2, 8, 16] {
                for long in (1924..2400).step_by(4) {
                    let (w, h) = shape::fit_shape(phone, (long as f64, long as f64));
                    let view = (w.round() as u32, h.round() as u32);
                    let content = made_smaller(phone, view, align);
                    assert_eq!(picture_in(content, phone, view), (0, 0, view.0, view.1), "{phone:?} {align} {content:?}");
                    let at = At { x: 0, y: 0, w: view.0 as i32, h: view.1 as i32 };
                    assert_eq!(fitted(at, phone, content, 1.0), at, "{phone:?} {align} {content:?}");
                    assert_eq!(asked_for(view, content), view);
                }
            }
        }
        // Full screen it has the phone's shape, not that of what was squeezed: 832x1872 for 1080x2400.
        assert_eq!(picture_in((832, 1872), UP, (3024, 1964)), (1070, 0, 884, 1964));
        // Nor does one that is off by a point or two for its encoder's sake take the window's shape from it.
        let at = At { x: 0, y: 0, w: 450, h: 1000 };
        assert_eq!(fitted(at, UP, (896, 1999), 2.0), at);
        assert_eq!(fitted(at, UP, (898, 1995), 2.0), At { w: 449, h: 997, ..at });
    }

    #[test]
    fn a_window_and_its_picture_come_to_rest() {
        for (phone, scale) in [((720, 1612), 2.0), ((1080, 2400), 2.0), ((1440, 3120), 2.0), ((720, 1612), 1.0), ((1600, 2560), 1.0)] {
            for long in (360..760).step_by(7) {
                let mut at = about(At { x: 0, y: 0, w: 1, h: 1 }, long as f64, phone, At { x: 0, y: 33, w: 1512, h: 949 });
                let px = |at: At| ((at.w as f64 * scale) as u32, (at.h as f64 * scale) as u32);
                let mut told = px(at);
                let first = shape::shown_by_phone(phone, told);
                for turn in 0..4 {
                    // Another one than the phone has would be a new start of its encoder.
                    let shown = shape::shown_by_phone(phone, told);
                    assert_eq!(shown, first, "{phone:?} {long}: told {told:?}");
                    let to = fitted(at, phone, shown, scale);
                    assert!(turn == 0 || to == at, "{phone:?} {long}: {at:?} became {to:?}");
                    // Nothing beside the picture, and no more than one line of it under the window's edge.
                    let view = px(to);
                    assert!((0..=1).contains(&(shown.0 as i32 - view.0 as i32)) && (0..=1).contains(&(shown.1 as i32 - view.1 as i32)));
                    at = to;
                    told = asked_for(view, shown);
                }
            }
        }
    }

    /// Before the phone has said how it is held it hears what room either
    /// shape would have ([`room_for_either`]). The picture it makes for that is
    /// the one the window then asks for: another would start its encoder anew.
    #[test]
    fn the_first_picture_is_the_one_that_stays() {
        const BAR: i32 = 32;
        let screens = [
            (At { x: 0, y: 33, w: 1512, h: 949 }, 2.0),
            (At { x: 0, y: 25, w: 1440, h: 805 }, 2.0),
            (At { x: 0, y: 25, w: 1920, h: 1055 }, 1.0),
            (At { x: 0, y: 25, w: 2560, h: 1345 }, 2.0),
        ];
        let phones = [(720, 1612), (1080, 2340), (1080, 2400), (1440, 3120), (1812, 2176), (1600, 2560)];
        for (free, scale) in screens {
            for (w, h) in phones {
                for phone in [(w, h), (h, w)] {
                    let under = under_bar(free, BAR);
                    let place = place_for(free, phone, 0, BAR);
                    let long = sharp(place.w.max(place.h) as f64, phone, scale);
                    let opened = about(place, long, phone, under);
                    // As a window is told no place, and as the next one is told that one's.
                    for (at, told) in [(opened, None), (opened, Some(opened))] {
                        let first = shape::shown_by_phone(phone, room_for_either(told, free, BAR, scale));
                        let at = fitted(at, phone, first, scale);
                        let view = ((at.w as f64 * scale) as u32, (at.h as f64 * scale) as u32);
                        let then = shape::shown_by_phone(phone, asked_for(view, first));
                        assert_eq!(then, first, "{phone:?} on {free:?}, told {told:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_window_can_be_no_smaller_than_its_buttons() {
        let up = least(UP);
        assert_eq!((up.width, up.height), (220.0, 489.0));
        let lying = least(LYING);
        assert_eq!((lying.width, lying.height), (320.0, 144.0));
        // A tablet's.
        assert!(least((1600, 2560)).width >= 220.0);
    }

    #[test]
    fn slow_scrolling_adds_up_to_whole_pixels() {
        let (mut left, mut sent) = (0.0, 0.0);
        for _ in 0..10 {
            let (px, rest) = whole(left + 0.35);
            (left, sent) = (rest, sent + px);
        }
        assert_eq!(sent, 3.0);
        assert!((left - 0.5).abs() < 1e-9);
        // An app multiplies by its 64 dp and cuts off what is after the point.
        for dpi in [280, 320, 420, 450, 640] {
            for px in [1.0, 2.0, 3.0, 57.0, -1.0, -3.0, -200.0] {
                let factor = (64 * dpi) as f32 / 160.0;
                assert_eq!((notches(px, dpi) as f32 * factor).trunc() as f64, px, "{px} at {dpi} dpi");
            }
        }
        assert_eq!(notches(0.0, 420), 0.0);
    }

    #[test]
    fn a_pinch_is_two_fingers_on_the_screen() {
        let screen = link::Screen { w: 1080, h: 2400, rot: 0, dpi: 420 };
        let opens = Pinch::begin((540, 1200), screen, true);
        let [a, b] = opens.fingers(screen);
        assert_eq!((a.x, b.x), (540, 540), "one above the other on a phone standing up");
        // More than the 170 dp from which Android sees a pinch.
        assert!((b.y - a.y) as f64 / 2.625 > 170.0);
        // Twice as far apart, about the same middle.
        let [c, d] = opens.by(1.0).fingers(screen);
        assert!((d.y as i32 - c.y as i32 - 2 * (b.y as i32 - a.y as i32)).abs() <= 2);
        assert!((c.y as i32 + d.y as i32 - a.y as i32 - b.y as i32).abs() <= 2);
        // At the edge of the screen both begin inside, and neither ever leaves it.
        for at in [(0, 0), (1079, 2399)] {
            for opens in [true, false] {
                let p = Pinch::begin(at, screen, opens);
                for f in p.fingers(screen) {
                    assert!((100..980).contains(&f.x) && (100..2300).contains(&f.y), "{f:?}");
                }
                for f in p.by(20.0).fingers(screen) {
                    assert!(f.x < 1080 && f.y < 2400, "{f:?}");
                }
            }
        }
        // Lying down they are beside each other.
        let lying = link::Screen { w: 2400, h: 1080, rot: 1, dpi: 420 };
        let [a, b] = Pinch::begin((1200, 540), lying, false).fingers(lying);
        assert_eq!(a.y, b.y);
        assert!(b.x - a.x > 1200);
    }
}
