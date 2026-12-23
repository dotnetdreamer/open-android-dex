//! The adapter's own answers to name questions (DNS).
//!
//! A program that goes out through the adapter asks for a website's address
//! first, and the relay reaches a website by its name: the phone looks the
//! name up itself, with the phone's own name servers, a VPN's included. So a
//! name asked through the adapter gets an address out of a range used nowhere
//! on the internet (198.18.0.0/15, set aside for tests by RFC 2544), kept for
//! the name while the adapter is up, and a connection to that address is
//! carried to the name (engine.rs).
//!
//! What is answered, and what is not:
//!
//! - An IPv4 address (A) for a name with a dot in it: an address of the range
//! - An IPv6 address (AAAA), or a service record a browser asks beside the
//!   address (HTTPS, SVCB): "the name has none", so the program takes the
//!   IPv4 address
//! - A name of the local network (one word, `.local`, `.lan`, `.home.arpa`
//!   and the like), an address looked up backwards, and every other kind of
//!   record: "could not be answered" (SERVFAIL), which leaves Windows to ask
//!   the computer's other name servers
//! - Anything that is not one plain question: nothing

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The range the adapter's addresses come from: 198.18.0.0/15.
pub const RANGE: Ipv4Addr = Ipv4Addr::new(198, 18, 0, 0);
pub const RANGE_BITS: u8 = 15;
/// The adapter's own address in the range.
pub const ADAPTER: Ipv4Addr = Ipv4Addr::new(198, 18, 0, 1);
/// The address programs are told to ask names at. No program listens there:
/// every name question that enters the adapter is answered by the engine.
pub const NAME_SERVER: Ipv4Addr = Ipv4Addr::new(198, 18, 0, 2);

const FIRST: u32 = u32::from_be_bytes([198, 18, 1, 0]);
const LAST: u32 = u32::from_be_bytes([198, 19, 255, 254]);

/// How long a program may keep an answer. Short: an answer left in Windows'
/// own memory when the adapter goes away points nowhere, for this long at most.
const KEEP_SECS: u32 = 15;

/// An address given to a name is not given to another name while a program
/// may still be using it.
const IN_USE: Duration = Duration::from_secs(600);

const TYPE_A: u16 = 1;
const TYPE_AAAA: u16 = 28;
const TYPE_SVCB: u16 = 64;
const TYPE_HTTPS: u16 = 65;
const CLASS_IN: u16 = 1;

const NO_ERROR: u8 = 0;
const SERVFAIL: u8 = 2;

/// True for an address of the adapter's range.
pub fn in_range(ip: Ipv4Addr) -> bool {
    let mask = u32::MAX << (32 - RANGE_BITS);
    u32::from(ip) & mask == u32::from(RANGE)
}

/// The names asked through the adapter, each with the address it was given.
pub struct Names {
    inner: Mutex<Inner>,
}

struct Inner {
    by_name: HashMap<String, u32>,
    by_address: HashMap<u32, (String, Instant)>,
    next: u32,
}

impl Default for Names {
    fn default() -> Self {
        Names::new()
    }
}

impl Names {
    pub fn new() -> Names {
        Names { inner: Mutex::new(Inner { by_name: HashMap::new(), by_address: HashMap::new(), next: FIRST }) }
    }

    /// The address for `name`: the one it has, or the next one free.
    pub fn address_of(&self, name: &str) -> Ipv4Addr {
        self.address_at(name, Instant::now())
    }

    fn address_at(&self, name: &str, now: Instant) -> Ipv4Addr {
        let name = plain(name);
        let mut inner = self.inner.lock().unwrap();
        if let Some(&a) = inner.by_name.get(&name) {
            if let Some(entry) = inner.by_address.get_mut(&a) {
                entry.1 = now;
            }
            return Ipv4Addr::from(a);
        }
        // The next address nobody has, or whose name has not been asked or used for a while.
        // Past a bounded look the oldest of the ones looked at is taken: a session with more
        // names in use at once than the range has addresses is not a real one.
        let mut pick = inner.next;
        let mut oldest = (pick, now);
        for _ in 0..4096 {
            match inner.by_address.get(&pick) {
                None => {
                    oldest = (pick, now);
                    break;
                }
                Some((_, used)) if now.saturating_duration_since(*used) >= IN_USE => {
                    oldest = (pick, *used);
                    break;
                }
                Some((_, used)) => {
                    if *used < oldest.1 {
                        oldest = (pick, *used);
                    }
                }
            }
            pick = if pick >= LAST { FIRST } else { pick + 1 };
        }
        let a = oldest.0;
        if let Some((old, _)) = inner.by_address.remove(&a) {
            inner.by_name.remove(&old);
        }
        inner.by_name.insert(name.clone(), a);
        inner.by_address.insert(a, (name, now));
        inner.next = if a >= LAST { FIRST } else { a + 1 };
        Ipv4Addr::from(a)
    }

