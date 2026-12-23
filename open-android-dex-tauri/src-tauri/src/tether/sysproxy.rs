//! This computer's proxy setting, pointed at the relay while the sharing is
//! on, and put back as it was after.
//!
//! On Windows it is the user's own setting (WinINET's, what Settings, Network,
//! Proxy shows), which needs no admin rights, and which the browsers and most
//! apps follow. The values in place before are saved to a file first, and when
//! they cannot be saved nothing is changed: so they can always be put back. The
//! file stays until they are, so a run that ends without putting them back (a
//! crash, a power cut) is repaired at the next start ([`repair`]).
//!
//! One session at a time may point this computer at its relay ([`allow`]), and
//! the setting knows which: a session that has ended, or that a newer one has
//! taken over from, can neither point nor put back any more. So the end of one
//! session and the start of the next can overlap as they like (Stop and Start
//! pressed one after the other), and a start cancelled late can come in after
//! everything else, and the setting still says what the page says.
//!
//! The setting is the whole computer's, and another program may change it
//! while the relay has it: a VPN app that sets a proxy of its own, a proxy
//! tool switched on. What an ending does then goes by whose proxy the setting
//! names at that moment ([`Back`]):
//!
//! - **The relay's still** (its address, on or switched off, its list of
//!   exceptions edited or not): the setting from before goes back, whole.
//! - **Another proxy, or none**: another program's setting, made after the
//!   relay's. It is left exactly as it is, and the copy of the setting from
//!   before stays on disk. Nothing puts that copy back by itself any more:
//!   the page says so and offers the two ways on, Put back ([`put_back`]) and
//!   keeping the new setting ([`forget`]).
//! - **The relay's address with another program's setup script beside it**:
//!   only the relay's part is taken out (an address nothing listens at any
//!   more must not stay in use), the script stays, and the copy is kept too.
//!
//! Before, every ending put the copy back over whatever was in place, another
//! program's proxy included.
//!
//! A session that waits for its phone has put the setting back by the same
//! rules, and points again when the phone is back. By itself it does that
//! only where the setting is still its own doing: as its wait left it, or the
//! relay's own still ([`Store::point_again`]). A setting another program made
//! meanwhile stays, as at an ending, and "Use again" on the page is the
//! person's way over it. What is in place is asked of the system at that
//! moment, never taken from what a session noticed earlier.
//!
//! The rules live in [`Store`], over what they need of the system ([`Os`]):
//! Windows' own setting on a real run, a stand-in under test, so every ending
//! has its test, the ones Windows cannot be made to produce on demand too.
//!
//! Elsewhere the relay still runs, and the page shows the address to give a
//! browser by hand.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};

/// Addresses that stay on this computer's own network: the computer itself and
/// the private ranges, so a printer or a router is reached as before.
const BYPASS: &str = "<local>;localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;\
172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;169.254.*";

/// WinINET's flags for a connection: straight out, through a proxy by its
/// address, and by a setup script's word.
const DIRECT: u32 = 1;
const PROXY: u32 = 2;
const SCRIPT: u32 = 4;

/// What this computer's apps follow, as the setting in place names it: what
/// the page's title is made of while a session is on.
#[derive(Debug, Clone, PartialEq)]
pub enum Carrier {
    /// The session's relay, alone: its address switched on, and no setup
    /// script beside it.
    Relay,
    /// Something else, in a few words for the page: another proxy's address,
    /// a setup script's address, or empty for no proxy at all.
    Other(String),
}

/// The setting, as WinINET holds it for the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    flags: u32,
    server: Option<String>,
    bypass: Option<String>,
    autoconfig: Option<String>,
}

impl Saved {
    /// No proxy at all.
    fn off() -> Saved {
        Saved { flags: DIRECT, server: None, bypass: None, autoconfig: None }
    }

    /// The relay's own: its address and its list of what stays local.
    fn relay(server: &str) -> Saved {
        Saved { flags: DIRECT | PROXY, server: Some(server.to_string()), bypass: Some(BYPASS.to_string()), autoconfig: None }
    }

    /// Whether this is a setting the relay made.
    fn ours(&self) -> bool {
        self.bypass.as_deref() == Some(BYPASS) && self.server.as_deref().is_some_and(|v| v.starts_with("127.0.0.1:"))
    }

    /// Whether the proxy this setting names is the relay's: the very address
    /// kept with the copy, whatever else of the setting was edited since. A
    /// copy from an earlier build has no address with it, and the relay's
    /// setting is known by its look then. The look alone would not do where
    /// the address is known: another program's proxy on this computer
    /// ("127.0.0.1:8888") put in place of the address, the rest left as it
    /// was, has the relay's look and is not the relay's.
    fn names(&self, relay: Option<&str>) -> bool {
        match relay {
            Some(relay) => self.server.as_deref() == Some(relay),
            None => self.ours(),
        }
    }

    /// Whether the proxy in use by this setting is the relay at `relay`, and
    /// nothing else: switched on, at that address, no setup script beside
    /// it. The relay's address left in place and switched off (the switch in
    /// Windows' Settings) still names the relay ([`Saved::names`]), and is
    /// not in use.
    fn uses(&self, relay: &str) -> bool {
        self.flags & PROXY != 0 && self.server.as_deref() == Some(relay) && self.autoconfig.is_none()
    }

    /// Whether this computer's apps follow the relay at `relay` under this
    /// setting: the relay's address switched on, and no setup script switched
    /// on beside it (WinINET asks a script that is on before any proxy named
    /// beside it). What the page is told of the way the apps go, while a
    /// session is on ([`Store::carrier`]) and for the moment its wait began
    /// ([`Store::wait_for`]): one rule for both.
    fn carried_by(&self, relay: &str) -> bool {
        let script = self.flags & SCRIPT != 0 && self.autoconfig.is_some();
        self.flags & PROXY != 0 && self.server.as_deref() == Some(relay) && !script
    }

    /// What is in use in the place of the relay at `relay`, in a few words
    /// for the page: a setup script's address where one is switched on
    /// (WinINET asks the script before any proxy named beside it), another
    /// proxy's address, or nothing (no proxy at all, or the relay's own
    /// address switched off).
    fn instead_of(&self, relay: &str) -> String {
        if self.flags & SCRIPT != 0 {
            if let Some(script) = &self.autoconfig {
                return script.clone();
            }
        }
        match &self.server {
            Some(server) if self.flags & PROXY != 0 && server != relay => server.clone(),
            _ => String::new(),
        }
    }

    /// What is left of this setting with the relay's part taken out: no
    /// address and no list of exceptions (both were the relay's), straight
    /// out, and whatever else another program put beside them.
    fn without_the_relay(&self) -> Saved {
        Saved { flags: (self.flags & !PROXY) | DIRECT, server: None, bypass: None, autoconfig: self.autoconfig.clone() }
    }

    /// The proxy in use, in a few words for the page: an address, a setup script's address, or none.
    fn in_words(&self) -> String {
        match (&self.server, &self.autoconfig) {
            (Some(server), _) if self.flags & PROXY != 0 => server.clone(),
            (_, Some(script)) => script.clone(),
            _ => String::new(),
        }
    }
}

/// The copy kept on disk while the relay's setting is in place: the setting
/// from before, and the relay's address that took its place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    setting: Saved,
    /// The address this computer was pointed at. None in a copy kept by an
    /// earlier build: the relay's setting is known by its look then.
    #[serde(default)]
    relay: Option<String>,
}

/// What an ending does to the setting in place.
#[derive(Debug, PartialEq)]
enum Back {
    /// The relay's setting is in place still: the setting from before goes back.
    Whole,
    /// The relay's address with another program's setup script beside it:
    /// the relay's part goes, the rest stays, and the copy is kept.
    RelaysPartOnly,
    /// Another program's setting: left as it is, and the copy is kept.
    Nothing,
}

impl Back {
    /// For the setting `now`, with the relay's address `relay` kept with the copy.
    fn of(now: &Saved, relay: Option<&str>) -> Back {
        if !now.names(relay) {
            Back::Nothing
        } else if now.autoconfig.is_some() {
            Back::RelaysPartOnly
        } else {
            Back::Whole
        }
    }
}

/// What a put back did.
#[derive(Debug, PartialEq)]
enum Did {
    /// The app's own hand is the last on the setting, and `setting` is what
    /// it put in place: the setting from before, whole, or no proxy where
    /// the relay's own address stood with nothing behind it. `in_use`: the
    /// relay's proxy was switched on until then. Not so where another hand
    /// had switched it off and left its address in place: the address goes
    /// all the same, and the session had been taken off the relay before.
    Wrote { setting: Saved, in_use: bool },
    /// A copy that could not be read was dropped, beside a setting that is
    /// not the relay's: nothing was written.
    Unread,
    /// Nothing was put back: another program's setting is in place (all of
    /// it, or its setup script once the relay's address was taken out), or
    /// there was nothing of the relay's to undo.
    Left,
}

impl Did {
    /// What an ending is told: whether the put back was done.
    fn done(&self) -> bool {
        !matches!(self, Did::Left)
    }
}

/// Who asks for the setting from before.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    /// An ending: a stop, a wait for the phone, the quit, the next start
    /// after a run that could not. It goes by what is in place ([`Back`]).
    ByAnEnding,
    /// The person, with the Put back button: the copy goes back over
    /// whatever is in place.
    ByThePerson,
}

/// Why this computer was not pointed at the relay.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// The session that asked is not the one that may point: the session has
    /// ended, a newer one has begun, or the app is closing.
    NotYours,
    /// The setting could not be kept or changed: the words say why.
    Failed(String),
}

/// The put back of a session that begins to wait is not known to be made.
#[derive(Debug, Clone, PartialEq)]
pub struct NotBack {
    /// Why, in words for the log.
    pub why: String,
    /// Whether the relay's proxy carried this computer's apps until the put
    /// back, as the put back found the setting before the try. None where
    /// the system did not say what the setting was.
    pub carried: Option<bool>,
    /// Whether the relay's proxy is still in use after the try, with no
    /// phone behind the relay: apps following the setting are not online
    /// then. False where something else is in place by now (another
    /// program's proxy put in at that very moment, a change made in part).
    /// None where the system does not say what the setting is after the try:
    /// the put back may have taken effect, and nothing is known of that.
    pub still: Option<bool>,
}

/// A change of the setting that is not known to be made as asked.
#[derive(Debug, Clone, PartialEq)]
struct NotSet {
    /// Why, in words for the page and the log.
    why: String,
    /// What is in place after the try, where the system says.
    now: Option<Saved>,
}

/// A put back that is not known to be made.
#[derive(Debug, Clone, PartialEq)]
struct NotPut {
    why: String,
    /// What is in place after the try, where the system says.
    now: Option<Saved>,
    /// The setting from before, where the try was to put that setting back
    /// whole in the place of the relay's.
    whole: Option<Saved>,
}

/// What the rules need of the system.
trait Os {
    /// The setting now. None when the system does not say.
    fn query(&self) -> Option<Saved>;
    /// Sets the setting and tells every running app.
    fn apply(&self, s: &Saved) -> Result<(), String>;
    /// Whether something listens at `server` now: a relay that is running.
    fn listening(&self, server: &str) -> bool;
}

/// Whose turn the setting is.
#[derive(Default)]
struct Turn {
    /// The session that may point this computer at its relay. None between sessions.
    owner: Option<u64>,
    /// The app is closing: nothing points from here on.
    closed: bool,
    /// The session the copy on disk was kept for, in this run of the app.
    copy_of: Option<u64>,
    /// The log has said that another program's setting was left in place: once, not at every look.
    left_said: bool,
    /// What the wait of a session put in place, and whose wait: the setting
    /// from before, by the app's own hand. Still in place when the phone is
    /// back, nobody else has changed the setting meanwhile, and the session
    /// may point again by itself ([`Store::point_again`]). None once the
    /// session has pointed, and when its wait found another program's
    /// setting in place and left it.
    waited: Option<(u64, Saved)>,
}

/// The setting and the copy of the user's own, kept in `file`.
struct Store<O: Os> {
    os: O,
    file: Option<PathBuf>,
    /// One change of the setting at a time, and whose turn the setting is: a
    /// stop that lands in the middle of a start waits for the start, and then
    /// finds its copy to put back.
    turn: Mutex<Turn>,
}

impl<O: Os> Store<O> {
    fn new(os: O, file: Option<PathBuf>) -> Store<O> {
        Store { os, file, turn: Mutex::new(Turn::default()) }
    }

    fn alone(&self) -> MutexGuard<'_, Turn> {
        self.turn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a copy of the user's own setting is waiting to be put back.
    fn pending(&self) -> bool {
        self.file.as_ref().is_some_and(|p| p.exists())
    }

