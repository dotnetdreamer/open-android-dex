//! Which phones are folders in Explorer now: opened, closed, and cleared up
//! after, whatever way this program ended the last time.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use super::disk::clear;
use super::files::{Copying, Mount, News, Opening};
use super::names::name_here;
use super::{cloud, shell};
use crate::adb::State;
use crate::log;
use crate::phones::{Known, Phones};

enum Slot {
    /// Being opened, since when.
    Opening,
    Open(Arc<Mount>),
    Closing,
}

/// How a phone's folder stands, for the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Closed,
    Opening,
    Open(Copying),
    Closing,
}

pub struct Folders {
    slots: Mutex<HashMap<String, Slot>>,
    /// Phones whose folder went with the cable: it comes back with the phone.
    wanted: Mutex<HashSet<String>>,
    phones: Arc<Phones>,
    /// The phone's half of the file server, as the app brings it.
    dex: PathBuf,
    tell: Arc<dyn Fn(&str, News) + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the phones' folders are: one a person finds, not somewhere in AppData
/// (which the Microsoft Store edition would see a copy of its own of).
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Open Android DeX")
}

impl Folders {
    pub fn new(phones: Arc<Phones>, dex: PathBuf, tell: Arc<dyn Fn(&str, News) + Send + Sync>) -> Arc<Folders> {
        Arc::new(Folders { slots: Mutex::default(), wanted: Mutex::default(), phones, dex, tell })
    }

    pub fn standing(&self, id: &str) -> Standing {
        match lock(&self.slots).get(id) {
            None => Standing::Closed,
            Some(Slot::Opening) => Standing::Opening,
            Some(Slot::Open(m)) => Standing::Open(m.copying()),
            Some(Slot::Closing) => Standing::Closing,
        }
    }

    pub fn mount(&self, id: &str) -> Option<Arc<Mount>> {
        match lock(&self.slots).get(id) {
            Some(Slot::Open(m)) => Some(m.clone()),
            _ => None,
        }
    }

    pub fn open_ones(&self) -> Vec<Arc<Mount>> {
        lock(&self.slots).values().filter_map(|s| if let Slot::Open(m) = s { Some(m.clone()) } else { None }).collect()
    }

    /// Whether anything needs to know which phones are there.
    pub fn in_use(&self) -> bool {
        !lock(&self.slots).is_empty() || !lock(&self.wanted).is_empty()
    }

    /// The phone's files in an Explorer window, its folder made first when it
    /// has none. Takes a second or two, so on a thread of its own; `Err` is a
    /// sentence for the person.
    pub fn show(&self, phone: &Known, window: bool) -> Result<(), String> {
        let id = phone.id.as_str();
        {
            let mut slots = lock(&self.slots);
            match slots.get(id) {
                Some(Slot::Open(m)) => {
                    let root = m.root.clone();
                    drop(slots);
                    if window {
                        shell::open(&shell::root_id(id), &root);
                    }
                    return Ok(());
                }
                Some(_) => return Ok(()),
                None => slots.insert(id.to_string(), Slot::Opening),
            };
        }
        lock(&self.wanted).remove(id);
        (self.tell)(id, News::Copying);
        let r = self.open(phone, window);
        let mut slots = lock(&self.slots);
        match &r {
            Ok(m) => slots.insert(id.to_string(), Slot::Open(m.clone())),
            Err(_) => slots.remove(id),
        };
        drop(slots);
        (self.tell)(id, News::Copying);
        r.map(drop).map_err(|e| {
            log!("files: {} did not open: {e}", phone.name);
            format!("The files on {} did not open.", phone.name)
        })
    }