    /// The name `address` was given to, if any. Asking keeps the address the name's.
    pub fn name_at(&self, address: Ipv4Addr) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        let entry = inner.by_address.get_mut(&u32::from(address))?;
        entry.1 = Instant::now();
        Some(entry.0.clone())
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A name as it is kept: lower case, no dot at the end.
fn plain(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// True for a name the internet's name servers know nothing of: one word, or
/// a name under an ending kept for networks at home and at work.
pub fn is_local(name: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "local", "localhost", "localdomain", "lan", "home", "internal", "intranet", "corp", "private", "arpa", "invalid",
        "test", "onion",
    ];
    let name = plain(name);
    let Some((_, last)) = name.rsplit_once('.') else { return true };
    ENDINGS.contains(&last) || name.ends_with(".fritz.box")
}

/// One question out of a message, or None for anything that is not exactly
/// one plain question.
struct Question<'a> {
    id: u16,
    recursion_desired: bool,
    /// The question as it stands in the message: the name, the kind, the class.
    raw: &'a [u8],
    name: String,
    kind: u16,
    class: u16,
}

fn question(message: &[u8]) -> Option<Question<'_>> {
    if message.len() < 12 {
        return None;
    }
    let id = u16::from_be_bytes([message[0], message[1]]);
    let flags = u16::from_be_bytes([message[2], message[3]]);
    let is_answer = flags & 0x8000 != 0;
    let opcode = (flags >> 11) & 0xf;
    let questions = u16::from_be_bytes([message[4], message[5]]);
    if is_answer || opcode != 0 || questions != 1 {
        return None;
    }
    let mut at = 12;
    let mut name = String::new();
    loop {
        let len = *message.get(at)? as usize;
        at += 1;
        if len == 0 {
            break;
        }
        // A pointer has no place in a question, and a label is 63 bytes at most.
        if len > 63 {
            return None;
        }
        let label = message.get(at..at + len)?;
        if !label.iter().all(|b| b.is_ascii_graphic() && *b != b'.') {
            return None;
        }
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(std::str::from_utf8(label).ok()?);
        at += len;
        if name.len() > 253 {
            return None;
        }
    }
    let tail = message.get(at..at + 4)?;
    let kind = u16::from_be_bytes([tail[0], tail[1]]);
    let class = u16::from_be_bytes([tail[2], tail[3]]);
    Some(Question { id, recursion_desired: flags & 0x0100 != 0, raw: &message[12..at + 4], name, kind, class })
}