    fn load(&self) -> Option<Kept> {
        let text = std::fs::read_to_string(self.file.as_ref()?).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Writes the file under another name, and swaps it in only once it has
    /// read back the same: a copy already there stays as it is until then.
    fn save(&self, kept: &Kept) -> Result<(), String> {
        let path = self.file.as_ref().ok_or("This computer gave the app no folder to keep the app's settings in.")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string(kept).map_err(|e| e.to_string())?;
        let written = std::fs::write(&tmp, &text).map_err(|e| e.to_string()).and_then(|()| {
            let back = std::fs::read_to_string(&tmp).map_err(|e| e.to_string())?;
            if serde_json::from_str::<Kept>(&back).ok().as_ref() != Some(kept) {
                return Err("the saved copy did not read back the same".to_string());
            }
            std::fs::rename(&tmp, path).map_err(|e| e.to_string())
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Takes the copy off the disk: put back, or no longer wanted.
    fn drop_copy(&self, turn: &mut Turn) {
        if let Some(path) = &self.file {
            let _ = std::fs::remove_file(path);
        }
        turn.copy_of = None;
        turn.left_said = false;
    }

    /// Changes the setting to `s`, and makes sure the setting is `s` after.
    ///
    /// Windows' word is not enough. With the user's own registry key of the
    /// setting unwritable (a locked-down computer; made so on purpose for a
    /// real run), Windows' call returns success and the setting stays as it
    /// was. So the setting is read back, and the change is made only where
    /// the setting read back is the one asked for. Anything else is told as
    /// a failure, with what is in place after the try, and says which:
    ///
    /// - **No word on what the setting is.** The change may have taken
    ///   effect all the same (seen for real: the key made unreadable the
    ///   instant after the write).
    /// - **Still the setting from before the try**, where another was asked
    ///   for: nothing changed.
    /// - **Another setting**: neither the one from before nor the one asked
    ///   for. Another program put its own proxy in place at that moment
    ///   (made for real by a second program woken by the registry write), or
    ///   the change was made in part.
    ///
    /// Windows gives a setting back exactly as the setting was written (asked
    /// of Windows itself, the test that runs by name), so "the one asked for"
    /// is the very same setting, part for part. Every caller keeps the copy
    /// of the setting from before through a failure: the copy goes only once
    /// the setting from before has been read back in place.
    ///
    /// Before the sixth review this check was on "nothing changed" alone: a
    /// setting read back as anything but the one from before the try counted
    /// as the change made, and an ending dropped the copy on that.
    fn set(&self, s: &Saved) -> Result<(), NotSet> {
        let before = self.os.query();
        if let Err(why) = self.os.apply(s) {
            return Err(NotSet { why, now: self.os.query() });
        }
        let pc = super::this_computer();
        match self.os.query() {
            Some(after) if after == *s => Ok(()),
            None => Err(NotSet {
                why: format!("Windows does not say what the proxy setting is, so the app cannot tell whether the setting was changed. A rule on {pc} may forbid reading the proxy setting."),
                now: None,
            }),
            Some(after) if before.as_ref() == Some(&after) => Err(NotSet {
                why: format!("Windows said the proxy setting was changed and kept the setting as before. A rule on {pc} may forbid changing the proxy setting."),
                now: Some(after),
            }),
            Some(after) => Err(NotSet {
                why: format!("The proxy setting of {pc} is not the one the app asked Windows for. Another program, or a rule on {pc}, may have changed the setting."),
                now: Some(after),
            }),
        }
    }
    /// A session begins: from here on `owner` is the one that may point, and
    /// no session before it. A pointing the session before still has in place
    /// (its end not finished yet) is undone here, so the new session starts
    /// from the user's own setting.
    fn allow(&self, owner: u64) {
        let mut turn = self.alone();
        if turn.closed {
            return;
        }
        if turn.owner.is_some_and(|o| o != owner) {
            if let Err(e) = self.restore(&mut turn, Asked::ByAnEnding) {
                log::warn!("internet: the proxy setting of the session before could not be put back: {e}");
            }
        }
        turn.owner = Some(owner);
        turn.waited = None;
    }

    /// Points this computer at the relay of the session `owner`, at `server`.
    ///
    /// What is to go back at the end is kept on disk first, with the relay's
    /// address beside it. Which setting that is:
    ///
    /// - The session's own copy, when the session has one: kept at its first
    ///   pointing and left be by its later ones (the phone back after a wait,
    ///   "Use again" over another program's setting).
    /// - A copy from before the session with the relay's setting still in
    ///   place (a run that ended without putting back, a put back Windows
    ///   refused): that copy is the user's own, what is in place is not.
    /// - Else what is in place now. A copy that an ending before left on disk
    ///   beside another program's setting gives way to that setting: nobody
    ///   pressed Put back since, so the setting to go back to is the one in
    ///   place. The relay's own setting with no copy is a leftover, never the
    ///   user's.
    fn point_at(&self, owner: u64, server: &str) -> Result<(), Refused> {
        let mut turn = self.alone();
        if turn.closed || turn.owner != Some(owner) {
            return Err(Refused::NotYours);
        }
        self.point(&mut turn, owner, server)
    }

    /// Points this computer at the relay of the session `owner` again, by
    /// itself: the session waited for its phone, the phone is back, and
    /// nobody pressed anything. True when it did.
    ///
    /// Only where the setting is still the session's own doing:
    ///
    /// - **As the session's wait left it**: the setting from before, put
    ///   back by the app in place of the relay's proxy when the wait began,
    ///   and not changed since.
    /// - **The relay's proxy, still in use**: the wait's put back has not
    ///   worked yet (Windows refused it), so the relay's proxy was never out.
    ///
    /// Anything else is another hand's doing: a proxy another program set
    /// while the session waited or just before, a setup script put beside
    /// the relay's address, the relay's proxy switched off in Windows'
    /// Settings, the setting from before put back by a tool. The phone's
    /// return leaves the setting exactly as it is and says so (false): the
    /// session goes on with the page offering "Use again", the person's own
    /// way to point over it ([`Store::point_at`]).
    ///
    /// What is in place is asked of the system here, at the return. Before,
    /// the return pointed whenever the session had not noticed a change, and
    /// a session looks at the setting only every ten seconds: a proxy
    /// another program set inside those ten seconds, or during the wait, was
    /// overwritten, and the session's end then put the setting from before
    /// the session over it.
    fn point_again(&self, owner: u64, server: &str) -> Result<bool, Refused> {
        let mut turn = self.alone();
        if turn.closed || turn.owner != Some(owner) {
            return Err(Refused::NotYours);
        }
        let Some(now) = self.os.query() else {
            return Err(Refused::Failed(
                "Windows did not say what the proxy setting is now, so the app left the setting alone.".into(),
            ));
        };
        if !Self::own_doing(&turn, owner, &now, server) {
            turn.waited = None;
            log::warn!(
                "internet: the phone is back, and this computer's proxy setting is another hand's doing by now (flags {}, server {:?}, script {:?}): left as it is",
                now.flags,
                now.server,
                now.autoconfig
            );
            return Ok(false);
        }
        self.point(&mut turn, owner, server).map(|()| true)
    }

    /// Whether the setting `now` is still the doing of the session `owner`,
    /// which waits for its phone: as the session's wait left it, or the
    /// relay's proxy still in use. The one rule for what the phone's return
    /// does ([`Store::point_again`]) and for what the page says of that
    /// return while the session waits ([`Store::returns`]): the page promises
    /// no return the app will not make, and holds back none the app will.
    fn own_doing(turn: &Turn, owner: u64, now: &Saved, server: &str) -> bool {
        turn.waited.as_ref().is_some_and(|(whose, left)| *whose == owner && left == now) || now.uses(server)
    }

    /// Whether the phone's return would point this computer at the relay of
    /// the session `owner` by itself, with the setting as it is at this
    /// moment: [`Store::point_again`]'s rule, asked and nothing done. For the
    /// page, while the session waits: the waiting line says "until the phone
    /// is back" only where this is true. False for a session that may not
    /// point at all. None where the system does not say what the setting is,
    /// which says nothing either way.
    fn returns(&self, owner: u64, server: &str) -> Option<bool> {
        let turn = self.alone();
        if turn.closed || turn.owner != Some(owner) {
            return Some(false);
        }
        let now = self.os.query()?;
        Some(Self::own_doing(&turn, owner, &now, server))
    }

    /// The pointing itself, with the turn held and `owner` the one that may point.
    ///
    /// A pointing that is not known to be made ([`Store::set`]) is told as a
    /// failure, and what becomes of the copy goes by what Windows says is in
    /// place after the try:
    ///
    /// - **What the pointing found, still**: nothing changed. The copy on
    ///   disk is as before the pointing again, and none where there was none
    ///   (a copy kept now would only go stale).
    /// - **Anything else, or no word**: the pointing may have taken effect,
    ///   in whole or in part. The copy of this pointing stays, so the endings
    ///   after can put back what was in place: the failed start's own ending
    ///   first, by what is in place then ([`Back`]).
    ///
    /// Before the sixth review every failure counted as "nothing changed" and
    /// the copy was deleted. With the key made unreadable the instant after
    /// the write (a real run), the relay's address stayed in use with nothing
    /// listening there, nothing was left to put back, and Put back turned
    /// the address off and left "no proxy at all".
    fn point(&self, turn: &mut Turn, owner: u64, server: &str) -> Result<(), Refused> {
        let before = self.load();
        let found = self.os.query();
        let setting = match (&before, &found) {
            (Some(kept), _) if turn.copy_of == Some(owner) => kept.setting.clone(),
            (Some(kept), Some(now)) if now.names(kept.relay.as_deref()) => kept.setting.clone(),
            // Windows does not say what is in place: the copy is all there is to go by.
            (Some(kept), None) => kept.setting.clone(),
            (_, Some(now)) => {
                if now.ours() {
                    Saved::off()
                } else {
                    now.clone()
                }
            }
            (None, None) => {
                return Err(Refused::Failed(
                    "Windows did not say what the proxy setting is now, so the app left the setting alone.".into(),
                ))
            }
        };
        let kept = Kept { setting, relay: Some(server.to_string()) };
        if before.as_ref() != Some(&kept) {
            self.save(&kept).map_err(|e| {
                Refused::Failed(format!(
                    "The app could not keep a copy of this computer's proxy setting ({e}), so the setting was left alone."
                ))
            })?;
        }
        if let Err(e) = self.set(&Saved::relay(server)) {
            if found.is_some() && e.now == found {
                // Nothing changed, by Windows' own word after the try: the copy as it was before, and
                // none where there was none (it would only go stale).
                match &before {
                    Some(was) => {
                        let _ = self.save(was);
                    }
                    None => {
                        if let Some(path) = &self.file {
                            let _ = std::fs::remove_file(path);
                        }
                    }
                }
            } else {
                // Something changed, or Windows does not say: the copy of this pointing stays.
                turn.copy_of = Some(owner);
                log::warn!("internet: the pointing at {server} is not known to be made or not made: the copy of the setting from before is kept for the endings after");
            }
            return Err(Refused::Failed(e.why));
        }
        turn.copy_of = Some(owner);
        turn.left_said = false;
        turn.waited = None;
        log::info!("internet: this computer's proxy setting points at {server}");
        Ok(())
    }

    /// Whether the setting is another session's now: `owner` has nothing to put back then.
    fn anothers(turn: &Turn, owner: u64) -> bool {
        turn.owner.is_some_and(|o| o != owner)
    }

    /// Puts the user's setting back for the session `owner`, which goes on
    /// (the phone is away, the session waits): the session may point again
    /// when the phone is back, by itself where the setting is then still as
    /// this put back left it ([`Store::point_again`]). Nothing is done when
    /// the setting is another session's by now.
    fn put_back_for(&self, owner: u64) -> Result<bool, String> {
        self.put_back_seeing(owner).0.map_err(|e| e.why)
    }

    /// The session `owner` begins to wait for its phone: the put back of
    /// [`Store::put_back_for`], and whether the relay at `server` carried
    /// this computer's apps until then, as that very put back found the
    /// setting. None where nothing was looked at (the setting is another
    /// session's by now) or the system did not say.
    ///
    /// What the session tells the page of its wait goes by this: one look at
    /// the system, the same for what was done and for what is said of it.
    /// Before, the session said what its own last look at the setting had
    /// seen, up to ten seconds earlier: with another program's proxy set
    /// since, the waiting line and the note on another tab promised a return
    /// through the phone that this put back, and the phone's return after
    /// it, rightly did not make.
    ///
    /// A put back that is not known to be made says two things ([`NotBack`]):
    /// what the put back found before the try (whether the relay carried the
    /// apps until then), and what is in place after the try. The relay's
    /// proxy still in use after is "apps are not online"; no word from the
    /// system after is no word on that either, and the put back may have
    /// taken effect.
    fn wait_for(&self, owner: u64, server: &str) -> Result<Option<bool>, NotBack> {
        let (done, found) = self.put_back_seeing(owner);
        let carried = found.map(|now| now.carried_by(server));
        match done {
            Ok(_) => Ok(carried),
            Err(e) => Err(NotBack { why: e.why, carried, still: e.now.map(|now| now.carried_by(server)) }),
        }
    }

    /// The put back for a session that goes on: whether something was put
    /// back, and the setting the put back found in place (None where nothing
    /// was looked at, or the system did not say), whether the put back went
    /// through or not.
    fn put_back_seeing(&self, owner: u64) -> (Result<bool, NotPut>, Option<Saved>) {
        let mut turn = self.alone();
        if Self::anothers(&turn, owner) {
            return (Ok(false), None);
        }
        let (did, found) = self.restore_seeing(&mut turn, Asked::ByAnEnding);
        let did = match did {
            Ok(did) => did,
            Err(e) => {
                // The setting from before was asked for in the relay's place, and Windows does not say
                // what is in place after. The change may have taken effect: found in place once Windows
                // says again, the setting from before is this wait's own doing, and the phone's return
                // goes by that ([`Store::own_doing`]). Before, the setting from before found in place
                // then counted as another hand's, and the return left the session off the phone.
                if let (None, Some(whole)) = (&e.now, &e.whole) {
                    turn.waited = Some((owner, whole.clone()));
                }
                return (Err(e), found);
            }
        };
        turn.waited = match &did {
            // The relay's proxy was in use, and the app's own hand took its place: what the session's return goes by.
            Did::Wrote { setting, in_use: true } => Some((owner, setting.clone())),
            // Another hand had switched the relay's proxy off: the session was off the relay before the wait.
            Did::Wrote { in_use: false, .. } => None,
            // Nothing written now. What an earlier put back of this same wait wrote still counts
            // while it is what is in place; a setting another program made is that program's.
            Did::Unread | Did::Left => {
                let now = self.os.query();
                turn.waited.take().filter(|(whose, left)| *whose == owner && now.as_ref() == Some(left))
            }
        };
        (Ok(did.done()), found)
    }

    /// The session `owner` ends: the user's setting back, and the session
    /// points no more, whatever of it is still on its way. Nothing is done
    /// when the setting is another session's by now.
    fn end(&self, owner: u64) -> Result<bool, String> {
        let mut turn = self.alone();
        if Self::anothers(&turn, owner) {
            return Ok(false);
        }
        turn.owner = None;
        turn.waited = None;
        self.restore(&mut turn, Asked::ByAnEnding).map(|did| did.done())
    }

    /// The Put back button: the setting from before goes back over whatever
    /// is in place, another program's setting too. The person asked for it.
    fn put_back(&self) -> Result<bool, String> {
        let mut turn = self.alone();
        turn.waited = None;
        self.restore(&mut turn, Asked::ByThePerson).map(|did| did.done())
    }

    /// The next start after a run that ended without putting back: an ending
    /// like any other, late.
    fn repair(&self) -> Result<bool, String> {
        let mut turn = self.alone();
        self.restore(&mut turn, Asked::ByAnEnding).map(|did| did.done())
    }

    /// The app is closing: the user's setting back, and nothing points after.
    fn close(&self) -> Result<bool, String> {
        let mut turn = self.alone();
        turn.closed = true;
        turn.owner = None;
        turn.waited = None;
        self.restore(&mut turn, Asked::ByAnEnding).map(|did| did.done())
    }

    /// The person keeps the setting another program made: the copy of the
    /// setting from before is dropped, and the setting in place is not
    /// touched. True when there was a copy to drop. The relay's own address
    /// left in use with nothing listening there is turned off all the same.
    fn forget(&self) -> Result<bool, String> {
        let mut turn = self.alone();
        let had = self.pending();
        self.drop_copy(&mut turn);
        self.leftover().map_err(|e| e.why)?;
        Ok(had)
    }

    /// The proxy another program set, in a few words (an address, or none),
    /// while that setting is in place and the copy of the setting from before
    /// waits on disk beside it: what the page says, with the two ways on.
    /// None with no copy waiting, and while the relay's own setting is in
    /// place (an ending still to come puts the copy back by itself).
    fn kept_beside(&self) -> Option<String> {
        if !self.pending() {
            return None;
        }
        let kept = self.load()?;
        let now = self.os.query()?;
        // In place already, by another's hand: nothing to put back, and nothing to say.
        if now == kept.setting {
            return None;
        }
        (Back::of(&now, kept.relay.as_deref()) != Back::Whole).then(|| now.in_words())
    }

    /// Puts the user's setting back, if that is still to do, and says what
    /// was done ([`Did`]).
    ///
    /// The copy on disk says whether there is something to put back, not what
    /// a session remembers of itself: so every ending may come here, and a
    /// put back that failed once is tried again by the next. An ending goes
    /// by what is in place ([`Back`]); the person's own Put back goes over
    /// anything. Called with the turn held.
    fn restore(&self, turn: &mut Turn, asked: Asked) -> Result<Did, String> {
        self.restore_seeing(turn, asked).0.map_err(|e| e.why)
    }

    /// The put back of [`Store::restore`], with the setting the put back
    /// found in place: one look at the system, the same for what is done and
    /// for what a session is told of it ([`Store::wait_for`]), whether the
    /// put back went through or not. None where the system did not say, and
    /// for the person's own Put back, which goes over anything and does not
    /// look.
    ///
    /// The copy goes only once the setting from before has been read back in
    /// place ([`Store::set`]), or is found in place already. A put back that
    /// is not known to be made ([`NotPut`]) keeps the copy for the next try,
    /// and says what is in place after the try.
    fn restore_seeing(&self, turn: &mut Turn, asked: Asked) -> (Result<Did, NotPut>, Option<Saved>) {
        if !self.pending() {
            let now = self.os.query();
            return (self.leftover_of(now.as_ref()).map_err(|e| NotPut { why: e.why, now: e.now, whole: None }), now);
        }
        let Some(kept) = self.load() else {
            // A copy that cannot be read: turn the relay's own address off, leave anything else.
            // With no word from the system nothing was checked, and the copy stays for the next try.
            let Some(now) = self.os.query() else {
                return (Err(NotPut { why: "Windows did not say what the proxy setting is now.".into(), now: None, whole: None }), None);
            };
            let did = if now.ours() {
                if let Err(e) = self.set(&Saved::off()) {
                    return (Err(NotPut { why: e.why, now: e.now, whole: None }), Some(now));
                }
                Did::Wrote { setting: Saved::off(), in_use: now.flags & PROXY != 0 }
            } else {
                Did::Unread
            };
            log::warn!("internet: the saved proxy setting could not be read; only the relay's own address was turned off");
            self.drop_copy(turn);
            return (Ok(did), Some(now));
        };
        // With no word from Windows on what is in place, the relay's pointing is the last thing known to be there.
        let now = match asked {
            Asked::ByAnEnding => self.os.query(),
            Asked::ByThePerson => None,
        };
        let did = match now.as_ref().map_or(Back::Whole, |now| Back::of(now, kept.relay.as_deref())) {
            Back::Whole => match self.set(&kept.setting) {
                Ok(()) => {
                    log::info!(
                        "internet: this computer's proxy setting is back as it was (flags {}, server {:?})",
                        kept.setting.flags,
                        kept.setting.server
                    );
                    // Dropped only once the setting has been read back in place, so a put back that is
                    // not known to be made is tried again by the next ending.
                    self.drop_copy(turn);
                    // With no word from Windows, the relay's pointing is the last thing known to be there.
                    let in_use = now.as_ref().is_none_or(|now| now.flags & PROXY != 0);
                    Ok(Did::Wrote { setting: kept.setting, in_use })
                }
                Err(e) => Err(NotPut { why: e.why, now: e.now, whole: Some(kept.setting) }),
            },
            Back::RelaysPartOnly => {
                let rest = now.as_ref().expect("an ending looked at the setting in place").without_the_relay();
                match self.set(&rest) {
                    Ok(()) => {
                        log::warn!(
                            "internet: another program put a setup script beside the relay's address ({:?}): the relay's address was taken out, the script left in place, and the copy of the setting from before kept for Put back",
                            rest.autoconfig
                        );
                        turn.left_said = true;
                        Ok(Did::Left)
                    }
                    Err(e) => Err(NotPut { why: e.why, now: e.now, whole: None }),
                }
            }
            Back::Nothing => {
                let theirs = now.as_ref().expect("an ending looked at the setting in place");
                if *theirs == kept.setting {
                    // The setting from before is in place already, though not by the app's hand (a tool
                    // that puts back what it found, the person in Windows' Settings): nothing to put
                    // back, and nothing to offer.
                    log::info!("internet: this computer's proxy setting is as it was before already; the copy is dropped");
                    self.drop_copy(turn);
                } else if !turn.left_said {
                    turn.left_said = true;
                    log::warn!(
                        "internet: another program changed this computer's proxy setting (flags {}, server {:?}, script {:?}): left as it is, and the copy of the setting from before kept for Put back",
                        theirs.flags,
                        theirs.server,
                        theirs.autoconfig
                    );
                }
                Ok(Did::Left)
            }
        };
        (did, now)
    }

    /// With no copy to put back: the relay's own address still in use, and no
    /// relay running there, is a leftover (the copy lost, the app's folder
    /// removed after a crash), and is turned off. A relay that runs there is
    /// another copy of the app at work, and any other setting is not the
    /// relay's to touch.
    fn leftover(&self) -> Result<Did, NotSet> {
        let now = self.os.query();
        self.leftover_of(now.as_ref())
    }

    /// [`Store::leftover`], for the setting `now` as the caller found it. None: the system did not say.
    fn leftover_of(&self, now: Option<&Saved>) -> Result<Did, NotSet> {
        let Some(now) = now else { return Ok(Did::Left) };
        if !now.ours() || now.flags & PROXY == 0 {
            return Ok(Did::Left);
        }
        if now.server.as_deref().is_some_and(|server| self.os.listening(server)) {
            return Ok(Did::Left);
        }
        self.set(&Saved::off())?;
        log::warn!("internet: turned off the relay's own proxy address, left in place with no copy to put back");
        Ok(Did::Wrote { setting: Saved::off(), in_use: true })
    }

    /// What this computer's apps follow now: the relay at `relay`, or
    /// something else. None when the system does not say, which says nothing
    /// about the setting either way.
    fn carrier(&self, relay: &str) -> Option<Carrier> {
        let now = self.os.query()?;
        Some(if now.carried_by(relay) { Carrier::Relay } else { Carrier::Other(now.instead_of(relay)) })
    }

    /// The proxy this computer uses now, when it uses one: for the details.
    #[cfg_attr(not(test), allow(dead_code))]
    fn current(&self) -> Option<String> {
        let now = self.os.query()?;
        if now.flags & PROXY != 0 {
            now.server
        } else {
            None
        }
    }
}

/// Whether this computer's setting can be switched here.
pub fn supported() -> bool {
    cfg!(windows)
}

/// What stands for the system: Windows' own setting, and under test a stand-in
/// the tests can read, so the sessions' own tests (mod.rs) never touch the
/// setting of the computer they run on.
#[cfg(all(windows, not(test)))]
type System = win::WinInet;
#[cfg(all(windows, test))]
type System = std::sync::Arc<fake::Fake>;

#[cfg(windows)]
static STORE: OnceLock<Store<System>> = OnceLock::new();

/// At start: where the copy of the user's own setting is kept.
pub fn init(file: Option<PathBuf>) {
    #[cfg(all(windows, not(test)))]
    let _ = STORE.set(Store::new(win::WinInet, file));
    #[cfg(any(not(windows), test))]
    let _ = file;
}

#[cfg(all(windows, not(test)))]
fn store() -> &'static Store<System> {
    // Never started (a tool): no file, so nothing is ever changed.
    STORE.get_or_init(|| Store::new(win::WinInet, None))
}

#[cfg(all(windows, test))]
fn store() -> &'static Store<System> {
    STORE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("oadx-sysproxy-{}-sessions", std::process::id()));
        Store::new(fake::Fake::with(fake::own()), Some(dir.join("internet-proxy-saved.json")))
    })
}

