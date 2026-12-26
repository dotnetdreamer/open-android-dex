//! The program around the windows, as their engine sees it.
//!
//! Two programs have that engine: this app, and the small one that shows a
//! phone's own screen and nothing else (screen.rs, doc/phone-screen.md). The
//! small one's window has no Tauri, no page and no settings page; what is chosen
//! in it is kept where the app keeps it. So what the engine needs of its
//! program is said here, once, and nothing in it names an `AppHandle`: a
//! program is built only from what it can reach, and what only the app can do
//! is then not in the small one at all.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

/// What each of the two programs answers for itself.
pub trait Around: Send + Sync {
    /// Where adb, scrcpy and the phone's half of the app lie.
    fn bin(&self) -> Result<PathBuf, String>;

    /// The adb server, started: there is none, and the phone's half is asked for through it.
    fn start_adb(&self) -> Result<(), String>;

    /// Where the person's settings are kept.
    fn settings(&self) -> Option<PathBuf>;

    /// "Where sound plays": whether it comes to this computer, and whether the phone goes on playing it.
    fn sound(&self) -> (bool, bool);

    /// That one setting, chosen in a window of the phone `serial` reaches: kept, and carried out now.
    fn set_sound(&self, serial: &str, forward: bool, duplicate: bool);

    /// The windows' Mute is not what it was on the phone `serial` reaches, as the phone says it.
    fn muted_changed(&self, serial: &str);

    /// The phone's app server is reached by a connection made again: what was
    /// asked of it on the last one has to be asked for anew.
    fn reached_again(&self) {}

    /// The connection the phone's app server was spoken to over has gone. The
    /// app looks after that where it follows the phones' ways (`mod.rs`).
    fn left(&self) {}

    /// The phone copied text. `fresh`: it is not what this computer handed over itself.
    fn copied_text(&self, phone: &str, text: &str, fresh: bool);

    /// The phone copied pictures or files, and says which.
    fn copied_files(&self, serial: &str, phone: &str, said: &Value);

    /// Whatever else a phone says of itself: its notifications, its touchpad and
    /// controller, its Linux windows. Not for the small program, which has none of them.
    fn said(&self, _serial: &str, _phone: &str, _v: &Value) {}

    /// The editor of a game's controls, over its window: a page, of the app
    /// itself (game/editor.rs), or for the small program a program of its own (game/apart.rs).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    fn edit_controls(&self, _session: Arc<super::game::Session>) {}

    /// The window `id` has closed: its editor goes too.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    fn controls_closed(&self, _id: u64) {}
}

/// The program, for whoever keeps it.
#[derive(Clone)]
pub struct Program(Arc<dyn Around>);

impl Program {
    pub fn new(around: impl Around + 'static) -> Program {
        Program(Arc::new(around))
    }
}

impl crate::adb::HasAdb for Program {
    fn adb_folder(&self) -> Result<PathBuf, String> {
        self.bin()
    }
}

impl Deref for Program {
    type Target = dyn Around;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl From<&Program> for Program {
    fn from(p: &Program) -> Program {
        p.clone()
    }
}
