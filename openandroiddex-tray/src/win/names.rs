//! Paths in the phone's folder here (`DCIM\Camera`), and what the phone calls
//! the same things. Nothing in this file touches a disk or a phone.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_string() } else { format!("{folder}\\{name}") }
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |(p, _)| p)
}

/// `path` is `folder`, or in it. Neither tells "A" from "a", as Windows does not.
pub fn within(path: &str, folder: &str) -> bool {
    let (path, folder) = (path.to_lowercase(), folder.to_lowercase());
    folder.is_empty() || path == folder || path.strip_prefix(&folder).is_some_and(|r| r.starts_with('\\'))
}

/// One path to Windows, which does not tell "A" from "a".
pub fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// What `path` is called once `from` is called `to`, when it is `from` or in it.
pub fn renamed(path: &str, from: &str, to: &str) -> Option<String> {
    if !within(path, from) {
        return None;
    }
    path.get(from.len()..).map(|rest| format!("{to}{rest}"))
}

/// The path in an address of Explorer's: `file:///C:/Users/me/Galaxy%20A13`.
/// `None` for a place that is no folder on a disk.
pub fn from_url(url: &str) -> Option<String> {
    let mut left = url.strip_prefix("file:///")?.bytes();
    let mut path = Vec::with_capacity(url.len());
    while let Some(b) = left.next() {
        path.push(match b {
            b'%' => {
                let digits = [left.next()?, left.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?
            }
            b'/' => b'\\',
            b => b,
        });
    }
    String::from_utf8(path).ok()
}

/// Of these paths, those not inside another of them.
pub fn topmost(paths: &[String]) -> Vec<&String> {
    let all: HashSet<String> = paths.iter().map(|p| p.to_lowercase()).collect();
    paths
        .iter()
        .filter(|p| {
            let low = p.to_lowercase();
            let mut up = parent(&low);
            while !up.is_empty() {
                if all.contains(up) {
                    return false;
                }
                up = parent(up);
            }
            true
        })
        .collect()
}

pub fn rekey(odd: &mut HashMap<String, String>, from: &str, to: &str) {
    let (from, to) = (from.to_lowercase(), to.to_lowercase());
    let moved: Vec<String> = odd.keys().filter(|k| within(k, &from)).cloned().collect();
    for k in moved {
        if let Some(name) = odd.remove(&k) {
            // The thing itself got a name Windows could have; what is in it keeps its own.
            if k != from {
                odd.insert(format!("{to}{}", &k[from.len()..]), name);
            }
        }
    }
}

pub fn on_phone(here: &str, odd: &HashMap<String, String>) -> String {
    if odd.is_empty() || here.is_empty() {
        return format!("/{}", here.replace('\\', "/"));
    }
    let mut so_far = String::new();
    let mut there = String::new();
    for part in here.split('\\').filter(|p| !p.is_empty()) {
        if !so_far.is_empty() {
            so_far.push('\\');
        }
        so_far.push_str(&part.to_lowercase());
        there.push('/');
        there.push_str(odd.get(&so_far).map_or(part, String::as_str));
    }
    there
}

/// A name of the phone's as Windows can have it: a recording called "10:30"
/// is "10：30" here, with the wide forms of the characters Windows keeps for itself.
pub fn name_here(name: &str) -> Cow<'_, str> {
    const WIDE: [(char, char); 9] =
        [('<', '＜'), ('>', '＞'), (':', '：'), ('"', '＂'), ('/', '／'), ('\\', '＼'), ('|', '｜'), ('?', '？'), ('*', '＊')];
    let device = {
        let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit()
    };
    let bad = |c: char| (c as u32) < 32 || WIDE.iter().any(|(a, _)| *a == c);
    if !device && !name.contains(bad) && !name.ends_with(['.', ' ']) {
        return Cow::Borrowed(name);
    }
    let mut s: String = name
        .chars()
        .map(|c| match WIDE.iter().find(|(a, _)| *a == c) {
            Some((_, w)) => *w,
            // The pictures of the control characters: ␀ to ␟.
            None if (c as u32) < 32 => char::from_u32(0x2400 + c as u32).unwrap_or('_'),
            None => c,
        })
        .collect();
    if let Some(last @ ('.' | ' ')) = s.chars().last() {
        s.pop();
        s.push(if last == '.' { '．' } else { '␠' });
    }
    if device {
        s.insert(0, '_');
    }
    Cow::Owned(s)
}

/// "photo.jpg" as "photo (2).jpg".
pub fn numbered(name: &str, n: usize) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        _ => format!("{name} ({n})"),
    }
}

