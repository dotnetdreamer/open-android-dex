//! The whole website a name is part of: "googlevideo.com" for
//! "rr4---sn-5hne6nzk.googlevideo.com", so a block can cover "every address
//! under" the website and not one of its hundred servers.
//!
//! Where a website's own name ends and the name of whoever hands out names
//! begins is not in the name: "example.gob.mx" is a website and "gob.mx" is
//! every office of a government, "someone.github.io" is one person's pages and
//! "github.io" is everyone's. A rule of thumb (the last two parts, three for a
//! few countries) gets those wrong, and a block made from a wrong answer takes
//! down websites that have nothing to do with each other. The answer is a
//! list, the Public Suffix List (publicsuffix.org), the one the browsers go
//! by: every ending under which names are handed out to the public, the
//! registries' ("co.uk") and the companies' ("github.io", "r2.dev").
//!
//! A copy of the list is compiled into the app, unchanged as published
//! (`public_suffix_list.dat`, its date in its first lines), and read with the
//! list's own rules, the same on every system.
//!
//! Windows has a list of its own, behind its address parser, and that one was
//! asked here at first. It is years behind. Asked in November 2026 about a
//! website under each of the public list's endings, Windows named a wider
//! website than the public list for 2,071 of the 10,487: "r2.dev" for
//! "pub-123.r2.dev", "gitbook.io" for "project.gitbook.io". A block of "every
//! address under" such a name is a block of every customer of a hosting
//! service.
//!
//! A copy grows old as well: an ending added to the public list after the
//! copy's date is not known here, and an address under a new ending of a
//! company gets the company's own name for its website until the copy is
//! refreshed (doc/phone-internet.md says how). The menu item names the name a
//! block covers in full, so what is blocked is said before the click.

use std::collections::HashSet;
use std::sync::OnceLock;

/// The Public Suffix List as published: one rule a line, `//` for a comment.
const PUBLISHED: &str = include_str!("public_suffix_list.dat");

/// The list's rules, each in the form names take on the wire (letters of
/// other alphabets as "xn--…"), since that is the form an address reaches the
/// relay in.
struct Endings {
    /// "com", "co.uk", "github.io": the name is an ending.
    plain: HashSet<String>,
    /// "*.ck" is kept as "ck": every name right under it is an ending too.
    every_name_under: HashSet<String>,
    /// "!www.ck" is kept as "www.ck": a website after all, whatever a rule above says.
    not_an_ending: HashSet<String>,
}

fn endings() -> &'static Endings {
    static ENDINGS: OnceLock<Endings> = OnceLock::new();
    ENDINGS.get_or_init(|| read(PUBLISHED))
}

/// The rules in the list's text. A line's rule is its first word; a rule that
/// cannot be put in the wire's form is left out (the list has none such).
fn read(text: &str) -> Endings {
    let mut list = Endings { plain: HashSet::new(), every_name_under: HashSet::new(), not_an_ending: HashSet::new() };
    for line in text.lines() {
        let Some(rule) = line.split_whitespace().next().filter(|rule| !rule.starts_with("//")) else { continue };
        let (kind, name) = match (rule.strip_prefix('!'), rule.strip_prefix("*.")) {
            (Some(name), _) => (&mut list.not_an_ending, name),
            (None, Some(name)) => (&mut list.every_name_under, name),
            (None, None) => (&mut list.plain, rule),
        };
        if let Some(name) = on_the_wire(name) {
            kind.insert(name);
        }
    }
    list
}

/// A rule's name in the form names take on the wire: lower case, each part
/// with other letters than the plain ones written as "xn--…".
fn on_the_wire(name: &str) -> Option<String> {
    let parts: Option<Vec<String>> = name.to_lowercase().split('.').map(part_on_the_wire).collect();
    Some(parts?.join(".")).filter(|name| !name.is_empty())
}