fn reply(q: &Question<'_>, code: u8, address: Option<Ipv4Addr>) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + q.raw.len() + 16);
    out.extend_from_slice(&q.id.to_be_bytes());
    // An answer, recursion available, and the asker's own "recursion desired".
    let flags: u16 = 0x8000 | 0x0080 | if q.recursion_desired { 0x0100 } else { 0 } | code as u16;
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(address.is_some() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(q.raw);
    if let Some(a) = address {
        // The name again, as a pointer to the question's.
        out.extend_from_slice(&[0xc0, 0x0c]);
        out.extend_from_slice(&TYPE_A.to_be_bytes());
        out.extend_from_slice(&CLASS_IN.to_be_bytes());
        out.extend_from_slice(&KEEP_SECS.to_be_bytes());
        out.extend_from_slice(&4u16.to_be_bytes());
        out.extend_from_slice(&a.octets());
    }
    out
}

/// The answer to one name question, or None where nothing is answered.
pub fn answer(message: &[u8], names: &Names) -> Option<Vec<u8>> {
    let q = question(message)?;
    if q.class != CLASS_IN || q.name.is_empty() || is_local(&q.name) {
        return Some(reply(&q, SERVFAIL, None));
    }
    Some(match q.kind {
        TYPE_A => reply(&q, NO_ERROR, Some(names.address_of(&q.name))),
        TYPE_AAAA | TYPE_HTTPS | TYPE_SVCB => reply(&q, NO_ERROR, None),
        _ => reply(&q, SERVFAIL, None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(name: &str, kind: u16) -> Vec<u8> {
        let mut m = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.').filter(|l| !l.is_empty()) {
            m.push(label.len() as u8);
            m.extend_from_slice(label.as_bytes());
        }
        m.push(0);
        m.extend_from_slice(&kind.to_be_bytes());
        m.extend_from_slice(&CLASS_IN.to_be_bytes());
        m
    }

    fn code(answer: &[u8]) -> u8 {
        answer[3] & 0x0f
    }

    fn answers(answer: &[u8]) -> u16 {
        u16::from_be_bytes([answer[6], answer[7]])
    }

    fn address(answer: &[u8]) -> Ipv4Addr {
        let n = answer.len();
        Ipv4Addr::new(answer[n - 4], answer[n - 3], answer[n - 2], answer[n - 1])
    }

    #[test]
    fn a_name_gets_an_address_of_the_range_and_keeps_it() {
        let names = Names::new();
        let first = answer(&ask("example.com", TYPE_A), &names).unwrap();
        assert_eq!((code(&first), answers(&first)), (NO_ERROR, 1));
        let a = address(&first);
        assert!(in_range(a), "{a}");
        assert_ne!(a, ADAPTER);
        assert_ne!(a, NAME_SERVER);
        assert_eq!(names.name_at(a).as_deref(), Some("example.com"));
        // Asked again, in capitals and with the dot at the end: the same address.
        let again = answer(&ask("EXAMPLE.com.", TYPE_A), &names).unwrap();
        assert_eq!(address(&again), a);
        // Another name: another address.
        let other = answer(&ask("example.org", TYPE_A), &names).unwrap();
        assert_ne!(address(&other), a);
        assert_eq!(names.len(), 2);
    }

    #[test]
    fn the_answer_is_the_askers_own_question_answered() {
        let names = Names::new();
        let q = ask("www.example.com", TYPE_A);
        let a = answer(&q, &names).unwrap();
        assert_eq!(&a[..2], &q[..2], "the asker's number");
        assert_eq!(a[2] & 0x80, 0x80, "an answer");
        assert_eq!(a[2] & 0x01, 0x01, "recursion desired, as asked");
        assert_eq!(a[3] & 0x80, 0x80, "recursion available");
        assert_eq!(&a[12..12 + q.len() - 12], &q[12..], "the question, as asked");
        // The record: a pointer to the name, A, IN, the seconds, four bytes.
        let record = &a[q.len()..];
        assert_eq!(&record[..2], &[0xc0, 0x0c]);
        assert_eq!(&record[2..6], &[0, 1, 0, 1]);
        assert_eq!(u32::from_be_bytes([record[6], record[7], record[8], record[9]]), KEEP_SECS);
        assert_eq!(&record[10..12], &[0, 4]);
        assert_eq!(record.len(), 16);
    }

    #[test]
    fn an_ipv6_address_and_a_browsers_service_record_are_said_not_to_be_there() {
        let names = Names::new();
        for kind in [TYPE_AAAA, TYPE_HTTPS, TYPE_SVCB] {
            let a = answer(&ask("example.com", kind), &names).unwrap();
            assert_eq!((code(&a), answers(&a)), (NO_ERROR, 0), "kind {kind}");
        }
        assert!(names.is_empty(), "no address is given for a question that gets none");
    }

    #[test]
    fn a_name_of_the_local_network_and_other_records_are_left_to_the_other_name_servers() {
        let names = Names::new();
        for name in ["nas", "printer.local", "router.lan", "pc.home.arpa", "fritz.box.fritz.box", "2.0.18.198.in-addr.arpa"] {
            let a = answer(&ask(name, TYPE_A), &names).unwrap();
            assert_eq!((code(&a), answers(&a)), (SERVFAIL, 0), "{name}");
        }
        // TXT, MX, SRV, PTR, ANY.
        for kind in [16u16, 15, 33, 12, 255] {
            let a = answer(&ask("example.com", kind), &names).unwrap();
            assert_eq!((code(&a), answers(&a)), (SERVFAIL, 0), "kind {kind}");
        }
        assert!(names.is_empty());
    }

    #[test]
    fn what_is_not_one_plain_question_gets_no_answer() {
        let names = Names::new();
        assert!(answer(&[], &names).is_none());
        assert!(answer(&[0; 11], &names).is_none());
        // An answer, not a question.
        let mut m = ask("example.com", TYPE_A);
        m[2] |= 0x80;
        assert!(answer(&m, &names).is_none());
        // Two questions.
        let mut m = ask("example.com", TYPE_A);
        m[5] = 2;
        assert!(answer(&m, &names).is_none());
        // Cut short in the name, and in the kind.
        let m = ask("example.com", TYPE_A);
        assert!(answer(&m[..15], &names).is_none());
        assert!(answer(&m[..m.len() - 2], &names).is_none());
        // A pointer where the name should be.
        let mut m = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0, 0xc0, 0x0c];
        m.extend_from_slice(&[0, 1, 0, 1]);
        assert!(answer(&m, &names).is_none());
        // Another opcode (a status request).
        let mut m = ask("example.com", TYPE_A);
        m[2] |= 0x10;
        assert!(answer(&m, &names).is_none());
        assert!(names.is_empty());
    }

    #[test]
    fn a_question_with_more_behind_it_is_answered_all_the_same() {
        // What Windows and browsers send: an OPT record after the question (EDNS).
        let names = Names::new();
        let mut m = ask("example.com", TYPE_A);
        m[11] = 1;
        m.extend_from_slice(&[0, 0, 41, 0x04, 0xd0, 0, 0, 0, 0, 0, 0]);
        let a = answer(&m, &names).unwrap();
        assert_eq!((code(&a), answers(&a)), (NO_ERROR, 1));
        assert_eq!(u16::from_be_bytes([a[10], a[11]]), 0, "nothing of the asker's extra record is repeated");
    }

    #[test]
    fn the_range_is_gone_round_without_taking_an_address_in_use() {
        let names = Names::new();
        let start = Instant::now();
        let first = names.address_at("first.example", start);
        let second = names.address_at("second.example", start);
        assert_eq!(u32::from(first), FIRST);
        assert_eq!(u32::from(second), FIRST + 1);
        // The next address to give is the first one again, as after a whole round.
        names.inner.lock().unwrap().next = FIRST;
        // Both are in use: the newcomer gets the address after them.
        let third = names.address_at("third.example", start + Duration::from_secs(1));
        assert_eq!(u32::from(third), FIRST + 2);
        assert_eq!(names.name_at(first).as_deref(), Some("first.example"));
        // Long after, with the first one asked again meanwhile: the second one's address is free.
        let later = start + IN_USE + Duration::from_secs(5);
        assert_eq!(names.address_at("first.example", later), first);
        names.inner.lock().unwrap().next = FIRST;
        let fourth = names.address_at("fourth.example", later);
        assert_eq!(fourth, second);
        assert_eq!(names.inner.lock().unwrap().by_name.get("second.example"), None, "the name the address was taken from is forgotten");
        assert_eq!(names.name_at(second).as_deref(), Some("fourth.example"));
    }

    #[test]
    fn the_last_address_is_followed_by_the_first() {
        let names = Names::new();
        names.inner.lock().unwrap().next = LAST;
        let a = names.address_of("a.example");
        let b = names.address_of("b.example");
        assert_eq!(u32::from(a), LAST);
        assert_eq!(u32::from(b), FIRST);
        assert!(in_range(a) && in_range(b));
    }

    #[test]
    fn the_range_is_what_it_says() {
        assert!(in_range(Ipv4Addr::new(198, 18, 0, 0)));
        assert!(in_range(Ipv4Addr::new(198, 19, 255, 255)));
        assert!(!in_range(Ipv4Addr::new(198, 17, 255, 255)));
        assert!(!in_range(Ipv4Addr::new(198, 20, 0, 0)));
        assert!(in_range(ADAPTER) && in_range(NAME_SERVER));
        assert!(FIRST > u32::from(NAME_SERVER));
    }
}