/// A session begins: `owner` is the one that may point from here on.
#[cfg(windows)]
pub fn allow(owner: u64) {
    store().allow(owner)
}

#[cfg(windows)]
pub fn point_at(owner: u64, server: &str) -> Result<(), Refused> {
    store().point_at(owner, server)
}

/// The phone is back for a session that waited: this computer pointed at the
/// session's relay again by itself, where the setting is still the session's
/// own doing. False when another program has the setting, which is left as it
/// is: "Use again" ([`point_at`]) is the person's way over it.
#[cfg(windows)]
pub fn point_again(owner: u64, server: &str) -> Result<bool, Refused> {
    store().point_again(owner, server)
}

/// The user's setting back for a session that goes on: it may point again.
#[cfg(windows)]
pub fn put_back_for(owner: u64) -> Result<bool, String> {
    store().put_back_for(owner)
}

/// A session begins to wait for its phone: the same put back, and whether
/// the relay at `server` carried this computer's apps until then, as the put
/// back itself found the setting. None where Windows did not say. A put back
/// that did not go through says what it found as well ([`NotBack`]).
#[cfg(windows)]
pub fn wait_for(owner: u64, server: &str) -> Result<Option<bool>, NotBack> {
    store().wait_for(owner, server)
}

/// Whether the phone's return would point this computer at the relay of the
/// session `owner` by itself, with the setting as it is now ([`point_again`]'s
/// own rule, asked and nothing done). None where Windows does not say.
#[cfg(windows)]
pub fn returns(owner: u64, server: &str) -> Option<bool> {
    store().returns(owner, server)
}

/// A session ends: the user's setting back, and the session points no more.
#[cfg(windows)]
pub fn end(owner: u64) -> Result<bool, String> {
    store().end(owner)
}

/// The Put back button: the setting from before goes back over whatever is in
/// place, a setting another program made too.
#[cfg(windows)]
pub fn put_back() -> Result<bool, String> {
    store().put_back()
}

/// The person keeps the setting another program made: the copy of the setting
/// from before is dropped. True when there was a copy.
#[cfg(windows)]
pub fn forget() -> Result<bool, String> {
    store().forget()
}

/// The proxy another program set (an address, or none), while that setting is
/// in place with the copy of the setting from before kept beside it.
#[cfg(windows)]
pub fn kept_beside() -> Option<String> {
    store().kept_beside()
}

/// The app is closing: the user's setting back, and nothing points after.
#[cfg(windows)]
pub fn close() -> Result<bool, String> {
    store().close()
}

/// Whether a copy of the user's own setting is waiting to be put back.
#[cfg(windows)]
pub fn pending() -> bool {
    store().pending()
}

/// At start: a setting left pointing at the relay by a run that ended without
/// putting it back. An ending like any other: a setting another program has
/// made since is left alone.
#[cfg(windows)]
pub fn repair() {
    match store().repair() {
        Ok(true) => log::info!("internet: put back the proxy setting a previous run left behind"),
        Ok(false) => {}
        Err(e) => log::warn!("internet: could not put back the proxy setting a previous run left behind: {e}"),
    }
}

/// What this computer's apps follow now: the relay at `relay`, or something
/// else. None when Windows does not say.
#[cfg(windows)]
pub fn carrier(relay: &str) -> Option<Carrier> {
    store().carrier(relay)
}

#[cfg(not(windows))]
pub fn allow(_owner: u64) {}

#[cfg(not(windows))]
pub fn point_at(_owner: u64, _server: &str) -> Result<(), Refused> {
    Err(Refused::Failed("manual".into()))
}

#[cfg(not(windows))]
pub fn point_again(_owner: u64, _server: &str) -> Result<bool, Refused> {
    Err(Refused::Failed("manual".into()))
}

#[cfg(not(windows))]
pub fn put_back_for(_owner: u64) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn wait_for(_owner: u64, _server: &str) -> Result<Option<bool>, NotBack> {
    Ok(None)
}

#[cfg(not(windows))]
pub fn returns(_owner: u64, _server: &str) -> Option<bool> {
    None
}

#[cfg(not(windows))]
pub fn end(_owner: u64) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn put_back() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn forget() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn kept_beside() -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn close() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub fn pending() -> bool {
    false
}

#[cfg(not(windows))]
pub fn repair() {}

#[cfg(not(windows))]
pub fn carrier(_relay: &str) -> Option<Carrier> {
    None
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod win {
    use windows_sys::Win32::Foundation::{GlobalFree, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY_CURRENT_USER, KEY_QUERY_VALUE};
    use windows_sys::Win32::Networking::WinInet::{
        InternetQueryOptionW, InternetSetOptionW, INTERNET_OPTION_PER_CONNECTION_OPTION, INTERNET_OPTION_REFRESH,
        INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_PER_CONN_AUTOCONFIG_URL, INTERNET_PER_CONN_FLAGS,
        INTERNET_PER_CONN_FLAGS_UI, INTERNET_PER_CONN_OPTIONW, INTERNET_PER_CONN_OPTION_LISTW,
        INTERNET_PER_CONN_PROXY_BYPASS, INTERNET_PER_CONN_PROXY_SERVER, PROXY_TYPE_DIRECT, PROXY_TYPE_PROXY,
    };

    use super::{Os, Saved};

    // The rules above name the two flags by their values.
    const _: () = assert!(super::DIRECT == PROXY_TYPE_DIRECT && super::PROXY == PROXY_TYPE_PROXY);

    /// The user's own setting, through WinINET.
    pub struct WinInet;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The user's own registry key Windows reads the setting from, for the
    /// question below.
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\\Connections";

    /// Whether the user may read the key the setting is read from.
    ///
    /// Where the user may not, Windows answers the question below with its
    /// defaults ("no proxy, found automatically") whatever is in place, and
    /// takes no change either while saying each was made (seen on a real
    /// run, a "deny" entry for the user on the key). An answer like that is
    /// no answer: taken for one, the setting from before the session looked
    /// in place already at an ending, the copy was dropped, and the relay's
    /// address stayed in use with nothing behind it. A key that is not there
    /// is no bar: the defaults are the truth then.
    ///
    /// This key alone. With the key above it ("Internet Settings") unreadable
    /// and this one readable, Windows says the truth and takes every change
    /// (each key denied by itself on a real run). The check looked at both
    /// keys at first, and threw away true answers there: a put back that had
    /// taken effect was said as not made and written again every other
    /// second, the page blamed another program once the key could be read,
    /// and the phone's return left the session off the phone.
    fn readable() -> bool {
        let path = wide(KEY);
        let mut handle = std::ptr::null_mut();
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_QUERY_VALUE, &mut handle) };
        if rc == 0 {
            unsafe { RegCloseKey(handle) };
        }
        rc != ERROR_ACCESS_DENIED
    }

    impl Os for WinInet {
        /// The setting now: the flags as Settings shows them where Windows can, and the three texts.
        /// None where Windows does not say, or where what Windows says is not the setting ([`readable`]).
        fn query(&self) -> Option<Saved> {
            if !readable() {
                return None;
            }
            for flags_option in [INTERNET_PER_CONN_FLAGS_UI, INTERNET_PER_CONN_FLAGS] {
                let mut opts: [INTERNET_PER_CONN_OPTIONW; 4] = Default::default();
                opts[0].dwOption = flags_option;
                opts[1].dwOption = INTERNET_PER_CONN_PROXY_SERVER;
                opts[2].dwOption = INTERNET_PER_CONN_PROXY_BYPASS;
                opts[3].dwOption = INTERNET_PER_CONN_AUTOCONFIG_URL;
                let mut list = INTERNET_PER_CONN_OPTION_LISTW {
                    dwSize: std::mem::size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
                    pszConnection: std::ptr::null_mut(),
                    dwOptionCount: 4,
                    dwOptionError: 0,
                    pOptions: opts.as_mut_ptr(),
                };
                let mut len = std::mem::size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
                let ok = unsafe {
                    InternetQueryOptionW(
                        std::ptr::null(),
                        INTERNET_OPTION_PER_CONNECTION_OPTION,
                        (&mut list as *mut INTERNET_PER_CONN_OPTION_LISTW).cast(),
                        &mut len,
                    )
                };
                if ok == 0 {
                    continue;
                }
                let text = |o: &INTERNET_PER_CONN_OPTIONW| -> Option<String> {
                    let p = unsafe { o.Value.pszValue };
                    if p.is_null() {
                        return None;
                    }
                    let s = unsafe {
                        let mut n = 0;
                        while *p.add(n) != 0 {
                            n += 1;
                        }
                        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
                    };
                    unsafe { GlobalFree(p.cast()) };
                    Some(s).filter(|s| !s.is_empty())
                };
                let flags = unsafe { opts[0].Value.dwValue };
                return Some(Saved {
                    flags,
                    server: text(&opts[1]),
                    bypass: text(&opts[2]),
                    autoconfig: text(&opts[3]),
                });
            }
            None
        }

        fn apply(&self, s: &Saved) -> Result<(), String> {
            let server = wide(s.server.as_deref().unwrap_or(""));
            let bypass = wide(s.bypass.as_deref().unwrap_or(""));
            let autoconfig = wide(s.autoconfig.as_deref().unwrap_or(""));
            let mut opts: [INTERNET_PER_CONN_OPTIONW; 4] = Default::default();
            opts[0].dwOption = INTERNET_PER_CONN_FLAGS;
            opts[0].Value.dwValue = s.flags;
            opts[1].dwOption = INTERNET_PER_CONN_PROXY_SERVER;
            opts[1].Value.pszValue = server.as_ptr() as *mut u16;
            opts[2].dwOption = INTERNET_PER_CONN_PROXY_BYPASS;
            opts[2].Value.pszValue = bypass.as_ptr() as *mut u16;
            opts[3].dwOption = INTERNET_PER_CONN_AUTOCONFIG_URL;
            opts[3].Value.pszValue = autoconfig.as_ptr() as *mut u16;
            let list = INTERNET_PER_CONN_OPTION_LISTW {
                dwSize: std::mem::size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
                pszConnection: std::ptr::null_mut(),
                dwOptionCount: 4,
                dwOptionError: 0,
                pOptions: opts.as_mut_ptr(),
            };
            let ok = unsafe {
                InternetSetOptionW(
                    std::ptr::null(),
                    INTERNET_OPTION_PER_CONNECTION_OPTION,
                    (&list as *const INTERNET_PER_CONN_OPTION_LISTW).cast(),
                    std::mem::size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32,
                )
            };
            if ok == 0 {
                return Err(format!("Windows refused the proxy setting ({})", std::io::Error::last_os_error()));
            }
            unsafe {
                InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null(), 0);
                InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
            }
            Ok(())
        }

        fn listening(&self, server: &str) -> bool {
            use std::net::{SocketAddr, TcpStream};
            use std::time::Duration;
            server
                .parse::<SocketAddr>()
                .is_ok_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok())
        }
    }
}