/// One part of a name on the wire: as it is when its letters are the plain
/// ones, else "xn--" and the part in Punycode (RFC 3492). None for a part
/// that is empty or too long to write so.
fn part_on_the_wire(part: &str) -> Option<String> {
    if part.is_empty() {
        return None;
    }
    if part.is_ascii() {
        return Some(part.to_string());
    }
    const BASE: u32 = 36;
    const T_MIN: u32 = 1;
    const T_MAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    fn digit(d: u32) -> char {
        (if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 }) as char
    }
    fn adapt(delta: u32, points: u32, first: bool) -> u32 {
        let mut delta = if first { delta / DAMP } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((BASE - T_MIN) * T_MAX) / 2 {
            delta /= BASE - T_MIN;
            k += BASE;
        }
        k + ((BASE - T_MIN + 1) * delta) / (delta + SKEW)
    }
    let letters: Vec<u32> = part.chars().map(|c| c as u32).collect();
    let mut out: String = part.chars().filter(char::is_ascii).collect();
    let plain = out.len() as u32;
    if plain > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut done) = (128u32, 0u32, 72u32, plain);
    while (done as usize) < letters.len() {
        let next = *letters.iter().filter(|&&c| c >= n).min()?;
        delta = delta.checked_add((next - n).checked_mul(done + 1)?)?;
        n = next;
        for &c in &letters {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        T_MIN
                    } else if k >= bias + T_MAX {
                        T_MAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    out.push(digit(t + (q - t) % (BASE - t)));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(digit(q));
                bias = adapt(delta, done + 1, done == plain);
                delta = 0;
                done += 1;
            }
        }
        delta = delta.checked_add(1)?;
        n = n.checked_add(1)?;
    }
    Some(format!("xn--{out}")).filter(|part| part.len() <= 63)
}

/// The name a website's owner holds, by the list's own rules: the ending the
/// name sits under, and one part more. None when the name is an ending itself.
///
/// The ending is the longest rule that fits; a rule of "every name under"
/// fits one part more than its own name; a "not an ending" rule beats both;
/// and a name no rule fits has its last part for an ending.
fn held_name<'a>(host: &'a str, list: &Endings) -> Option<&'a str> {
    // Where each part begins, so "the name from part i on" is a slice of the name.
    let starts: Vec<usize> = std::iter::once(0).chain(host.match_indices('.').map(|(i, _)| i + 1)).collect();
    let parts = starts.len();
    let from = |i: usize| &host[starts[i]..];
    let ending_parts = if let Some(i) = (0..parts).find(|&i| list.not_an_ending.contains(from(i))) {
        parts - i - 1
    } else {
        (0..parts)
            .find(|&i| list.plain.contains(from(i)) || (i + 1 < parts && list.every_name_under.contains(from(i + 1))))
            .map_or(1, |i| parts - i)
    };
    (parts > ending_parts).then(|| from(parts - ending_parts - 1))
}

