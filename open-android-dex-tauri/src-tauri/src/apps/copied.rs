//! What is copied on either side (doc/apps-on-pc.md, "The clipboard"), for
//! both programs that show a phone's windows: the text and the files a phone
//! copied, said in the window whose Copy asked for them, and this computer's
//! own text on its way to a phone. The clipboard itself is clipboard.rs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::clipboard::{Clip, For};
use super::link::{Route, Surface};
use super::{clipboard, fetch, host, underway};

/// How long More's Copy waits for the phone to copy something before its window says nothing was.
const COPY_WAIT: Duration = Duration::from_millis(1500);
/// What the phone copies is taken here up to this much, all its files
/// together: a film copied there is not a clip, and dragging it out takes it.
const FILES_MAX: u64 = 512 * 1024 * 1024;

/// More's Copy in a window, waiting for its phone to copy something: by
/// phone, the window that asked and which asking it was.
fn waiting() -> &'static Mutex<HashMap<String, (u64, Arc<dyn Surface>)>> {
    static W: OnceLock<Mutex<HashMap<String, (u64, Arc<dyn Surface>)>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// More's Copy went to the app as its copy key: the phone's next copy is
/// this window's to answer, and none within COPY_WAIT says nothing was —
/// nothing selected, or an app that copies nothing with the key.
pub fn asked(phone: &str, window: Arc<dyn Surface>) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    waiting().lock().unwrap().insert(phone.to_string(), (n, window));
    let phone = phone.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(COPY_WAIT);
        let unanswered = {
            let mut waiting = waiting().lock().unwrap();
            match waiting.get(&phone) {
                Some((m, _)) if *m == n => waiting.remove(&phone).map(|(_, w)| w),
                _ => None,
            }
        };
        if let Some(w) = unanswered {
            w.note(Some("Nothing was copied. Select something first, or use the app's Share › Copy.".into()), false);
        }
    });
}

/// The phone copied something: the window whose Copy was waiting for it, if one was.
fn answered(phone: &str) -> Option<Arc<dyn Surface>> {
    waiting().lock().unwrap().remove(phone).map(|(_, w)| w)
}

/// The phone copied text, which is this computer's to paste now: the window
/// whose Copy asked for it says so, with the start of it.
pub fn text(phone: &str, text: &str) {
    let Some(w) = answered(phone) else { return };
    let words: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown: String = words.chars().take(32).collect();
    let more = if words.chars().count() > 32 { "…" } else { "" };
    w.note(Some(format!("Copied “{shown}{more}”")), false);
}

/// The phone copied pictures or files (doc/apps-on-pc.md, "The clipboard"):
/// taken here at once, and put on this computer's clipboard as files — a
/// paste in Finder or Explorer is the file, and in a document or a message,
/// for a picture, the picture. Said in the window whose Copy asked for it,
/// else where `front` says, if it does.
pub fn files(serial: &str, phone: &str, said: &serde_json::Value, front: impl FnOnce() -> Option<fetch::Note>) {
    let Some(offer) = fetch::Offer::parse(said) else { return };
    let Some(server) = host::of_phone(phone).or_else(|| host::running(serial)) else { return };
    let route = Route { serial: serial.to_string(), socket: server.socket.clone(), direct: false, via: "" };
    let say: Option<fetch::Note> = match answered(phone) {
        Some(w) => Some(Arc::new(move |text, busy| w.note(text, busy))),
        None => front(),
    };
    let size: u64 = offer.files().filter_map(|(_, i)| i.size).sum();
    if size > FILES_MAX {
        log::info!("apps [{serial}] the phone copied {size} bytes of files: too much for a clipboard");
        if let Some(say) = &say {
            say(Some("That's too big to copy over. Drag it out of the window instead.".into()), false);
        }
        return;
    }
    let serial = serial.to_string();
    let way = underway::begin();
    std::thread::spawn(move || {
        let taking = fetch::Taking::start(route, &offer, "clip", say.clone());
        let mut paths = Vec::new();
        let mut failed = None;
        for (i, item) in offer.files() {
            match taking.wait(i, Duration::from_secs(600)) {
                Ok(p) => paths.push(p),
                Err(e) => failed = Some(format!("{} couldn't be copied: {e}", fetch::short(&item.name))),
            }
        }
        let said = if paths.is_empty() {
            failed.unwrap_or_else(|| "Nothing came from your phone".into())
        } else {
            match clipboard::set_files(&paths) {
                Ok(()) => {
                    log::info!("apps [{serial}] the phone copied {} file(s); on this computer's clipboard now", paths.len());
                    to_paste(&paths)
                }
                Err(e) => {
                    log::warn!("apps [{serial}] the phone's files could not go on this computer's clipboard: {e}");
                    format!("They couldn't be put on {}'s clipboard", fetch::this_computer())
                }
            }
        };
        way.went(&said);
        if let Some(say) = &say {
            say(Some(said), false);
        }
    });
}

/// What a window says once files the phone copied are this computer's to paste.
fn to_paste(paths: &[PathBuf]) -> String {
    let what = match paths {
        [one] => fetch::short(&one.file_name().unwrap_or_default().to_string_lossy()),
        many => format!("{} files", many.len()),
    };
    format!("Copied {what} — paste it anywhere on {}", fetch::this_computer())
}

/// This computer's text for the phone `serial` reaches, if it may go there and
/// is not what either side last handed over: for a window that hands it over
/// itself. Err: what the window says instead of the paste.
pub fn for_phone(serial: &str, to: For) -> Result<Option<Clip>, String> {
    let Some(clip) = clipboard::get() else { return Ok(None) };
    if !clip.may_go(to) {
        return match to {
            For::Front => Ok(None),
            For::Paste => Err("That's too much text to paste into your phone. Save it as a file and drop that here instead.".into()),
        };
    }
    let Some(server) = host::running(serial) else { return Ok(None) };
    let mut last = server.clip_last.lock().unwrap();
    if *last == clip.text {
        return Ok(None);
    }
    *last = clip.text.clone();
    Ok(Some(clip))
}

/// What is copied on this computer, to every phone with a window here
/// (`phones`, their serials at the time), as it is copied — so the phone's own
/// clipboard history has it, not only the next paste. Watched from the first
/// window on, for the rest of the run: with no window open nothing is sent.
///
/// Something copied that does not go (a password, an image) still changes
/// what this computer holds: each phone forgets the text last handed over
/// either way, so the same text copied on the phone after it is taken again.
pub fn watch(phones: impl Fn() -> Vec<String> + Send + 'static) {
    static WATCHING: std::sync::Once = std::sync::Once::new();
    WATCHING.call_once(|| {
        clipboard::watch(move |text| {
            for serial in phones() {
                let Some(server) = host::running(&serial) else { continue };
                match &text {
                    Some(text) => {
                        if server.give_clipboard(text) {
                            log::debug!("apps [{serial}] this computer's clipboard went to the phone ({} chars)", text.chars().count());
                        }
                    }
                    None => server.forget_clipboard(),
                }
            }
        });
    });
}