    fn open(&self, phone: &Known, window: bool) -> Result<Arc<Mount>, String> {
        let t = Instant::now();
        let root = self.root_for(phone);
        let root_id = shell::root_id(&phone.id);
        // A run that was killed leaves its folder. What is in it only stands
        // for the phone's files, and it is made afresh; a file that had not
        // gone to the phone yet stays, and goes now.
        if root.exists() {
            clear(&root);
            let _ = std::fs::remove_dir(&root);
        }
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        shell::dress(&root);
        shell::register(&root_id, &root, &phone.name)?;
        cloud::leave_out(&root.join(shell::DRESS));
        let (phones, id) = (self.phones.clone(), phone.id.clone());
        let (more, same) = (self.phones.clone(), phone.id.clone());
        let tell = self.tell.clone();
        let told = phone.id.clone();
        let mount = Mount::start(Opening {
            id: phone.id.clone(),
            name: phone.name.clone(),
            root: root.clone(),
            dex: self.dex.clone(),
            find: Box::new(move || {
                let at = phones.serial_of(&id);
                if at.is_none() {
                    // One that is only on the Wi-Fi does not come back by itself on every network.
                    phones.call_back(Some(&id));
                }
                at
            }),
            beside: Box::new(move |serial| more.beside(&same, serial)),
            tell: Box::new(move |n| tell(&told, n)),
        })
        .inspect_err(|_| shell::unregister(&root_id))?;
        log!("files: {} is a folder in Explorer after {} ms", phone.name, t.elapsed().as_millis());
        // The window at once: it says "Working on it…" for the second the phone still takes.
        if window {
            shell::open(&root_id, &root);
        }
        Ok(mount)
    }

    /// `Galaxy A13`, or with the end of its number when two phones are called that.
    fn root_for(&self, phone: &Known) -> PathBuf {
        let name = name_here(&phone.name);
        let root = home().join(&*name);
        let taken = lock(&self.slots).iter().any(|(id, s)| *id != phone.id && matches!(s, Slot::Open(m) if m.root == root));
        if !taken {
            return root;
        }
        let end: String = phone.id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        home().join(format!("{name} ({end})"))
    }

    /// The phone's folder goes from Explorer and from this computer. The phone
    /// keeps everything. `back`: with the phone it comes again by itself.
    pub fn close(&self, id: &str, back: bool) {
        let mount = {
            let mut slots = lock(&self.slots);
            match slots.get(id) {
                Some(Slot::Open(m)) => {
                    let m = m.clone();
                    slots.insert(id.to_string(), Slot::Closing);
                    m
                }
                _ => return,
            }
        };
        if back {
            lock(&self.wanted).insert(id.to_string());
        }
        (self.tell)(id, News::Copying);
        shell::leave(&mount.root);
        let left = mount.stop();
        shell::unregister(&shell::root_id(id));
        shell::forget_thumbs(id);
        remove_if_empty(&mount.root);
        log!("files: {} is no folder here any more ({left} file(s) left that were not on it)", mount.name);
        lock(&self.slots).remove(id);
        (self.tell)(id, News::Copying);
    }

    /// The phones changed: one whose folder went with it gets the folder back,
    /// and one that is on the cable again is reached that way.
    pub fn follow(&self) {
        for m in self.open_ones() {
            if let Some(k) = self.phones.list().into_iter().find(|k| k.id == m.id && k.state == State::Ready && !k.wifi) {
                m.use_the_cable(&k.serial);
            }
        }
        let there: Vec<Known> = {
            let wanted = lock(&self.wanted);
            if wanted.is_empty() {
                return;
            }
            self.phones.list().into_iter().filter(|k| k.state == State::Ready && wanted.contains(&k.id)).collect()
        };
        for k in there {
            let _ = self.show(&k, false);
        }
    }

    pub fn close_all(&self) {
        let ids: Vec<String> = lock(&self.slots).keys().cloned().collect();
        std::thread::scope(|s| {
            for id in &ids {
                s.spawn(|| self.close(id, false));
            }
        });
    }
}

/// Folders a run that was killed left behind: known to Explorer, answered by nobody.
pub fn tidy_up() {
    for (id, root) in shell::ours() {
        let root = PathBuf::from(root);
        // Only ever one of ours: the registry is not a reason to clear a folder somewhere else.
        if root.parent() == Some(home().as_path()) {
            let left = clear(&root);
            log!("files: cleared up after a run that did not end by itself ({left} file(s) left)");
            remove_if_empty(&root);
        }
        shell::unregister(&id);
    }
    for id in super::reg::keys(false, shell::PHONES) {
        shell::forget_thumbs(&id);
    }
}

/// `remove_dir` takes only an empty folder, which is the whole of the check.
fn remove_if_empty(root: &Path) {
    if std::fs::remove_dir(root).is_ok() {
        let _ = std::fs::remove_dir(home());
    }
}