/// Files Windows and its programs make for themselves, of no use on a phone.
pub fn stays_here(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "desktop.ini" || n == "thumbs.db" || n.starts_with("~$") || n.starts_with("~wr") && n.ends_with(".tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_windows_cannot_have_gets_one_it_can() {
        for same in ["a.jpg", ".nomedia", "Été 2026", "写真.png", "10：30", "console.txt", "com.app"] {
            assert!(matches!(name_here(same), Cow::Borrowed(_)), "{same}");
        }
        assert_eq!(name_here("10:30?.m4a"), "10：30？.m4a");
        assert_eq!(name_here("a|b\\c*\"<>.txt"), "a｜b＼c＊＂＜＞.txt");
        assert_eq!(name_here("what..."), "what..．");
        assert_eq!(name_here("end "), "end␠");
        assert_eq!(name_here("tab\there"), "tab␉here");
        assert_eq!(name_here("aux.txt"), "_aux.txt");
        assert_eq!(name_here("LPT1"), "_LPT1");
    }

    #[test]
    fn a_path_goes_back_to_the_phones_own_names() {
        let mut odd = HashMap::new();
        assert_eq!(on_phone("", &odd), "/");
        assert_eq!(on_phone(r"DCIM\a.jpg", &odd), "/DCIM/a.jpg");
        odd.insert(r"music\ac：dc".into(), "AC:DC".into());
        odd.insert(r"music\ac：dc\what？.mp3".into(), "what?.mp3".into());
        assert_eq!(on_phone("", &odd), "/");
        assert_eq!(on_phone(r"Music\AC：DC\What？.mp3", &odd), "/Music/AC:DC/what?.mp3");
        // The same characters where the phone's own name has them stay as they are.
        assert_eq!(on_phone(r"DCIM\10：30.jpg", &odd), "/DCIM/10：30.jpg");
        rekey(&mut odd, r"Music\AC：DC", r"Music\ACDC");
        assert_eq!(on_phone(r"Music\ACDC\what？.mp3", &odd), "/Music/ACDC/what?.mp3");
        assert_eq!(odd.len(), 1);
    }

    #[test]
    fn inside_is_by_whole_names() {
        assert!(within(r"DCIM\Camera\a.jpg", r"dcim\camera"));
        assert!(within("DCIM", "DCIM"));
        assert!(within("anything", ""));
        assert!(!within(r"DCIM\Camera2\a.jpg", r"DCIM\Camera"));
        assert!(!within("DCIM", r"DCIM\Camera"));
    }

    #[test]
    fn a_deleted_folder_is_deleted_once() {
        let all: Vec<String> = [r"Trip\a.jpg", r"Trip\Day 2\b.jpg", r"Trip\Day 2", "Trip", "other.txt", "Trip2"].map(String::from).into();
        let mut top: Vec<_> = topmost(&all).into_iter().map(String::as_str).collect();
        top.sort();
        assert_eq!(top, ["Trip", "Trip2", "other.txt"]);
        // Files out of a folder that stays go one by one.
        let some: Vec<String> = [r"Trip\a.jpg", r"Trip\b.jpg"].map(String::from).into();
        assert_eq!(topmost(&some).len(), 2);
    }

    #[test]
    fn numbers_go_before_the_ending() {
        assert_eq!(numbered("photo.jpg", 2), "photo (2).jpg");
        assert_eq!(numbered("a.tar.gz", 3), "a.tar (3).gz");
        assert_eq!(numbered(".nomedia", 2), ".nomedia (2)");
        assert_eq!(numbered("folder", 2), "folder (2)");
    }

    #[test]
    fn windows_own_files_stay_here() {
        for n in ["desktop.ini", "Thumbs.db", "~$letter.docx", "~WRD0001.tmp"] {
            assert!(stays_here(n), "{n}");
        }
        for n in ["letter.docx", "~notes.txt", "wr.tmp", "song.part"] {
            assert!(!stays_here(n), "{n}");
        }
    }

    #[test]
    fn what_is_in_a_renamed_folder_goes_with_it() {
        assert_eq!(renamed(r"Trip\Day 2\a.jpg", "trip", "Journey").as_deref(), Some(r"Journey\Day 2\a.jpg"));
        assert_eq!(renamed("Trip", "Trip", r"DCIM\Trip").as_deref(), Some(r"DCIM\Trip"));
        assert_eq!(renamed(r"Trip2\a.jpg", "Trip", "Journey"), None);
        assert!(same("ÉTÉ.jpg", "été.JPG") && !same("ete.jpg", "été.jpg"));
    }

    #[test]
    fn an_address_of_explorers_is_a_path_again() {
        assert_eq!(from_url("file:///C:/Users/me/Open%20Android%20DeX/Galaxy%20A13").as_deref(), Some(r"C:\Users\me\Open Android DeX\Galaxy A13"));
        assert_eq!(from_url("file:///C:/Mus%C3%A9e/100%25").as_deref(), Some(r"C:\Musée\100%"));
        for no in ["", "https://example.com/a", "file:///C:/a%2", "file:///C:/a%zz"] {
            assert_eq!(from_url(no), None, "{no}");
        }
    }
}