/// A stand-in for the system's setting, with every failure the real one has:
/// what the rules are tested over here, and what the sessions' own tests
/// (mod.rs) run on.
#[cfg(test)]
mod fake {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::{Os, Saved, DIRECT, PROXY};

    pub struct Fake {
        pub now: Mutex<Saved>,
        /// The system refuses a change.
        pub refuse: AtomicBool,
        /// The system does not say what the setting is, and takes no change
        /// either while saying each change was made: what real Windows does
        /// when the user's own registry key of the setting cannot be read
        /// (seen for real; Windows' answer then is "no proxy" whatever is in
        /// place, which the app takes for no answer: `win::readable`).
        pub mute: AtomicBool,
        /// The system says a change was made, and changes nothing: what real
        /// Windows does when the user's own registry key of the setting
        /// cannot be written (seen for real: the call returns success).
        pub ignore: AtomicBool,
        /// Something listens at the relay's address.
        pub alive: AtomicBool,
        pub applied: AtomicUsize,
        /// Run once, just before the relay's setting goes in.
        pub before_relay: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Told every relay address, as the address goes in.
        pub on_relay: Mutex<Option<Box<dyn Fn(&str) + Send>>>,
        /// Run once, the instant after the next change of the setting is
        /// written: another hand at the setting at that very moment. Both
        /// kinds were made on real Windows by a second program woken by the
        /// registry write itself: another program's own proxy put in place
        /// before the app looks again, and the key made unreadable, so a
        /// change that took effect cannot be read back.
        pub after_change: Mutex<Option<Box<dyn FnOnce(&Fake) + Send>>>,
    }

    impl Fake {
        pub fn with(now: Saved) -> Arc<Fake> {
            Arc::new(Fake {
                now: Mutex::new(now),
                refuse: AtomicBool::new(false),
                mute: AtomicBool::new(false),
                ignore: AtomicBool::new(false),
                alive: AtomicBool::new(false),
                applied: AtomicUsize::new(0),
                before_relay: Mutex::new(None),
                on_relay: Mutex::new(None),
                after_change: Mutex::new(None),
            })
        }

        pub fn now(&self) -> Saved {
            self.now.lock().unwrap().clone()
        }
    }

    impl Os for Arc<Fake> {
        fn query(&self) -> Option<Saved> {
            (!self.mute.load(Ordering::SeqCst)).then(|| self.now())
        }

        fn apply(&self, s: &Saved) -> Result<(), String> {
            if s.flags & PROXY != 0 {
                if let Some(hook) = self.before_relay.lock().unwrap().take() {
                    hook();
                }
            }
            if self.refuse.load(Ordering::SeqCst) {
                return Err("Windows refused the proxy setting (test)".into());
            }
            if self.ignore.load(Ordering::SeqCst) || self.mute.load(Ordering::SeqCst) {
                return Ok(());
            }
            if let (true, Some(server), Some(told)) = (s.ours(), s.server.as_deref(), self.on_relay.lock().unwrap().as_ref()) {
                told(server);
            }
            *self.now.lock().unwrap() = s.clone();
            self.applied.fetch_add(1, Ordering::SeqCst);
            let other_hand = self.after_change.lock().unwrap().take();
            if let Some(other_hand) = other_hand {
                other_hand(self);
            }
            Ok(())
        }

        fn listening(&self, _server: &str) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
    }

    /// A person's own setting with every part in use: found automatically, a script, a proxy of their own.
    pub fn own() -> Saved {
        Saved {
            flags: DIRECT | 8,
            server: Some("proxy.example:3128".into()),
            bypass: Some("<local>;*.example".into()),
            autoconfig: Some("http://wpad.example/proxy.pac".into()),
        }
    }
}

/// What the sessions' own tests (mod.rs) see of the stand-in setting.
#[cfg(all(windows, test))]
pub(super) mod testing {
    use std::sync::atomic::Ordering;

    use super::{fake, store, Saved, Turn, DIRECT, PROXY};