/// The whole website `host` is part of, when that is a wider name than `host`
/// itself. None for an address in numbers, a name with one part, and a name
/// that is a whole website already.
pub fn site_of(host: &str) -> Option<String> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    // A name: parts of letters, digits and hyphens with dots between, at least two.
    let a_name = host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|part| {
            !part.is_empty() && part.len() <= 63 && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    // An address in numbers has no website above it: no name ends in a part that is all digits,
    // and whatever does ("192.168.2.254", and the shorter ways of writing such an address,
    // "10.1" or "127.1.2") is an address.
    let in_numbers = host.rsplit('.').next().is_some_and(|last| last.bytes().all(|b| b.is_ascii_digit()));
    if !a_name || in_numbers {
        return None;
    }
    held_name(&host, endings()).filter(|site| *site != host).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_a_name_under_a_website_has_no_whole_website() {
        for host in [
            "",
            "localhost",
            "192.168.2.254",
            "10.106.179.62",
            // Shorter ways of writing an address in numbers, and numbers no address can have.
            "10.1",
            "127.1.2",
            "999.1.1.1",
            "2606:4700::1111",
            "example.com:443",
            "bad host.example",
            ".",
            "a..b",
            "a_b.example.com",
        ] {
            assert_eq!(site_of(host), None, "{host:?}");
        }
    }

    /// The endings a rule of thumb gets wrong are the point.
    #[test]
    fn the_whole_website_is_what_the_public_list_of_endings_says() {
        // On a thread of its own, as the app's calls are.
        std::thread::spawn(|| {
            let wider = [
                ("www.example.com", "example.com"),
                ("www.nu.nl", "nu.nl"),
                ("mijn.ing.nl", "ing.nl"),
                ("a.b.ing.nl", "ing.nl"),
                ("api.t.co", "t.co"),
                ("www.x.ai", "x.ai"),
                ("rr4---sn-5hne6nzk.googlevideo.com", "googlevideo.com"),
                ("WWW.BBC.co.uk.", "bbc.co.uk"),
                ("shop.news.com.au", "news.com.au"),
                ("a.b.co.jp", "b.co.jp"),
                ("portal.example.ac.nz", "example.ac.nz"),
                // A government's, a police force's and a school district's endings: three parts and four.
                ("www.example.gob.mx", "example.gob.mx"),
                ("sub.example.gouv.fr", "example.gouv.fr"),
                ("a.b.example.police.uk", "example.police.uk"),
                ("www.example.k12.ca.us", "example.k12.ca.us"),
                // An ending that is a company's, with a website per customer under it.
                ("cdn.someone.github.io", "someone.github.io"),
            ];
            for (host, site) in wider {
                assert_eq!(site_of(host).as_deref(), Some(site), "{host}");
            }
            // A whole website already: no wider name, and never the ending alone.
            for host in ["example.com", "t.co", "www.gov.uk", "example.gob.mx", "someone.github.io", "nas.home"] {
                assert_eq!(site_of(host), None, "{host}");
            }
            // Asked again, the answer is the same.
            assert_eq!(site_of("www.example.gob.mx").as_deref(), Some("example.gob.mx"));
        })
        .join()
        .unwrap();
    }

    /// The second audit's finding: a customer's address under a hosting
    /// service's ending is a whole website, and the service's ending is never
    /// offered as "every address under". One part deeper, the customer's
    /// address is the whole website.
    #[test]
    fn a_customers_address_under_a_hosting_services_ending_is_a_whole_website() {
        let customers = [
            // The two the audit named: Windows' own list says "r2.dev" and "gitbook.io" for these.
            "pub-123.r2.dev",
            "project.gitbook.io",
            "myapp.vercel.app",
            "mysite.netlify.app",
            "proj.pages.dev",
            "name.workers.dev",
            "proj.web.app",
            "proj.firebaseapp.com",
            "app.herokuapp.com",
            "app.onrender.com",
            "someone.github.io",
            "group.gitlab.io",
            "someone.blogspot.com",
            "bucket.s3.amazonaws.com",
            "app.azurewebsites.net",
            "d111.cloudfront.net",
            "app.fly.dev",
            "shop.myshopify.com",
        ];
        for customer in customers {
            assert_eq!(site_of(customer), None, "{customer} is one customer's whole website");
            let deeper = format!("cdn.{customer}");
            assert_eq!(site_of(&deeper).as_deref(), Some(customer), "{deeper}");
        }
    }

    /// The list's two special kinds of rule, and a name no rule fits.
    #[test]
    fn every_name_under_and_not_an_ending_rules_are_followed() {
        let cases = [
            // "*.ck": every name right under "ck" is an ending. "!www.ck": that one is a website.
            ("a.b.ck", None),
            ("x.a.b.ck", Some("a.b.ck")),
            ("www.ck", None),
            ("a.www.ck", Some("www.ck")),
            // "*.kobe.jp" and "!city.kobe.jp".
            ("a.b.kobe.jp", None),
            ("x.a.b.kobe.jp", Some("a.b.kobe.jp")),
            ("city.kobe.jp", None),
            ("a.city.kobe.jp", Some("city.kobe.jp")),
            // No rule fits: the last part is the ending, as the list says to take it.
            ("a.nas.home", Some("nas.home")),
            ("printer.office.lan", Some("office.lan")),
        ];
        for (host, site) in cases {
            assert_eq!(site_of(host).as_deref(), site, "{host}");
        }
    }

    /// Endings in other letters reach the relay as "xn--…": the list has them in the letters themselves.
    #[test]
    fn endings_in_other_letters_are_known_in_the_form_they_arrive_in() {
        let cases = [
            // 中国, 香港: whole endings.
            ("x.xn--fiqs8s", None),
            ("a.x.xn--fiqs8s", Some("x.xn--fiqs8s")),
            ("a.x.xn--j6w193g", Some("x.xn--j6w193g")),
            // 公司.cn and 公司.香港: endings of two parts.
            ("foo.xn--55qx5d.cn", None),
            ("www.foo.xn--55qx5d.cn", Some("foo.xn--55qx5d.cn")),
            ("a.x.xn--55qx5d.xn--j6w193g", Some("x.xn--55qx5d.xn--j6w193g")),
        ];
        for (host, site) in cases {
            assert_eq!(site_of(host).as_deref(), site, "{host}");
        }
    }

    #[test]
    fn other_letters_are_written_as_the_wire_writes_them() {
        let known = [
            ("公司", "xn--55qx5d"),
            ("香港", "xn--j6w193g"),
            ("中国", "xn--fiqs8s"),
            ("中國", "xn--fiqz9s"),
            ("рф", "xn--p1ai"),
            ("ไทย", "xn--o3cw4h"),
            ("한국", "xn--3e0b707e"),
            ("भारत", "xn--h2brj9c"),
            ("السعودية", "xn--mgberp4a5d4ar"),
            ("bücher", "xn--bcher-kva"),
            ("straße", "xn--strae-oqa"),
            ("plain", "plain"),
        ];
        for (letters, wire) in known {
            assert_eq!(part_on_the_wire(letters).as_deref(), Some(wire), "{letters}");
        }
        assert_eq!(on_the_wire("公司.香港").as_deref(), Some("xn--55qx5d.xn--j6w193g"));
        assert_eq!(on_the_wire("Example.COM").as_deref(), Some("example.com"));
        assert_eq!(on_the_wire(""), None);
        assert_eq!(on_the_wire("a..b"), None);
    }

    /// The list's own text says, for most endings in other letters, how the
    /// registry writes the ending on the wire ("// xn--fiqs8s : CNNIC" above
    /// "中国"): every one of those is written the same way here.
    #[test]
    fn the_lists_own_notes_agree_with_how_its_endings_are_written_here() {
        let mut checked = 0;
        let mut noted: Option<&str> = None;
        for line in PUBLISHED.lines() {
            if let Some(note) = line.strip_prefix("// xn--") {
                noted = line[3..].split_whitespace().next().filter(|_| note.contains(" : "));
                continue;
            }
            if line.trim().is_empty() {
                noted = None;
                continue;
            }
            if line.starts_with("//") {
                continue;
            }
            // The ending right under its note, and only a whole ending of one part.
            if let Some(wire) = noted.take() {
                let rule = line.split_whitespace().next().unwrap();
                if !rule.is_ascii() && !rule.contains('.') {
                    assert_eq!(on_the_wire(rule).as_deref(), Some(wire), "{rule}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "only {checked} endings had a note to check against");
    }

    /// The copy compiled in is the whole list, and every rule of it was understood.
    #[test]
    fn the_list_compiled_in_is_whole() {
        assert!(PUBLISHED.contains("===BEGIN ICANN DOMAINS===") && PUBLISHED.contains("===END PRIVATE DOMAINS==="));
        let rules = PUBLISHED.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("//")).count();
        let list = endings();
        assert_eq!(
            list.plain.len() + list.every_name_under.len() + list.not_an_ending.len(),
            rules,
            "every rule of the list is kept, each once"
        );
        assert!(rules > 9_000, "{rules} rules");
        for known in ["com", "co.uk", "github.io", "r2.dev", "gitbook.io", "xn--fiqs8s"] {
            assert!(list.plain.contains(known), "{known}");
        }
        assert!(list.every_name_under.contains("ck") && list.not_an_ending.contains("www.ck"));
    }
}
