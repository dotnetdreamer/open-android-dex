//! What happened, one line each, in a small file beside the app's own logs:
//! `log!("files: {n} new")`. A phone that will not show its files is looked
//! into with this and nothing else, so what failed is always in it, and never
//! what a person's files are called: names stay out.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// Past this the file starts over, and the last one is kept as `.old`.
const MOST: u64 = 512 * 1024;

static AT: OnceLock<PathBuf> = OnceLock::new();
static FILE: Mutex<Option<File>> = Mutex::new(None);
/// What adb calls the phones, their own numbers and their addresses, and which phone each belongs to.
static PHONES: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());

pub fn to(path: PathBuf) {
    let _ = AT.set(path);
}

/// `name` is what adb has for the phone with the number `own`. People send this file on, and neither is anybody's business
/// there: the phone is "phone 1" in it, whatever it goes by.
pub fn is_phone(own: &str, name: &str) {
    let mut all = PHONES.lock().unwrap_or_else(PoisonError::into_inner);
    known_as(&mut all, own, name);
}

fn known_as(all: &mut Vec<(String, usize)>, own: &str, name: &str) {
    let of = |name: &str| all.iter().find(|p| p.0 == name).map(|p| p.1);
    let which = of(own).or_else(|| of(name)).unwrap_or_else(|| 1 + all.iter().map(|p| p.1).max().unwrap_or(0));
    all.retain(|p| p.0 != own && p.0 != name);
    for n in [own, name] {
        if !n.is_empty() && !all.iter().any(|p| p.0 == n) {
            all.push((n.to_string(), which));
        }
    }
    // The longest first: "adb-<number>-x" has the number in it.
    all.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
}

/// The folder of the person at this computer, which goes by their name. It is in the path of nearly everything here.
fn home() -> &'static str {
    static HOME: OnceLock<String> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
        // Inside of the App Store's sandbox it is a folder deep in the real one.
        home.split("/Library/Containers/").next().unwrap_or_default().to_string()
    })
}

fn nameless(line: String, phones: &[(String, usize)], home: &str) -> String {
    let line = if home.len() > 3 { line.replace(home, "~") } else { line };
    phones.iter().fold(line, |line, (name, which)| line.replace(name.as_str(), &format!("phone {which}")))
}

pub fn line(text: std::fmt::Arguments) {
    let Some(at) = AT.get() else { return };
    let text = nameless(text.to_string(), &PHONES.lock().unwrap_or_else(PoisonError::into_inner), home());
    let mut file = FILE.lock().unwrap_or_else(PoisonError::into_inner);
    if file.as_ref().is_some_and(|f| f.metadata().is_ok_and(|m| m.len() > MOST)) {
        *file = None;
        let _ = std::fs::rename(at, at.with_extension("old.log"));
    }
    if file.is_none() {
        let _ = std::fs::create_dir_all(at.parent().unwrap_or(at));
        *file = OpenOptions::new().create(true).append(true).open(at).ok();
    }
    if let Some(f) = file.as_mut() {
        // In one write: the short runs of this program add to the same file.
        let _ = f.write_all(format!("{} {text}\n", now()).as_bytes());
    }
}

/// "2026-12-24 09:38:36.123Z", without a calendar library.
fn now() -> String {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let s = t.as_secs();
    let (y, m, d) = civil((s / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{:03}Z", s / 3600 % 24, s / 60 % 60, s % 60, t.subsec_millis())
}

/// Days since 1970 as year, month and day (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::line(format_args!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_neither_whose_phone_nor_whose_computer() {
        let mut phones = Vec::new();
        known_as(&mut phones, "R5CT10", "R5CT10");
        known_as(&mut phones, "192.168.1.22:5555", "192.168.1.22:5555");
        let say = |phones: &[(String, usize)], line: &str| nameless(line.to_string(), phones, "C:\\Users\\Anna");
        assert_eq!(say(&phones, "phones: 192.168.1.22:5555 went, R5CT10 is there"), "phones: phone 2 went, phone 1 is there");
        // What it is called over the Wi-Fi turns out to be the first one's.
        known_as(&mut phones, "R5CT10", "192.168.1.22:5555");
        known_as(&mut phones, "R5CT10", "adb-R5CT10-x._adb-tls-connect._tcp");
        assert_eq!(say(&phones, "192.168.1.22:5555, adb-R5CT10-x._adb-tls-connect._tcp"), "phone 1, phone 1");
        known_as(&mut phones, "", "N55");
        assert_eq!(say(&phones, "screen: N55: there after 700 ms"), "screen: phone 2: there after 700 ms");
        assert_eq!(say(&phones, "C:\\Users\\Anna\\AppData\\a.exe: 1 file pushed"), "~\\AppData\\a.exe: 1 file pushed");
    }

    #[test]
    fn the_date() {
        assert_eq!(super::civil(0), (1970, 1, 1));
        assert_eq!(super::civil(19_782), (2024, 2, 29));
        assert_eq!(super::civil(20_811), (2026, 12, 24));
    }
}