    /// A clean start: the person's own setting in place, no copy waiting, nobody's turn.
    pub fn reset() {
        let store = store();
        let mut turn = store.alone();
        *turn = Turn::default();
        *store.os.now.lock().unwrap() = fake::own();
        store.os.refuse.store(false, Ordering::SeqCst);
        store.os.mute.store(false, Ordering::SeqCst);
        store.os.ignore.store(false, Ordering::SeqCst);
        store.os.alive.store(false, Ordering::SeqCst);
        *store.os.after_change.lock().unwrap() = None;
        if let Some(file) = &store.file {
            let _ = std::fs::remove_file(file);
            if let Some(dir) = file.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }

    /// The relay address this computer points at, when the setting in place is a relay's.
    pub fn points_at() -> Option<String> {
        let now = store().os.now();
        if now.ours() && now.flags & PROXY != 0 {
            now.server
        } else {
            None
        }
    }

    pub fn is_the_persons_own() -> bool {
        store().os.now() == fake::own()
    }

    pub fn copy_waiting() -> bool {
        store().pending()
    }

    /// How many times the setting has been changed so far.
    pub fn changes() -> usize {
        store().os.applied.load(Ordering::SeqCst)
    }

    /// Another program sets a proxy of its own, the way a proxy tool switched on does: the whole setting.
    pub fn another_program_sets(server: &str) {
        *store().os.now.lock().unwrap() =
            Saved { flags: DIRECT | PROXY, server: Some(server.to_string()), bypass: Some("<local>".into()), autoconfig: None };
    }

    /// The proxy this computer uses now, when it uses one.
    pub fn proxy_in_use() -> Option<String> {
        store().current()
    }

    /// Another program puts a setup script beside whatever is in place, the way a tool that only sets its script does.
    pub fn another_program_adds_a_script(script: &str) {
        let store = store();
        let mut now = store.os.now.lock().unwrap();
        now.flags |= 4;
        now.autoconfig = Some(script.to_string());
    }

    /// The setup script in use now, when one is.
    pub fn script_in_use() -> Option<String> {
        store().os.now().autoconfig
    }

    /// Another hand switches the proxy off and leaves its address where it was: the switch in Windows' Settings.
    pub fn another_hand_switches_the_proxy_off() {
        store().os.now.lock().unwrap().flags &= !PROXY;
    }

    /// Another hand (a tool that puts back what it found, the person in Windows' Settings) puts the setting from before the session back in place.
    pub fn another_hand_puts_the_persons_own_back() {
        *store().os.now.lock().unwrap() = fake::own();
    }

    /// Another program puts the relay's own setting back in place: a tool that found the relay's setting when it began, and gives back what it found when it ends.
    pub fn another_program_gives_the_relays_setting_back(server: &str) {
        *store().os.now.lock().unwrap() = Saved::relay(server);
    }

    /// Windows refuses every change of the setting from here on (true), or takes changes again (false).
    pub fn windows_refuses(refuses: bool) {
        store().os.refuse.store(refuses, Ordering::SeqCst);
    }

    /// Windows does not say what the setting is from here on (true), or says again (false).
    pub fn windows_is_silent(silent: bool) {
        store().os.mute.store(silent, Ordering::SeqCst);
    }

    /// Windows says every change of the setting was made and makes none from here on (true), or takes changes again (false).
    pub fn windows_only_says_done(only: bool) {
        store().os.ignore.store(only, Ordering::SeqCst);
    }

    /// The next change of the setting takes effect and cannot be read back:
    /// Windows stops saying what the setting is the instant after the write
    /// (made for real: the key made unreadable at that instant by a second
    /// program). [`windows_is_silent`] with false lets Windows say again.
    pub fn the_next_change_cannot_be_read_back() {
        *store().os.after_change.lock().unwrap() = Some(Box::new(|os| os.mute.store(true, Ordering::SeqCst)));
    }

    /// Another program puts a proxy of its own in place the instant the
    /// setting is next changed, before the app looks again (made for real: a
    /// program that puts its proxy back whenever the setting changes).
    pub fn another_program_takes_the_setting_at_the_next_change(server: &str) {
        let server = server.to_string();
        *store().os.after_change.lock().unwrap() = Some(Box::new(move |os| {
            *os.now.lock().unwrap() =
                Saved { flags: DIRECT | PROXY, server: Some(server), bypass: Some("<local>".into()), autoconfig: None };
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use super::fake::{own, Fake};
    use super::*;

    /// A folder of its own for one test's copy of the setting, gone when the test ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("oadx-sysproxy-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("internet-proxy-saved.json")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const RELAY: &str = "127.0.0.1:47610";
    const NEXT: &str = "127.0.0.1:47611";
    /// The session of a test that has one.
    const S: u64 = 1;

    /// A store with the session [`S`] begun.
    /// The setting kept on disk to go back to, if one is kept.
    fn kept(store: &Store<Arc<Fake>>) -> Option<Saved> {
        store.load().map(|k| k.setting)
    }

    fn begun(os: &Arc<Fake>, file: Option<PathBuf>) -> Store<Arc<Fake>> {
        let store = Store::new(os.clone(), file);
        store.allow(S);
        store
    }

    #[test]
    fn the_users_setting_is_saved_first_and_put_back_exactly() {
        let folder = Folder::new("exact");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(kept(&store), Some(own()), "the copy is the person's own setting");
        assert_eq!(store.load().and_then(|k| k.relay).as_deref(), Some(RELAY), "with the relay's address beside it");
        assert_eq!(store.current().as_deref(), Some(RELAY));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists(), "the copy goes once the setting is back");
        assert_eq!(store.put_back(), Ok(false), "a second put back has nothing to do");
        assert_eq!(os.now(), own());
    }

    #[test]
    fn with_nowhere_to_keep_a_copy_nothing_changes() {
        let os = Fake::with(own());
        let store = begun(&os, None);
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))));
        assert_eq!(os.now(), own());
        assert_eq!(os.applied.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn when_windows_does_not_say_the_setting_nothing_changes() {
        let folder = Folder::new("mute");
        let os = Fake::with(own());
        os.mute.store(true, Ordering::SeqCst);
        let store = begun(&os, Some(folder.file()));
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))));
        assert_eq!(os.applied.load(Ordering::SeqCst), 0);
        assert!(!folder.file().exists());
    }

    #[test]
    fn a_refusal_from_windows_changes_nothing_and_leaves_no_copy() {
        let folder = Folder::new("refused");
        let os = Fake::with(own());
        os.refuse.store(true, Ordering::SeqCst);
        let store = begun(&os, Some(folder.file()));
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists(), "a copy kept now would only go stale");
    }

    #[test]
    fn a_run_that_ended_without_putting_back_is_repaired_at_the_next_start() {
        let folder = Folder::new("crash");
        let os = Fake::with(own());
        begun(&os, Some(folder.file())).point_at(S, RELAY).unwrap();
        // The app is killed here: the setting still points at the relay, the copy is on disk.
        assert_eq!(os.now(), Saved::relay(RELAY));
        let next = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(next.repair(), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    #[test]
    fn pointing_again_keeps_the_copy_of_the_users_own_setting() {
        let folder = Folder::new("again");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        // The relay came up on another port after the phone was away, the copy still waiting.
        store.point_at(S, NEXT).unwrap();
        assert_eq!(kept(&store), Some(own()), "not the relay's first setting");
        assert_eq!(store.load().and_then(|k| k.relay).as_deref(), Some(NEXT), "the relay's address beside the copy follows the relay");
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    #[test]
    fn a_session_that_waits_for_its_phone_may_point_again() {
        let folder = Folder::new("waiting");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        // The phone goes away: this computer is on its own internet meanwhile.
        assert_eq!(store.put_back_for(S), Ok(true));
        assert_eq!(os.now(), own());
        // The phone is back.
        store.point_at(S, RELAY).unwrap();
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    #[test]
    fn the_relays_own_leftover_is_never_saved_as_the_users() {
        let folder = Folder::new("leftover-saved");
        // A run before could not put the setting back, and its copy is gone.
        let os = Fake::with(Saved::relay("127.0.0.1:47999"));
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(kept(&store), Some(Saved::off()));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), Saved::off());
    }

    #[test]
    fn a_copy_that_cannot_be_read_turns_only_the_relays_own_address_off() {
        let folder = Folder::new("unreadable");
        let os = Fake::with(Saved::relay(RELAY));
        std::fs::write(folder.file(), "{ not json").unwrap();
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), Saved::off());
        assert!(!folder.file().exists());

        // Someone else's setting in place: left as it is.
        let os = Fake::with(own());
        std::fs::write(folder.file(), "{ not json").unwrap();
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), own());
        assert_eq!(os.applied.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_copy_that_cannot_be_read_stays_when_windows_does_not_say_the_setting() {
        let folder = Folder::new("unreadable-mute");
        let os = Fake::with(Saved::relay(RELAY));
        os.mute.store(true, Ordering::SeqCst);
        std::fs::write(folder.file(), "{ not json").unwrap();
        let store = Store::new(os.clone(), Some(folder.file()));
        assert!(store.put_back().is_err(), "nothing was checked, so nothing is called done");
        assert!(folder.file().exists(), "kept, so the next start tries again");
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), Saved::off());
        assert!(!folder.file().exists());
    }

    #[test]
    fn a_put_back_windows_refuses_keeps_the_copy_for_the_next_try() {
        let folder = Folder::new("refused-back");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        os.refuse.store(true, Ordering::SeqCst);
        assert!(store.end(S).is_err());
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert!(folder.file().exists());
        os.refuse.store(false, Ordering::SeqCst);
        // The session has ended all the same: the next try is anyone's (the button, the quit, the next start).
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), own());
    }

    #[test]
    fn the_relays_address_left_with_no_copy_and_no_relay_is_turned_off() {
        let folder = Folder::new("leftover");
        let os = Fake::with(Saved::relay(RELAY));
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.put_back(), Ok(true), "the next start, and the Put back button, repair it");
        assert_eq!(os.now(), Saved::off());
        // The same with no folder at all.
        let os = Fake::with(Saved::relay(RELAY));
        assert_eq!(Store::new(os.clone(), None).put_back(), Ok(true));
        assert_eq!(os.now(), Saved::off());
    }

    #[test]
    fn a_relay_that_is_running_is_left_alone_by_a_copy_of_the_app_that_did_not_start_it() {
        let folder = Folder::new("alive");
        let os = Fake::with(Saved::relay(RELAY));
        os.alive.store(true, Ordering::SeqCst);
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.put_back(), Ok(false));
        assert_eq!(os.now(), Saved::relay(RELAY));
    }

    #[test]
    fn with_no_copy_someone_elses_setting_is_never_touched() {
        let folder = Folder::new("not-ours");
        for theirs in [own(), Saved::off(), Saved { server: Some("127.0.0.1:8888".into()), flags: DIRECT | PROXY, bypass: None, autoconfig: None }] {
            let os = Fake::with(theirs.clone());
            let store = Store::new(os.clone(), Some(folder.file()));
            assert_eq!(store.put_back(), Ok(false));
            assert_eq!(os.now(), theirs);
            assert_eq!(os.applied.load(Ordering::SeqCst), 0);
        }
    }

    /// Stop pressed while a start is between keeping the copy and pointing:
    /// whichever goes first, the end is the person's own setting and no copy
    /// left over, never the relay's address with nothing to put back.
    #[test]
    fn a_stop_in_the_middle_of_pointing_still_ends_on_the_users_setting() {
        let folder = Folder::new("race");
        let os = Fake::with(own());
        let store = Arc::new(begun(&os, Some(folder.file())));
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let stopper = {
            let store = store.clone();
            std::thread::spawn(move || {
                go_rx.recv().unwrap();
                let r = store.end(S);
                let _ = done_tx.send(());
                r
            })
        };
        // Just before the relay's setting goes in, the stop runs, and gets a moment to finish if nothing holds it.
        *os.before_relay.lock().unwrap() = Some(Box::new(move || {
            go_tx.send(()).unwrap();
            let _ = done_rx.recv_timeout(Duration::from_millis(400));
        }));
        store.point_at(S, RELAY).unwrap();
        stopper.join().unwrap().unwrap();
        // The start then learns of the stop and puts back, as mod.rs's `point` does.
        store.put_back_for(S).unwrap();
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    // ── one session after another ──

    /// Stop, and Start right behind it: the end of the old session is still
    /// going on (its relay closing) when the new session has pointed. The old
    /// session's last put back must not take the new session's pointing away.
    #[test]
    fn the_end_of_one_session_never_undoes_the_pointing_of_the_next() {
        let folder = Folder::new("next");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        // Stop: the first put back of the old session's end.
        assert_eq!(store.put_back_for(S), Ok(true));
        // The next session begins and points before the old session's end has finished.
        store.allow(2);
        store.point_at(2, NEXT).unwrap();
        // The old session's end goes on to its last put back.
        assert_eq!(store.end(S), Ok(false), "nothing of the old session's is left to put back");
        assert_eq!(os.now(), Saved::relay(NEXT), "the next session's pointing stands");
        assert_eq!(kept(&store), Some(own()), "and the copy of the person's own setting with it");
        // Whatever else of the old session comes in late changes nothing either.
        assert_eq!(store.put_back_for(S), Ok(false));
        assert_eq!(store.point_at(S, RELAY), Err(Refused::NotYours));
        assert_eq!(os.now(), Saved::relay(NEXT));
        assert_eq!(store.end(2), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// A start cancelled as its last step was on its way: the step comes in
    /// after the session has ended, and must not point.
    #[test]
    fn a_session_that_has_ended_cannot_point() {
        let folder = Folder::new("ended");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        assert_eq!(store.end(S), Ok(false));
        assert_eq!(store.point_at(S, RELAY), Err(Refused::NotYours));
        assert_eq!(os.now(), own());
        assert_eq!(os.applied.load(Ordering::SeqCst), 0);
        assert!(!folder.file().exists(), "no copy is kept for a pointing that did not happen");
    }

    /// A new session takes over while the one before still points (its end
    /// has not got to its put back yet): the new one starts from the person's
    /// own setting, and the old one is out.
    #[test]
    fn a_new_session_starts_from_the_users_own_setting() {
        let folder = Folder::new("takeover");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        store.allow(2);
        assert_eq!(os.now(), own(), "the old session's pointing is undone as the new one begins");
        assert!(!folder.file().exists());
        assert_eq!(store.point_at(S, RELAY), Err(Refused::NotYours));
        assert_eq!(store.end(S), Ok(false));
        store.point_at(2, NEXT).unwrap();
        assert_eq!(os.now(), Saved::relay(NEXT));
        assert_eq!(store.end(2), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// The app closes: the setting goes back, and a start still on its way
    /// in the last moment does not point this computer at a relay that is
    /// about to be gone.
    #[test]
    fn once_the_app_has_closed_nothing_points() {
        let folder = Folder::new("closed");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.close(), Ok(true));
        assert_eq!(os.now(), own());
        assert_eq!(store.point_at(S, RELAY), Err(Refused::NotYours));
        store.allow(2);
        assert_eq!(store.point_at(2, NEXT), Err(Refused::NotYours));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// Many sessions one after the other, each stopped while its start may
    /// still be on its way, and no waiting for a start to come in before the
    /// next session begins. No start points this computer at its relay once
    /// its session's end has returned, and at the very end the setting is the
    /// person's own.
    #[test]
    fn starts_and_stops_in_any_order_never_point_after_the_end() {
        use std::sync::atomic::AtomicU64;

        let folder = Folder::new("many");
        let os = Fake::with(own());
        let store = Arc::new(Store::new(os.clone(), Some(folder.file())));
        // The last session whose end has returned, and the sessions seen pointing after that.
        let ended = Arc::new(AtomicU64::new(0));
        let late_points = Arc::new(Mutex::new(Vec::<u64>::new()));
        *os.on_relay.lock().unwrap() = Some(Box::new({
            let (ended, late_points) = (ended.clone(), late_points.clone());
            move |server| {
                let session: u64 = server.rsplit(':').next().unwrap().parse::<u64>().unwrap() - 47_000;
                if ended.load(Ordering::SeqCst) >= session {
                    late_points.lock().unwrap().push(session);
                }
            }
        }));
        let mut starts = Vec::new();
        for session in 1..=200u64 {
            store.allow(session);
            starts.push({
                let store = store.clone();
                std::thread::spawn(move || {
                    // Its start gets to the pointing at some moment around the stop, before or after.
                    std::thread::sleep(Duration::from_micros(session * 613 % 2_500));
                    let _ = store.point_at(session, &format!("127.0.0.1:{}", 47_000 + session));
                    // What mod.rs's `point` does when it finds its session gone.
                    let _ = store.put_back_for(session);
                })
            });
            std::thread::sleep(Duration::from_micros(session * 389 % 1_500));
            store.put_back_for(session).unwrap();
            store.end(session).unwrap();
            ended.store(session, Ordering::SeqCst);
        }
        for start in starts {
            start.join().unwrap();
        }
        let late = late_points.lock().unwrap().clone();
        assert!(late.is_empty(), "sessions that pointed after their end had returned: {late:?}");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    // ── another program's setting (the second audit's recommendation) ──

    /// What a proxy tool sets when it is switched on: a proxy of its own, with its own exceptions.
    fn theirs() -> Saved {
        Saved {
            flags: DIRECT | PROXY,
            server: Some("127.0.0.1:7890".into()),
            bypass: Some("localhost;127.*;<local>".into()),
            autoconfig: None,
        }
    }

    /// Another program sets a proxy of its own while the relay has the
    /// setting, and the session ends. The other program's proxy is left
    /// exactly as it is, by every ending there is; the copy of the setting
    /// from before stays, and the Put back button is what puts it back.
    #[test]
    fn another_programs_proxy_is_left_in_place_when_the_session_ends() {
        let folder = Folder::new("theirs");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        let changes = os.applied.load(Ordering::SeqCst);
        // Stop: the two steps of a session's end.
        assert_eq!(store.put_back_for(S), Ok(false));
        assert_eq!(store.end(S), Ok(false), "nothing was put back");
        assert_eq!(os.now(), theirs(), "the other program's proxy is as that program set it");
        assert_eq!(os.applied.load(Ordering::SeqCst), changes, "the setting was not touched at all");
        assert_eq!(kept(&store), Some(own()), "the copy of the setting from before is kept");
        assert_eq!(store.kept_beside().as_deref(), Some("127.0.0.1:7890"), "and the page can say whose proxy is in place");
        // Nothing puts the copy back by itself after: not the quit, and not the next start.
        assert_eq!(store.close(), Ok(false));
        let next = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(next.repair(), Ok(false));
        assert_eq!(os.now(), theirs());
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        assert_eq!(next.kept_beside().as_deref(), Some("127.0.0.1:7890"));
        // The Put back button does.
        assert_eq!(next.put_back(), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
        assert_eq!(next.kept_beside(), None);
    }

    /// The relay's own setting is still what is in place, however it was
    /// edited meanwhile: switched off with the address left where it was,
    /// an exception added in Windows' Settings, "find a proxy automatically"
    /// switched on beside it. The relay's address is still the one named, so
    /// the setting from before goes back, whole.
    #[test]
    fn the_relays_setting_switched_off_or_edited_still_goes_back_whole() {
        let edits: [(&str, fn(&mut Saved)); 3] = [
            ("switched off", |s| s.flags = DIRECT),
            ("an exception added", |s| s.bypass = Some(format!("{BYPASS};*.example"))),
            ("found automatically, switched on beside the address", |s| s.flags |= 8),
        ];
        for (what, edit) in edits {
            let folder = Folder::new("edited");
            let os = Fake::with(own());
            let store = begun(&os, Some(folder.file()));
            store.point_at(S, RELAY).unwrap();
            edit(&mut os.now.lock().unwrap());
            assert_eq!(store.kept_beside(), None, "{what}: still the relay's setting, an ending puts the copy back");
            assert_eq!(store.end(S), Ok(true), "{what}");
            assert_eq!(os.now(), own(), "{what}");
            assert!(!folder.file().exists(), "{what}");
        }
    }

    /// Another program takes the proxy away altogether, the address too:
    /// that program's setting, and left as it is.
    #[test]
    fn a_setting_another_program_cleared_is_left_cleared() {
        let folder = Folder::new("cleared");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = Saved::off();
        assert_eq!(store.end(S), Ok(false));
        assert_eq!(os.now(), Saved::off());
        assert_eq!(kept(&store), Some(own()));
        assert_eq!(store.kept_beside().as_deref(), Some(""), "no proxy in use now, and the copy waits");
    }

    /// Another program's proxy on this computer at a port of its own, put in
    /// place of the relay's address with the rest of the setting left as the
    /// relay made it: the address is not the relay's, so the setting is not.
    #[test]
    fn a_proxy_on_this_computer_at_another_port_is_not_the_relays() {
        let folder = Folder::new("lookalike");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        let lookalike = Saved { server: Some("127.0.0.1:8888".into()), ..Saved::relay(RELAY) };
        assert!(lookalike.ours(), "by its look alone the setting would pass for the relay's");
        *os.now.lock().unwrap() = lookalike.clone();
        assert_eq!(store.end(S), Ok(false));
        assert_eq!(os.now(), lookalike, "left as it is");
        assert_eq!(kept(&store), Some(own()));
    }

    /// Another program puts a setup script in and leaves the relay's address
    /// where it was. The script is that program's and stays; the relay's
    /// address must not stay in use with no relay behind it, and goes.
    #[test]
    fn a_setup_script_beside_the_relays_address_stays_and_the_address_goes() {
        let folder = Folder::new("script");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        let script = "http://127.0.0.1:1080/proxy.pac";
        {
            let mut now = os.now.lock().unwrap();
            now.flags |= 4;
            now.autoconfig = Some(script.into());
        }
        assert_eq!(store.end(S), Ok(false), "the setting from before was not put back");
        let left = Saved { flags: DIRECT | 4, server: None, bypass: None, autoconfig: Some(script.into()) };
        assert_eq!(os.now(), left, "the script and its switch stay, the relay's address and exceptions are gone");
        assert_eq!(kept(&store), Some(own()));
        assert_eq!(store.kept_beside().as_deref(), Some(script));
        // Every ending after leaves all of that alone.
        let changes = os.applied.load(Ordering::SeqCst);
        assert_eq!(store.close(), Ok(false));
        assert_eq!(os.now(), left);
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        // And Put back is still there.
        let next = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(next.put_back(), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// A copy kept beside another program's setting gives way when the next
    /// session starts: nobody pressed Put back in between, so that session
    /// goes back, at its own end, to what was in place at its own start.
    #[test]
    fn the_next_session_goes_back_to_what_was_in_place_at_its_own_start() {
        let folder = Folder::new("next-start");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        assert_eq!(store.end(S), Ok(false));
        // The next session, with the other program's proxy still in place.
        store.allow(2);
        assert_eq!(os.now(), theirs(), "a session's beginning changes nothing");
        store.point_at(2, NEXT).unwrap();
        assert_eq!(os.now(), Saved::relay(NEXT));
        assert_eq!(kept(&store), Some(theirs()), "the setting in place at this session's start, not the one from before the session before");
        assert_eq!(store.end(2), Ok(true));
        assert_eq!(os.now(), theirs(), "back to what this session found");
        assert!(!folder.file().exists());
    }

    /// The same across a restart of the app: the copy on disk is from a run
    /// before, another program's setting is in place, and a session starts.
    #[test]
    fn a_copy_from_a_run_before_gives_way_too_and_a_crashs_copy_does_not() {
        let folder = Folder::new("run-before");
        let os = Fake::with(own());
        begun(&os, Some(folder.file())).point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        // The app is closed and started again; nobody presses anything.
        let next = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(next.repair(), Ok(false));
        next.allow(1);
        next.point_at(1, NEXT).unwrap();
        assert_eq!(kept(&next), Some(theirs()));
        assert_eq!(next.end(1), Ok(true));
        assert_eq!(os.now(), theirs());

        // A run that was killed while pointing: the relay's own setting is in place, so the copy
        // is the person's own, and a session started before any repair keeps it.
        let folder = Folder::new("run-killed");
        let os = Fake::with(own());
        begun(&os, Some(folder.file())).point_at(S, RELAY).unwrap();
        let next = Store::new(os.clone(), Some(folder.file()));
        next.allow(1);
        next.point_at(1, NEXT).unwrap();
        assert_eq!(kept(&next), Some(own()), "not the relay's setting the killed run left");
        assert_eq!(next.end(1), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// "Use again", pressed after another program changed the setting: the
    /// session points again over the other program's setting, by the
    /// person's own choice, and at its end goes back to the setting from its
    /// start, the copy it kept then.
    #[test]
    fn use_again_keeps_the_copy_the_session_began_with() {
        let folder = Folder::new("use-again");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        store.point_at(S, RELAY).unwrap();
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(kept(&store), Some(own()), "the copy from the session's start");
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// The phone goes away while another program's setting is in place: the
    /// wait leaves that setting too, and the session keeps its copy for a
    /// "Use again" later.
    #[test]
    fn a_wait_for_the_phone_leaves_another_programs_setting_too() {
        let folder = Folder::new("wait-theirs");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        let changes = os.applied.load(Ordering::SeqCst);
        // The probe asks again every other second while the session waits.
        for _ in 0..3 {
            assert_eq!(store.put_back_for(S), Ok(false));
        }
        assert_eq!(os.now(), theirs());
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        assert_eq!(kept(&store), Some(own()));
        // The phone is back, and the person presses "Use again".
        store.point_at(S, NEXT).unwrap();
        assert_eq!(kept(&store), Some(own()));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// A new session begins while the one before still holds the setting,
    /// with another program's proxy in place: beginning leaves that proxy.
    #[test]
    fn a_new_session_beginning_leaves_another_programs_setting_in_place() {
        let folder = Folder::new("takeover-theirs");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        store.allow(2);
        assert_eq!(os.now(), theirs());
        assert_eq!(store.end(S), Ok(false), "the old session is out");
        assert_eq!(os.now(), theirs());
    }

    /// When Windows does not say what is in place, an ending tries to put
    /// the copy back (the relay's pointing is the last thing known to be
    /// there), cannot tell whether the setting changed, and keeps the copy
    /// for the next try.
    ///
    /// Real Windows does not say what the setting is when the user's own
    /// registry key of the setting cannot be read, and takes no change then
    /// either, while saying each change was made (seen on a real run). This
    /// test had a Windows that was silent and took the change all the same,
    /// a Windows nobody has seen, and passed with it: on the real one the
    /// ending dropped its copy, the relay's address stayed in use with no
    /// relay behind it, and nothing was left to put back what the person had.
    #[test]
    fn an_ending_that_cannot_see_the_setting_keeps_the_copy_for_the_next_try() {
        let folder = Folder::new("blind-end");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        os.mute.store(true, Ordering::SeqCst);
        assert!(store.end(S).is_err(), "nothing can be checked, so nothing is called done");
        assert!(folder.file().exists(), "the copy is kept");
        assert!(store.put_back().is_err(), "the person's own Put back cannot be checked either");
        assert!(folder.file().exists());
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(os.now(), Saved::relay(RELAY), "and nothing was changed");
        // The next try is anyone's: the button, the quit, the next start.
        assert_eq!(store.repair(), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// A change Windows cannot be asked about afterwards is not known to be
    /// made, whoever asks for the change: the wait of a session, "Use
    /// again", a session's end, the app closing. Each fails, changes
    /// nothing and keeps the copy of the setting from before, so the next
    /// try, with Windows saying what the setting is again, puts back what
    /// the person had.
    ///
    /// Before (seen on a real run, the registry key of the setting made
    /// unreadable for a moment): each was taken for done on Windows' word.
    #[test]
    fn a_change_windows_cannot_be_asked_about_is_not_known_to_be_made() {
        let folder = Folder::new("unseen-change");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        let changes = os.applied.load(Ordering::SeqCst);
        os.mute.store(true, Ordering::SeqCst);
        assert!(store.wait_for(S, RELAY).is_err(), "the wait's put back");
        assert!(store.put_back_for(S).is_err(), "the same put back, tried again");
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))), "Use again");
        assert_eq!(kept(&store), Some(own()), "the copy is still the setting from before the session");
        assert!(store.end(S).is_err(), "the session's end");
        assert!(store.close().is_err(), "the app closing");
        assert_eq!(os.applied.load(Ordering::SeqCst), changes, "nothing was changed");
        assert_eq!(kept(&store), Some(own()));
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(store.repair(), Ok(true), "the next start");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// A copy an earlier build kept has no address of the relay with it: it
    /// is read all the same, and the relay's setting is known by its look.
    #[test]
    fn a_copy_without_the_relays_address_is_read_and_goes_by_the_relays_look() {
        let folder = Folder::new("old-copy");
        let as_before = serde_json::to_string(&own()).unwrap();
        assert!(!as_before.contains("relay"));
        // The relay's setting in place: a run that ended without putting back.
        let os = Fake::with(Saved::relay(RELAY));
        std::fs::write(folder.file(), &as_before).unwrap();
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.load(), Some(Kept { setting: own(), relay: None }));
        assert_eq!(store.repair(), Ok(true));
        assert_eq!(os.now(), own());
        // Another program's setting in place: left.
        let os = Fake::with(theirs());
        std::fs::write(folder.file(), &as_before).unwrap();
        let store = Store::new(os.clone(), Some(folder.file()));
        assert_eq!(store.repair(), Ok(false));
        assert_eq!(os.now(), theirs());
        assert!(folder.file().exists());
    }

    /// Keeping the new setting: the copy goes, the setting in place stays as it is.
    #[test]
    fn keeping_the_new_setting_drops_the_copy_and_touches_nothing() {
        let folder = Folder::new("keep");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        assert_eq!(store.end(S), Ok(false));
        let changes = os.applied.load(Ordering::SeqCst);
        assert_eq!(store.forget(), Ok(true));
        assert_eq!(os.now(), theirs());
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        assert!(!folder.file().exists());
        assert_eq!(store.kept_beside(), None);
        assert_eq!(store.forget(), Ok(false), "nothing left to drop");
        assert_eq!(store.put_back(), Ok(false), "and nothing left to put back");
        assert_eq!(os.now(), theirs());

        // With the relay's own address left in use and nothing listening there, dropping the copy
        // still turns that address off: no setting is left pointing at nothing.
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.forget(), Ok(true));
        assert_eq!(os.now(), Saved::off());
    }

    /// A pointing Windows refuses, with a copy from before on disk: the copy
    /// is as it was, with the relay's address it had, not the new one.
    #[test]
    fn a_pointing_windows_refuses_leaves_the_copy_as_it_was() {
        let folder = Folder::new("refused-next");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        assert_eq!(store.end(S), Ok(false));
        let before = store.load();
        assert_eq!(before, Some(Kept { setting: own(), relay: Some(RELAY.into()) }));
        store.allow(2);
        os.refuse.store(true, Ordering::SeqCst);
        assert!(matches!(store.point_at(2, NEXT), Err(Refused::Failed(_))));
        assert_eq!(os.now(), theirs());
        assert_eq!(store.load(), before, "the copy from before is as it was");
        os.refuse.store(false, Ordering::SeqCst);
        assert_eq!(store.put_back(), Ok(true), "and Put back still has it");
        assert_eq!(os.now(), own());
    }

    /// What an ending does, for each setting it may find, said in one place.
    #[test]
    fn what_goes_back_depends_on_whose_proxy_the_setting_names() {
        let relay = Saved::relay(RELAY);
        let cases: [(&str, Saved, Back); 8] = [
            ("the relay's, untouched", relay.clone(), Back::Whole),
            ("the relay's, switched off", Saved { flags: DIRECT, ..relay.clone() }, Back::Whole),
            ("the relay's, an exception added", Saved { bypass: Some("<local>;*.example".into()), ..relay.clone() }, Back::Whole),
            ("the relay's address with a setup script beside it", Saved { flags: DIRECT | PROXY | 4, autoconfig: Some("http://wpad/x.pac".into()), ..relay.clone() }, Back::RelaysPartOnly),
            ("another proxy", theirs(), Back::Nothing),
            ("another proxy on this computer, the rest left as the relay made it", Saved { server: Some("127.0.0.1:8888".into()), ..relay.clone() }, Back::Nothing),
            ("no proxy and no address", Saved::off(), Back::Nothing),
            ("a setup script alone", Saved { flags: DIRECT | 4, server: None, bypass: None, autoconfig: Some("http://wpad/x.pac".into()) }, Back::Nothing),
        ];
        for (what, now, back) in cases {
            assert_eq!(Back::of(&now, Some(RELAY)), back, "{what}");
        }
        // With no address kept (an earlier build's copy), the relay's look is what there is to go by.
        assert_eq!(Back::of(&Saved::relay("127.0.0.1:47999"), None), Back::Whole);
        assert_eq!(Back::of(&theirs(), None), Back::Nothing);
    }

    /// The setting in place is already the one from before the session,
    /// though not by the app's hand: a tool that puts back what it found, or
    /// the person in Windows' Settings. Nothing is left to put back and
    /// nothing to offer, so the copy goes and the page says nothing.
    #[test]
    fn a_setting_already_as_before_leaves_nothing_to_offer() {
        let folder = Folder::new("already-back");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = own();
        let changes = os.applied.load(Ordering::SeqCst);
        assert_eq!(store.kept_beside(), None, "the setting in place is the one from before: nothing to say");
        assert_eq!(store.end(S), Ok(false), "nothing was put back by the app");
        assert_eq!(os.now(), own());
        assert_eq!(os.applied.load(Ordering::SeqCst), changes, "and nothing was changed");
        assert!(!folder.file().exists(), "the copy has nothing left to do");
    }

    // ── the phone's return, by itself (the third audit) ──

    /// A session points, something is done to the setting, the phone goes
    /// away (the wait's put back), something is done to the setting again,
    /// and the phone is back: what the return does by itself.
    fn a_return(
        name: &str,
        before_the_wait: impl Fn(&mut Saved),
        while_waiting: impl Fn(&mut Saved),
    ) -> (Folder, Arc<Fake>, Store<Arc<Fake>>, Result<bool, Refused>) {
        let folder = Folder::new(name);
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        before_the_wait(&mut os.now.lock().unwrap());
        store.put_back_for(S).unwrap();
        while_waiting(&mut os.now.lock().unwrap());
        let changes = os.applied.load(Ordering::SeqCst);
        let back = store.point_again(S, RELAY);
        if back == Ok(false) {
            assert_eq!(os.applied.load(Ordering::SeqCst), changes, "{name}: a return that leaves the setting does not touch it");
        }
        (folder, os, store, back)
    }

    fn nothing(_: &mut Saved) {}

    /// Nobody else at the setting: the wait put the setting from before
    /// back, the setting is still that, and the phone's return points again.
    #[test]
    fn the_phones_return_points_where_the_setting_is_as_the_wait_left_it() {
        let (folder, os, store, back) = a_return("return-own", nothing, nothing);
        assert_eq!(back, Ok(true));
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(kept(&store), Some(own()), "the copy for the end is the setting from before again");
        // And again, the next time the phone goes and comes back.
        assert_eq!(store.put_back_for(S), Ok(true));
        assert_eq!(os.now(), own());
        assert_eq!(store.point_again(S, RELAY), Ok(true));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// Every setting another hand made is left by the phone's return: made
    /// while the relay had the setting (the session need not have noticed),
    /// or while the session waited. What is in place, and whether the copy
    /// of the setting from before is still kept for Put back.
    #[test]
    fn the_phones_return_leaves_every_setting_another_hand_made() {
        let script = "http://127.0.0.1:1080/proxy.pac";
        let with_script = |s: &mut Saved| {
            s.flags |= 4;
            s.autoconfig = Some(script.into());
        };
        let script_alone = Saved { flags: DIRECT | 4, server: None, bypass: None, autoconfig: Some(script.into()) };
        let exception_added = Saved { bypass: Some("<local>;*.example;*.lan".into()), ..own() };

        // While the relay had the setting: the wait leaves it, and so does the return.
        let (_f, os, store, back) = a_return("return-theirs-before", |s| *s = theirs(), nothing);
        assert_eq!(back, Ok(false), "another proxy, set while the relay had the setting");
        assert_eq!(os.now(), theirs());
        assert_eq!(kept(&store), Some(own()), "the copy is kept for Put back");

        let (_f, os, store, back) = a_return("return-script", with_script, nothing);
        assert_eq!(back, Ok(false), "a setup script put beside the relay's address");
        assert_eq!(os.now(), script_alone, "the script stays, the relay's address went at the wait and is not put in again");
        assert_eq!(kept(&store), Some(own()));

        let (f, os, _store, back) = a_return("return-switched-off", |s| s.flags = DIRECT, nothing);
        assert_eq!(back, Ok(false), "the relay's proxy switched off, its address left in place");
        assert_eq!(os.now(), own(), "the wait put the setting from before in its place, and no proxy is switched on again");
        assert!(!f.file().exists());

        let (f, os, _store, back) = a_return("return-put-back-by-another", |s| *s = own(), nothing);
        assert_eq!(back, Ok(false), "the setting from before, put back by another hand");
        assert_eq!(os.now(), own());
        assert!(!f.file().exists());

        // While the session waited: the app had put the setting from before back, and no copy is left.
        let (f, os, _store, back) = a_return("return-theirs-waiting", nothing, |s| *s = theirs());
        assert_eq!(back, Ok(false), "another proxy, set while the session waited");
        assert_eq!(os.now(), theirs());
        assert!(!f.file().exists());

        let (_f, os, _store, back) = a_return("return-cleared-waiting", nothing, |s| *s = Saved::off());
        assert_eq!(back, Ok(false), "every proxy taken away while the session waited");
        assert_eq!(os.now(), Saved::off());

        let (_f, os, _store, back) = a_return("return-edited-waiting", nothing, |s| s.bypass = Some("<local>;*.example;*.lan".into()));
        assert_eq!(back, Ok(false), "one exception added to the setting from before while the session waited: a change is a change");
        assert_eq!(os.now(), exception_added);

        let (_f, os, _store, back) = a_return("return-other-copy", nothing, |s| *s = Saved::relay(NEXT));
        assert_eq!(back, Ok(false), "another copy of the app, pointing at a relay of its own, while the session waited");
        assert_eq!(os.now(), Saved::relay(NEXT));
    }

    /// After a return that left another program's setting, the session goes
    /// on, and its end still goes by what is in place.
    #[test]
    fn a_session_goes_on_and_ends_by_the_rules_after_a_return_that_left_the_setting() {
        // The other program's proxy came while the relay had the setting: kept through the wait, the return and the end.
        let (f, os, store, back) = a_return("return-then-end", |s| *s = theirs(), nothing);
        assert_eq!(back, Ok(false));
        let changes = os.applied.load(Ordering::SeqCst);
        // The phone goes and comes back again: nothing changes.
        assert_eq!(store.put_back_for(S), Ok(false));
        assert_eq!(store.point_again(S, RELAY), Ok(false));
        assert_eq!(store.end(S), Ok(false));
        assert_eq!(os.now(), theirs());
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        assert_eq!(store.kept_beside().as_deref(), Some("127.0.0.1:7890"), "the page offers Put back and Keep");
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!f.file().exists());

        // The other program's proxy came while the session waited, and then went again, the
        // setting back as the wait had left it: nobody else has the setting now.
        let (_f, os, store, back) = a_return("return-then-gone", nothing, |s| *s = theirs());
        assert_eq!(back, Ok(false));
        *os.now.lock().unwrap() = own();
        assert_eq!(store.point_again(S, RELAY), Ok(false), "what the wait wrote no longer counts once another hand has been at the setting");
        // "Use again" is the way from here.
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// The wait's put back that Windows refuses leaves the relay's proxy in
    /// use. Nobody else has the setting: the return goes on with it, an
    /// exception added to it meanwhile or not.
    #[test]
    fn the_phones_return_goes_on_with_the_relays_proxy_where_the_put_back_has_not_worked() {
        for edited in [false, true] {
            let folder = Folder::new("return-refused");
            let os = Fake::with(own());
            let store = begun(&os, Some(folder.file()));
            store.point_at(S, RELAY).unwrap();
            os.refuse.store(true, Ordering::SeqCst);
            assert!(store.put_back_for(S).is_err());
            os.refuse.store(false, Ordering::SeqCst);
            if edited {
                os.now.lock().unwrap().bypass = Some(format!("{BYPASS};*.example"));
            }
            assert_eq!(store.point_again(S, RELAY), Ok(true), "edited: {edited}");
            assert_eq!(os.now(), Saved::relay(RELAY));
            assert_eq!(kept(&store), Some(own()), "the copy from the session's start");
            assert_eq!(store.end(S), Ok(true));
            assert_eq!(os.now(), own());
        }
        // A put back that works at its second try counts from then on.
        let folder = Folder::new("return-retried");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        os.refuse.store(true, Ordering::SeqCst);
        assert!(store.put_back_for(S).is_err());
        os.refuse.store(false, Ordering::SeqCst);
        assert_eq!(store.put_back_for(S), Ok(true));
        *os.now.lock().unwrap() = theirs();
        assert_eq!(store.point_again(S, RELAY), Ok(false));
        assert_eq!(os.now(), theirs());
    }

    /// The wait's put back, asked a second time with nothing left to do,
    /// does not forget what the first one wrote.
    #[test]
    fn a_second_put_back_of_the_same_wait_keeps_what_the_first_wrote() {
        let folder = Folder::new("return-twice");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.put_back_for(S), Ok(true));
        assert_eq!(store.put_back_for(S), Ok(false), "nothing left to put back");
        assert_eq!(store.point_again(S, RELAY), Ok(true));
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// A return that cannot see the setting changes nothing, and says so:
    /// the session waits on and tries again.
    #[test]
    fn a_return_that_cannot_see_the_setting_changes_nothing() {
        let folder = Folder::new("return-mute");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.put_back_for(S), Ok(true));
        let changes = os.applied.load(Ordering::SeqCst);
        os.mute.store(true, Ordering::SeqCst);
        assert!(matches!(store.point_again(S, RELAY), Err(Refused::Failed(_))));
        assert_eq!(os.applied.load(Ordering::SeqCst), changes);
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(store.point_again(S, RELAY), Ok(true));
    }

    /// Only the session whose turn it is may point again, and what one
    /// session's wait wrote is nothing to the next session.
    #[test]
    fn the_return_of_a_session_that_has_ended_points_nothing() {
        let folder = Folder::new("return-ended");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.put_back_for(S), Ok(true));
        assert_eq!(store.end(S), Ok(false));
        assert_eq!(store.point_again(S, RELAY), Err(Refused::NotYours));
        // The next session has not pointed yet: a return has nothing to go by, and points nothing.
        store.allow(2);
        assert_eq!(store.point_again(2, NEXT), Ok(false));
        assert_eq!(os.now(), own());
        // The first session's return, late, is still nobody's.
        assert_eq!(store.point_again(S, RELAY), Err(Refused::NotYours));
        // Once the app has closed, nothing points.
        store.point_at(2, NEXT).unwrap();
        assert_eq!(store.put_back_for(2), Ok(true));
        assert_eq!(store.close(), Ok(false));
        assert_eq!(store.point_again(2, NEXT), Err(Refused::NotYours));
        assert_eq!(os.now(), own());
    }

    // ── a change Windows only says it made (found on real Windows, the sixth review's round) ──

    /// Real Windows, with the user's own registry key of the setting made
    /// unwritable: the call says the change is made, and the setting stays as
    /// it was. No change is taken for made on Windows' word alone: the
    /// setting is read back, and a setting that is still the one from before
    /// the call is a change that was not made.
    ///
    /// Before, the app believed Windows. A wait's put back that Windows only
    /// said it made dropped the copy of the setting from before, with the
    /// relay's setting still in place: apps went on asking a relay with no
    /// phone behind it, the page said the computer was on its own internet,
    /// and the session's end then put "no proxy" in place where the setting
    /// from before had been (all seen on a real run).
    #[test]
    fn a_change_windows_only_says_it_made_is_no_change() {
        let folder = Folder::new("only-said");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));

        // Pointing: nothing changed, the caller is told, and no copy is left behind to go stale.
        os.ignore.store(true, Ordering::SeqCst);
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))), "the pointing is not taken for done");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
        os.ignore.store(false, Ordering::SeqCst);
        store.point_at(S, RELAY).unwrap();

        // The put back of a wait: the relay's setting stays, so the copy stays, and the next try does the put back.
        os.ignore.store(true, Ordering::SeqCst);
        assert!(store.put_back_for(S).is_err(), "the put back is not taken for done");
        assert!(store.wait_for(S, RELAY).is_err(), "nor by the wait that asks what the put back found");
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(kept(&store), Some(own()), "the copy of the setting from before is still there");
        os.ignore.store(false, Ordering::SeqCst);
        assert_eq!(store.put_back_for(S), Ok(true));
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());

        // The phone's return: not pointed, and said as such; the next try points.
        os.ignore.store(true, Ordering::SeqCst);
        assert!(matches!(store.point_again(S, RELAY), Err(Refused::Failed(_))), "the return is not taken for done");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
        os.ignore.store(false, Ordering::SeqCst);
        assert_eq!(store.point_again(S, RELAY), Ok(true));
        assert_eq!(os.now(), Saved::relay(RELAY));

        // The end of the session: the copy stays, and the next start of the app repairs.
        os.ignore.store(true, Ordering::SeqCst);
        assert!(store.end(S).is_err(), "the end is not taken for done");
        assert_eq!(kept(&store), Some(own()));
        os.ignore.store(false, Ordering::SeqCst);
        assert_eq!(store.repair(), Ok(true));
        assert_eq!(os.now(), own(), "the setting from before the session, not a guess at one");
        assert!(!folder.file().exists());

        // A leftover of the relay's with no copy: turned off only when Windows really turns the address off.
        *os.now.lock().unwrap() = Saved::relay(RELAY);
        os.ignore.store(true, Ordering::SeqCst);
        assert!(store.repair().is_err());
        os.ignore.store(false, Ordering::SeqCst);
        assert_eq!(store.repair(), Ok(true));
        assert_eq!(os.now(), Saved::off());
    }

    /// The check is on what changed, not on Windows' taste. A change that
    /// leaves nothing to change is made, with Windows taking changes or not:
    /// the relay's own setting already in place when the session points. And
    /// a change Windows did make counts whatever Windows wrote of its own
    /// beside (a setting never reads back as "still the one from before").
    #[test]
    fn a_change_with_nothing_to_change_is_made_whatever_windows_does() {
        let folder = Folder::new("nothing-to-change");
        let os = Fake::with(Saved::relay(RELAY));
        let store = begun(&os, Some(folder.file()));
        os.ignore.store(true, Ordering::SeqCst);
        assert_eq!(store.point_at(S, RELAY), Ok(()), "the relay's setting is in place already");
        assert_eq!(os.now(), Saved::relay(RELAY));
        os.ignore.store(false, Ordering::SeqCst);
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), Saved::off(), "the relay's own setting was a leftover: turned off");
    }
    // ── a change that takes effect, and the look after (the sixth review) ──

    /// Another hand at the setting the instant after the next change is
    /// written: what a second program did on real Windows, woken by the
    /// registry write itself.
    fn at_the_next_change(os: &Arc<Fake>, hand: impl FnOnce(&Fake) + Send + 'static) {
        *os.after_change.lock().unwrap() = Some(Box::new(hand));
    }

    /// The usual setting of a computer with no proxy: straight out, found automatically.
    fn plain() -> Saved {
        Saved { flags: DIRECT | 8, server: None, bypass: None, autoconfig: None }
    }

    /// Go online: the pointing takes effect, and Windows does not say what
    /// the setting is the instant after. The pointing is not called made, and
    /// the copy of the setting from before stays: something may have changed,
    /// and an ending needs the copy to put back what was in place.
    ///
    /// Before (seen on a real run, the key made unreadable the instant the
    /// app had pointed): the copy was deleted on the assumption that nothing
    /// had changed. The relay's address stayed in use with nothing listening
    /// there, and Put back, with no copy to go by, gave "no proxy at all".
    #[test]
    fn a_pointing_that_takes_effect_and_cannot_be_read_back_keeps_the_copy() {
        let folder = Folder::new("point-unseen");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        at_the_next_change(&os, |os| os.mute.store(true, Ordering::SeqCst));
        assert!(matches!(store.point_at(S, RELAY), Err(Refused::Failed(_))), "not known to be made, so not called made");
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(os.now(), Saved::relay(RELAY), "the pointing took effect");
        assert_eq!(kept(&store), Some(own()), "the copy of the setting from before is kept");
        assert_eq!(store.end(S), Ok(true), "the start's own ending has the copy to go by");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// The same pointing with a copy from an earlier session still on disk
    /// beside another program's setting (nobody pressed Put back since). The
    /// pointing's own copy stays, the setting this pointing found in place,
    /// as for a pointing that was made: the session's end goes back to what
    /// the session found.
    ///
    /// Before: the older copy was put back on disk, with the first relay's
    /// address beside it. The session's end then took the new relay's
    /// address for another program's proxy and left that address in use,
    /// with nothing listening there.
    #[test]
    fn a_pointing_that_cannot_be_read_back_keeps_its_own_copy_over_an_older_one() {
        let folder = Folder::new("point-unseen-older");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        *os.now.lock().unwrap() = theirs();
        assert_eq!(store.end(S), Ok(false), "another program's proxy is left, and the copy kept for Put back");
        store.allow(2);
        at_the_next_change(&os, |os| os.mute.store(true, Ordering::SeqCst));
        assert!(matches!(store.point_at(2, NEXT), Err(Refused::Failed(_))));
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(os.now(), Saved::relay(NEXT), "the pointing took effect");
        assert_eq!(kept(&store), Some(theirs()), "what this pointing found in place");
        assert_eq!(store.load().and_then(|k| k.relay).as_deref(), Some(NEXT), "with this pointing's relay beside the copy");
        assert_eq!(store.end(2), Ok(true));
        assert_eq!(os.now(), theirs(), "the session's end goes back to what the session found");
        assert!(!folder.file().exists());
    }

    /// Each way a change is not the one asked for is said in its own words,
    /// in the page's plain language: the three are told apart by the look
    /// after the change.
    #[test]
    fn a_change_that_is_not_the_one_asked_for_says_which_way() {
        let why = |name: &str, arrange: &dyn Fn(&Arc<Fake>)| {
            let folder = Folder::new(name);
            let os = Fake::with(own());
            let store = begun(&os, Some(folder.file()));
            arrange(&os);
            match store.point_at(S, RELAY) {
                Err(Refused::Failed(why)) => why,
                other => panic!("{name}: the pointing was called {other:?}"),
            }
        };
        let kept_as_before = why("words-kept", &|os| os.ignore.store(true, Ordering::SeqCst));
        let unseen = why("words-unseen", &|os| at_the_next_change(os, |os| os.mute.store(true, Ordering::SeqCst)));
        let another = why("words-another", &|os| at_the_next_change(os, |os| *os.now.lock().unwrap() = theirs()));
        assert!(kept_as_before.contains("kept the setting as before"), "{kept_as_before}");
        assert!(unseen.contains("does not say what the proxy setting is"), "{unseen}");
        assert!(another.contains("is not the one the app asked Windows for"), "{another}");
        for text in [&kept_as_before, &unseen, &another] {
            for word in [" it ", " its ", " they ", " them ", " that "] {
                assert!(!format!(" {text} ").to_lowercase().contains(word), "{word} in: {text}");
            }
            assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'), "a dash in: {text}");
        }
    }

    /// The wait's put back takes effect, and Windows does not say what the
    /// setting is the instant after. The put back is not called made and the
    /// copy stays. Once Windows says again, the setting from before, in
    /// place, is the session's own wait's doing: the page is told the phone's
    /// return will point by itself, and the return does.
    ///
    /// Before (seen on a real run): the setting from before, found in place,
    /// was taken for another hand's doing. The page said another program had
    /// changed the setting, and the phone's return left the session off the
    /// phone until "Use again" was pressed.
    #[test]
    fn a_put_back_that_takes_effect_and_cannot_be_read_back_is_the_waits_own_once_seen() {
        let folder = Folder::new("back-unseen");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        at_the_next_change(&os, |os| os.mute.store(true, Ordering::SeqCst));
        assert!(store.wait_for(S, RELAY).is_err(), "not known to be made");
        assert_eq!(kept(&store), Some(own()), "the copy stays");
        assert_eq!(store.returns(S, RELAY), None, "nothing is said of the return while Windows says nothing");
        os.mute.store(false, Ordering::SeqCst);
        assert_eq!(os.now(), own(), "the put back took effect");
        assert_eq!(store.returns(S, RELAY), Some(true), "the setting from before, by the session's own wait");
        assert_eq!(store.put_back_for(S), Ok(false), "nothing is left to put back");
        assert!(!folder.file().exists(), "and the copy goes");
        assert_eq!(store.returns(S, RELAY), Some(true));
        assert_eq!(store.point_again(S, RELAY), Ok(true), "the phone's return points by itself");
        assert_eq!(os.now(), Saved::relay(RELAY));
        assert_eq!(store.end(S), Ok(true));
        assert_eq!(os.now(), own());
    }

    /// Another program puts its own proxy in place the instant a put back is
    /// written, so the setting the app reads back is that program's proxy.
    /// The put back is not called made and the copy stays. The next ending
    /// goes by what is in place, another program's setting, and leaves that
    /// setting; the copy is the person's to put back or to drop.
    ///
    /// Before: a setting read back as anything but the one from before the
    /// change counted as the change made, and the copy was dropped.
    #[test]
    fn a_put_back_another_program_overwrites_at_once_keeps_the_copy() {
        let folder = Folder::new("back-overwritten");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        at_the_next_change(&os, |os| *os.now.lock().unwrap() = theirs());
        assert!(store.end(S).is_err(), "the setting in place is not the one asked for");
        assert_eq!(os.now(), theirs(), "the other program's proxy stands");
        assert_eq!(kept(&store), Some(own()), "the copy of the setting from before stays");
        assert!(store.kept_beside().is_some(), "and the page has the two ways on to offer");
        assert_eq!(store.repair(), Ok(false), "the next ending leaves another program's setting");
        assert_eq!(os.now(), theirs());
        assert_eq!(store.put_back(), Ok(true), "the person's own Put back");
        assert_eq!(os.now(), own());
        assert!(!folder.file().exists());
    }

    /// A put back made in part: the proxy switched off, and the relay's
    /// address and list left behind in the setting. Not the setting from
    /// before, so the copy stays, and the next ending, which still finds the
    /// relay's address named, puts the whole setting back.
    #[test]
    fn a_put_back_made_in_part_keeps_the_copy_and_is_finished_by_the_next_ending() {
        let folder = Folder::new("back-in-part");
        let os = Fake::with(plain());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        at_the_next_change(&os, |os| {
            let mut now = os.now.lock().unwrap();
            now.server = Some(RELAY.into());
            now.bypass = Some(BYPASS.into());
        });
        assert!(store.end(S).is_err(), "not the setting from before");
        assert_eq!(kept(&store), Some(plain()), "the copy stays");
        assert_eq!(store.repair(), Ok(true));
        assert_eq!(os.now(), plain(), "whole now");
        assert!(!folder.file().exists());
    }

    /// The pointing itself overwritten at once by another program: the
    /// computer is not pointed at the relay, and the start says so. What was
    /// in place before the pointing can still be put back.
    #[test]
    fn a_pointing_another_program_overwrites_at_once_is_not_called_made() {
        let folder = Folder::new("point-overwritten");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        at_the_next_change(&os, |os| *os.now.lock().unwrap() = theirs());
        let why = match store.point_at(S, RELAY) {
            Err(Refused::Failed(why)) => why,
            other => panic!("the pointing was called {other:?}"),
        };
        assert!(why.contains("is not the one the app asked Windows for"), "{why}");
        for word in [" it ", " its ", " they ", " them ", " that "] {
            assert!(!format!(" {why} ").to_lowercase().contains(word), "{word} in: {why}");
        }
        assert_eq!(os.now(), theirs());
        assert_eq!(kept(&store), Some(own()), "what was in place before the pointing can still be put back");
        assert_eq!(store.end(S), Ok(false), "an ending leaves the other program's proxy");
        assert_eq!(store.put_back(), Ok(true));
        assert_eq!(os.now(), own());
    }

    // ── what a waiting session tells the page (the fifth audit) ──

    /// What the wait of a session is told of the setting it found: whether
    /// the relay carried this computer's apps until then. By the put back's
    /// own look, so what the session says of its wait and what was done to
    /// the setting are one look at the system.
    #[test]
    fn a_wait_is_told_by_its_own_put_back_whether_the_relay_carried_the_apps() {
        let script = "http://127.0.0.1:1080/proxy.pac";
        let found = |name: &str, change: &dyn Fn(&Arc<Fake>)| {
            let folder = Folder::new(name);
            let os = Fake::with(own());
            let store = begun(&os, Some(folder.file()));
            store.point_at(S, RELAY).unwrap();
            change(&os);
            let found = store.wait_for(S, RELAY);
            os.refuse.store(false, Ordering::SeqCst);
            os.mute.store(false, Ordering::SeqCst);
            // The same put back as any other of a session that goes on: the next one finds nothing left to do.
            if found.is_ok() {
                assert_eq!(store.put_back_for(S), Ok(false), "{name}: the wait's put back was the whole put back");
            }
            (found, os.now())
        };
        let set = |change: fn(&mut Saved)| move |os: &Arc<Fake>| change(&mut os.now.lock().unwrap());

        assert_eq!(found("wait-in-use", &|_| {}), (Ok(Some(true)), own()), "the relay's proxy in use: the setting from before goes back in its place");
        assert_eq!(
            found("wait-edited", &set(|s| s.bypass = Some(format!("{BYPASS};*.example")))),
            (Ok(Some(true)), own()),
            "the relay's proxy in use with an exception added: the relay carried the apps all the same"
        );
        // A folder name of its own: "wait-theirs" is another test's, and the two running at once took each other's folder away.
        assert_eq!(found("wait-told-theirs", &set(|s| *s = theirs())), (Ok(Some(false)), theirs()), "another program's proxy: left, and the relay did not carry the apps");
        assert_eq!(found("wait-off", &set(|s| s.flags &= !PROXY)), (Ok(Some(false)), own()), "the relay's proxy switched off by another hand");
        assert_eq!(found("wait-cleared", &set(|s| *s = Saved::off())), (Ok(Some(false)), Saved::off()), "every proxy taken away");
        assert_eq!(found("wait-own", &set(|s| *s = own())), (Ok(Some(false)), own()), "the setting from before put in place by another hand");
        let (told, left) = found(
            "wait-script-on",
            &set(|s| {
                s.flags |= SCRIPT;
                s.autoconfig = Some("http://127.0.0.1:1080/proxy.pac".into());
            }),
        );
        assert_eq!(told, Ok(Some(false)), "a setup script switched on beside the relay's address: Windows asks the script first");
        assert_eq!(left, Saved { flags: DIRECT | SCRIPT, server: None, bypass: None, autoconfig: Some(script.into()) });
        let (told, _) = found("wait-script-kept", &set(|s| s.autoconfig = Some("http://127.0.0.1:1080/proxy.pac".into())));
        assert_eq!(told, Ok(Some(true)), "a setup script's address kept beside the relay's and not switched on: the relay carried the apps");
        assert!(found("wait-mute", &|os| os.mute.store(true, Ordering::SeqCst)).0.is_err(), "Windows does not say: the put back is not known to be made");
        assert!(found("wait-refused", &|os| os.refuse.store(true, Ordering::SeqCst)).0.is_err(), "Windows refuses the put back: said as such");

        // A put back that is not known to be made says two things: whether the relay carried the
        // apps until the try (what the put back found), and whether the relay's proxy is still in
        // use after the try. The session's waiting line is made of the second ("apps are not
        // online" only where the relay's proxy is still in use), its word on who had the setting
        // of the first.
        let stuck = |name: &str, change: &dyn Fn(&Arc<Fake>)| {
            let folder = Folder::new(name);
            let os = Fake::with(own());
            let store = begun(&os, Some(folder.file()));
            store.point_at(S, RELAY).unwrap();
            change(&os);
            store.wait_for(S, RELAY).map_err(|e| (e.carried, e.still))
        };
        assert_eq!(stuck("stuck-refused", &|os| os.refuse.store(true, Ordering::SeqCst)), Err((Some(true), Some(true))), "the relay's proxy still in use");
        assert_eq!(
            stuck("stuck-kept", &|os| os.ignore.store(true, Ordering::SeqCst)),
            Err((Some(true), Some(true))),
            "the same where Windows only says the change was made"
        );
        assert_eq!(stuck("stuck-mute", &|os| os.mute.store(true, Ordering::SeqCst)), Err((None, None)), "no word from Windows is no word on what is in place");
        assert_eq!(
            stuck("stuck-script", &|os| {
                {
                    let mut now = os.now.lock().unwrap();
                    now.flags |= SCRIPT;
                    now.autoconfig = Some(script.into());
                }
                os.refuse.store(true, Ordering::SeqCst);
            }),
            Err((Some(false), Some(false))),
            "a setup script switched on beside the relay's address, and the relay's part could not be taken out: Windows asks the script first"
        );
        assert_eq!(
            stuck("stuck-unseen", &|os| at_the_next_change(os, |os| os.mute.store(true, Ordering::SeqCst))),
            Err((Some(true), None)),
            "the put back took effect and cannot be read back: the relay carried the apps until then, and nothing is known of now"
        );
        assert_eq!(
            stuck("stuck-overwritten", &|os| at_the_next_change(os, |os| *os.now.lock().unwrap() = theirs())),
            Err((Some(true), Some(false))),
            "another program's proxy in place the instant after: the relay's proxy is out of use"
        );
        assert_eq!(
            stuck("stuck-in-part", &|os| at_the_next_change(os, |os| os.now.lock().unwrap().server = Some(RELAY.into()))),
            Err((Some(true), Some(false))),
            "a put back made in part, the relay's address left in the setting from before with the proxy off"
        );

        // The setting is another session's by now: nothing is looked at, and nothing told.
        let folder = Folder::new("wait-anothers");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        store.allow(2);
        store.point_at(2, NEXT).unwrap();
        assert_eq!(store.wait_for(S, RELAY), Ok(None));
        assert_eq!(os.now(), Saved::relay(NEXT), "and the newer session's pointing stands");
    }

    /// While a session waits, the page is told whether the phone's return
    /// will point this computer at the relay again by itself. What the page
    /// is told is what the return then does: in every state the setting can
    /// be in, made by another hand before the wait, during the wait, or both,
    /// with the wait's put back taken by Windows or refused, and asked for
    /// with or without the word on what the wait found.
    #[test]
    fn the_page_is_told_of_the_phones_return_what_the_return_then_does() {
        let hands: Vec<(&str, fn(&mut Saved))> = vec![
            ("nothing", |_| {}),
            ("another proxy", |s| *s = theirs()),
            ("a setup script switched on beside", |s| {
                s.flags |= SCRIPT;
                s.autoconfig = Some("http://127.0.0.1:1080/proxy.pac".into());
            }),
            ("a setup script's address beside, not switched on", |s| s.autoconfig = Some("http://127.0.0.1:1080/proxy.pac".into())),
            ("the proxy switched off", |s| s.flags &= !PROXY),
            ("every proxy taken away", |s| *s = Saved::off()),
            ("the setting from before put in place", |s| *s = own()),
            ("an exception added", |s| s.bypass = Some(format!("{};*.lan", s.bypass.clone().unwrap_or_default()))),
            ("another relay's own setting", |s| *s = Saved::relay(NEXT)),
            ("this relay's own setting", |s| *s = Saved::relay(RELAY)),
        ];
        let (mut yes, mut no) = (0, 0);
        for (before_name, before) in &hands {
            for (during_name, during) in &hands {
                for refused in [false, true] {
                    for with_the_finding in [false, true] {
                        let case = format!("before the wait: {before_name}; while waiting: {during_name}; put back refused: {refused}; through wait_for: {with_the_finding}");
                        let folder = Folder::new("returns-said");
                        let os = Fake::with(own());
                        let store = begun(&os, Some(folder.file()));
                        store.point_at(S, RELAY).unwrap();
                        before(&mut os.now.lock().unwrap());
                        os.refuse.store(refused, Ordering::SeqCst);
                        if with_the_finding {
                            let _ = store.wait_for(S, RELAY);
                        } else {
                            let _ = store.put_back_for(S);
                        }
                        os.refuse.store(false, Ordering::SeqCst);
                        during(&mut os.now.lock().unwrap());
                        let in_place = os.now();
                        let changes = os.applied.load(Ordering::SeqCst);
                        let said = store.returns(S, RELAY);
                        assert_eq!(os.now(), in_place, "{case}: asking changes nothing");
                        assert_eq!(os.applied.load(Ordering::SeqCst), changes, "{case}: asking changes nothing");
                        let did = store.point_again(S, RELAY);
                        assert_eq!(said, Some(did == Ok(true)), "{case}: the page was told {said:?}, and the return did {did:?}");
                        if did == Ok(true) {
                            yes += 1;
                            assert_eq!(os.now(), Saved::relay(RELAY), "{case}");
                        } else {
                            no += 1;
                            assert_eq!(os.now(), in_place, "{case}: a return that leaves the setting leaves all of it");
                        }
                    }
                }
            }
        }
        assert!(yes >= 8 && no >= 100, "both answers were among the {} cases: {yes} returns that point, {no} that leave the setting", yes + no);

        // Windows does not say what the setting is: nothing is said of the return either way.
        let folder = Folder::new("returns-mute");
        let os = Fake::with(own());
        let store = begun(&os, Some(folder.file()));
        store.point_at(S, RELAY).unwrap();
        assert_eq!(store.wait_for(S, RELAY), Ok(Some(true)));
        assert_eq!(store.returns(S, RELAY), Some(true));
        os.mute.store(true, Ordering::SeqCst);
        assert_eq!(store.returns(S, RELAY), None);
        os.mute.store(false, Ordering::SeqCst);
        // A session that may not point at all is promised nothing: ended, taken over from, the app closing.
        assert_eq!(store.returns(2, RELAY), Some(false), "not the session whose turn the setting is");
        store.allow(2);
        assert_eq!(store.returns(S, RELAY), Some(false), "a newer session has begun");
        assert_eq!(store.end(2), Ok(false));
        assert_eq!(store.returns(2, RELAY), Some(false), "the session has ended");
        store.allow(3);
        store.point_at(3, RELAY).unwrap();
        assert_eq!(store.wait_for(3, RELAY), Ok(Some(true)));
        assert_eq!(store.returns(3, RELAY), Some(true));
        assert_eq!(store.close(), Ok(false));
        assert_eq!(store.returns(3, RELAY), Some(false), "the app is closing");
    }

    /// Windows itself: a setting put in place reads back the very same. The
    /// phone's return goes by that ([`Store::point_again`] compares what is
    /// in place with what the wait wrote).
    ///
    /// Changes this computer's real proxy setting, a few milliseconds for
    /// each shape, and puts back what was there. Every app on the computer
    /// follows the setting, so the test runs only when asked for by name:
    /// `cargo test --lib windows_reads_back -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "changes this computer's real proxy setting for a moment"]
    fn windows_reads_back_a_setting_as_it_was_put_in_place() {
        use super::win::WinInet;

        /// Puts back what was in place, whatever the test does.
        struct PutBack(Saved);
        impl Drop for PutBack {
            fn drop(&mut self) {
                let _ = WinInet.apply(&self.0);
            }
        }

        let was = WinInet.query().expect("Windows says what the setting is");
        let _back = PutBack(was.clone());
        let shapes = [
            ("what is in place on this computer", was.clone()),
            ("no proxy", Saved::off()),
            ("found automatically", Saved { flags: DIRECT | 8, server: None, bypass: None, autoconfig: None }),
            (
                "a proxy of the person's own, switched off, with exceptions",
                Saved { flags: DIRECT, server: Some("proxy.example:3128".into()), bypass: Some("<local>;*.example".into()), autoconfig: None },
            ),
            (
                "a setup script in use",
                Saved { flags: DIRECT | 4, server: None, bypass: None, autoconfig: Some("http://127.0.0.1:9/none.pac".into()) },
            ),
            ("every part at once, the script's address kept and not in use", own()),
            // What every pointing writes, and every put back replaces: a change counts as made only
            // where the setting reads back as the very one asked for ([`Store::set`]).
            ("the relay's own setting", Saved::relay("127.0.0.1:47610")),
            (
                "another proxy in use, with exceptions",
                Saved { flags: DIRECT | PROXY, server: Some("127.0.0.1:9".into()), bypass: Some("<local>;*.example".into()), autoconfig: None },
            ),
            (
                "a proxy and a setup script both in use",
                Saved { flags: DIRECT | PROXY | SCRIPT, server: Some("127.0.0.1:9".into()), bypass: None, autoconfig: Some("http://127.0.0.1:9/none.pac".into()) },
            ),
            (
                "a setup script in use, and found automatically",
                Saved { flags: DIRECT | SCRIPT | 8, server: None, bypass: None, autoconfig: Some("http://127.0.0.1:9/none.pac".into()) },
            ),
            (
                "everything switched on at once",
                Saved {
                    flags: DIRECT | PROXY | SCRIPT | 8,
                    server: Some("127.0.0.1:9".into()),
                    bypass: Some("<local>".into()),
                    autoconfig: Some("http://127.0.0.1:9/none.pac".into()),
                },
            ),
        ];
        let t0 = std::time::Instant::now();
        for (what, shape) in &shapes {
            WinInet.apply(shape).unwrap();
            assert_eq!(WinInet.query().as_ref(), Some(shape), "{what}");
        }
        WinInet.apply(&was).unwrap();
        assert_eq!(WinInet.query(), Some(was), "back as it was");
        println!("{} shapes read back as written; the setting was not this computer's own for {:?}", shapes.len(), t0.elapsed());
    }
}
