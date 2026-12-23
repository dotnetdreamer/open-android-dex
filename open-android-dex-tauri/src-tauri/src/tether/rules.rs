//! The block list: apps on this computer, and websites, kept off the phone's
//! connection. The relay checks it before it opens anything, so a block needs
//! no admin rights and works at once; open connections a new block covers are
//! closed on the spot (mod.rs). Kept in the app's folder, so a block stays
//! from one session to the next.
//!
//! It covers what goes through the relay: every app that follows this
//! computer's proxy setting. An app that ignores the setting goes its own way
//! and is not stopped by a block.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    App,
    Site,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: u64,
    pub kind: Kind,
    /// An app block: the program file. A website block: only in this program, or every app when none.
    pub exe: Option<String>,
    pub app_name: Option<String>,
    /// A website block: the name, and with `subdomains` every name under it.
    pub site: Option<String>,
    #[serde(default)]
    pub subdomains: bool,
    pub created_ms: u64,
    /// Connections stopped since this app started; not saved.
    #[serde(skip_deserializing, default)]
    pub hits: u32,
}

impl Rule {
    pub fn matches(&self, exe: &str, host: &str) -> bool {
        match self.kind {
            Kind::App => self.exe.as_deref().is_some_and(|e| !e.is_empty() && e.eq_ignore_ascii_case(exe)),
            Kind::Site => {
                let Some(site) = self.site.as_deref().filter(|s| !s.is_empty()) else { return false };
                if let Some(e) = self.exe.as_deref() {
                    if !e.eq_ignore_ascii_case(exe) {
                        return false;
                    }
                }
                let host = host.trim_end_matches('.');
                host.eq_ignore_ascii_case(site)
                    || (self.subdomains
                        && host.len() > site.len()
                        && host.as_bytes()[host.len() - site.len() - 1] == b'.'
                        && host[host.len() - site.len()..].eq_ignore_ascii_case(site))
            }
        }
    }

    /// Why a connection was stopped, in the words the details show.
    pub fn reason(&self) -> String {
        match self.kind {
            Kind::App => format!("You blocked {}", self.app_name.as_deref().or(self.exe.as_deref()).unwrap_or("this app")),
            Kind::Site => {
                let site = self.site.as_deref().unwrap_or("this website");
                match (&self.exe, self.subdomains) {
                    (None, true) => format!("You blocked {site} and every address under {site}"),
                    (None, false) => format!("You blocked {site}"),
                    (Some(exe), _) => format!(
                        "You blocked {site} in {}",
                        self.app_name.as_deref().unwrap_or(exe.as_str())
                    ),
                }
            }
        }
    }
}

/// What the page asks to block.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewRule {
    pub kind: Kind,
    pub exe: Option<String>,
    pub app_name: Option<String>,
    pub site: Option<String>,
    #[serde(default)]
    pub subdomains: bool,
}

/// A block, and how many connections the block has stopped since the app started.
struct Held {
    rule: Rule,
    hits: AtomicU32,
}

impl Held {
    fn with_count(&self) -> Rule {
        Rule { hits: self.hits.load(Ordering::Relaxed), ..self.rule.clone() }
    }
}

pub struct Rules {
    /// The blocks with their counts, under one lock. The counts once had a
    /// lock of their own, and the two were taken in two orders: the list read
    /// the counts first and the blocks second, a block allowed again took the
    /// blocks first and the counts second. The page's status (which asks for
    /// the list) and a click on Allow then waited on each other for good, and
    /// the status held the hub meanwhile, so neither Stop nor the close
    /// button got through. One lock has no order to get wrong.
    held: RwLock<Vec<Held>>,
    path: Option<PathBuf>,
}

impl Rules {
    pub fn load(path: Option<PathBuf>) -> Rules {
        let list = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Vec<Rule>>(&t).ok())
            .unwrap_or_default();
        let held = list.into_iter().map(|rule| Held { rule, hits: AtomicU32::new(0) }).collect();
        Rules { held: RwLock::new(held), path }
    }

    /// The rule that stops `exe` reaching `host`, if one does; counted as a hit.
    pub fn check(&self, exe: &str, host: &str) -> Option<Rule> {
        let held = self.held.read().unwrap();
        // A block of the whole app is the reason shown, before a website's.
        let hit = held
            .iter()
            .find(|h| h.rule.kind == Kind::App && h.rule.matches(exe, host))
            .or_else(|| held.iter().find(|h| h.rule.matches(exe, host)))?;
        hit.hits.fetch_add(1, Ordering::Relaxed);
        Some(hit.with_count())
    }

    pub fn list(&self) -> Vec<Rule> {
        let mut list: Vec<Rule> = self.held.read().unwrap().iter().map(Held::with_count).collect();
        list.sort_by(|a, b| b.created_ms.cmp(&a.created_ms));
        list
    }

    /// How many blocks there are.
    pub fn count(&self) -> usize {
        self.held.read().unwrap().len()
    }

    /// Adds a block; the same block twice is the one block. Returns it.
    pub fn add(&self, new: NewRule) -> Result<Rule, String> {
        let site = new
            .site
            .map(|s| s.trim().trim_end_matches('.').to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let exe = new.exe.map(|e| e.trim().to_string()).filter(|e| !e.is_empty());
        match new.kind {
            Kind::App if exe.is_none() => return Err("This app cannot be told apart from the other apps, so the app cannot be blocked alone.".into()),
            Kind::Site if site.is_none() => return Err("There is no website name to block.".into()),
            _ => {}
        }
        let mut held = self.held.write().unwrap();
        if let Some(same) = held.iter().find(|h| {
            let r = &h.rule;
            r.kind == new.kind
                && r.site == site
                && r.subdomains == new.subdomains
                && r.exe.as_deref().map(str::to_ascii_lowercase) == exe.as_deref().map(str::to_ascii_lowercase)
        }) {
            return Ok(same.with_count());
        }
        let id = held.iter().map(|h| h.rule.id).max().unwrap_or(0) + 1;
        let rule = Rule {
            id,
            kind: new.kind,
            exe,
            app_name: new.app_name.filter(|n| !n.trim().is_empty()),
            site,
            subdomains: new.subdomains,
            created_ms: super::watch::now_ms(),
            hits: 0,
        };
        // Its count starts with it: the number may have been another block's before.
        held.push(Held { rule: rule.clone(), hits: AtomicU32::new(0) });
        self.save(&held);
        Ok(rule)
    }

    pub fn remove(&self, id: u64) -> bool {
        let mut held = self.held.write().unwrap();
        let before = held.len();
        held.retain(|h| h.rule.id != id);
        let removed = held.len() != before;
        if removed {
            self.save(&held);
        }
        removed
    }

    fn save(&self, held: &[Held]) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        let list: Vec<&Rule> = held.iter().map(|h| &h.rule).collect();
        match serde_json::to_string_pretty(&list) {
            Ok(text) => {
                if std::fs::write(&tmp, text).is_ok() {
                    let _ = std::fs::rename(&tmp, path);
                } else {
                    log::warn!("internet: could not save the block list to {}", path.display());
                }
            }
            Err(e) => log::warn!("internet: could not save the block list: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(site: &str, subdomains: bool, exe: Option<&str>) -> Rule {
        Rule {
            id: 1,
            kind: Kind::Site,
            exe: exe.map(str::to_string),
            app_name: None,
            site: Some(site.into()),
            subdomains,
            created_ms: 0,
            hits: 0,
        }
    }

    #[test]
    fn a_website_block_covers_the_names_under_it_only_when_asked() {
        let whole = site("example.com", true, None);
        assert!(whole.matches("a.exe", "example.com"));
        assert!(whole.matches("a.exe", "cdn.Example.com"));
        assert!(!whole.matches("a.exe", "badexample.com"));
        let one = site("example.com", false, None);
        assert!(!one.matches("a.exe", "cdn.example.com"));
    }

    #[test]
    fn a_website_block_for_one_app_leaves_the_others() {
        let r = site("youtube.com", true, Some("msedge.exe"));
        assert!(r.matches("MSEDGE.EXE", "www.youtube.com"));
        assert!(!r.matches("chrome.exe", "www.youtube.com"));
    }

    #[test]
    fn an_app_block_is_by_its_file() {
        let r = Rule {
            id: 1,
            kind: Kind::App,
            exe: Some("OneDrive.exe".into()),
            app_name: Some("Microsoft OneDrive".into()),
            site: None,
            subdomains: false,
            created_ms: 0,
            hits: 0,
        };
        assert!(r.matches("onedrive.exe", "anything.example"));
        assert!(!r.matches("", "anything.example"));
    }

    #[test]
    fn the_same_block_twice_is_one_block() {
        let rules = Rules::load(None);
        let new = || NewRule { kind: Kind::Site, exe: None, app_name: None, site: Some("Ads.Example.".into()), subdomains: true };
        let a = rules.add(new()).unwrap();
        let b = rules.add(new()).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(rules.list().len(), 1);
        assert_eq!(a.site.as_deref(), Some("ads.example"));
        assert!(rules.check("x.exe", "tracker.ads.example").is_some());
        assert_eq!(rules.list()[0].hits, 1);
    }

    #[test]
    fn a_new_block_starts_its_own_count() {
        let rules = Rules::load(None);
        let site = |name: &str| NewRule { kind: Kind::Site, exe: None, app_name: None, site: Some(name.into()), subdomains: false };
        let a = rules.add(site("a.example")).unwrap();
        for _ in 0..5 {
            assert!(rules.check("x.exe", "a.example").is_some());
        }
        assert_eq!(rules.list()[0].hits, 5);
        assert!(rules.remove(a.id));
        rules.add(site("b.example")).unwrap();
        assert_eq!(rules.list()[0].hits, 0, "a block that stopped nothing says so");
    }

    #[test]
    fn an_app_block_is_named_before_a_website_block() {
        let rules = Rules::load(None);
        rules
            .add(NewRule { kind: Kind::Site, exe: None, app_name: None, site: Some("example.com".into()), subdomains: true })
            .unwrap();
        rules
            .add(NewRule { kind: Kind::App, exe: Some("game.exe".into()), app_name: Some("Game".into()), site: None, subdomains: false })
            .unwrap();
        let hit = rules.check("GAME.EXE", "cdn.example.com").unwrap();
        assert_eq!(hit.kind, Kind::App, "the whole app is blocked: that is the reason shown");
        assert_eq!(hit.reason(), "You blocked Game");
        // Another app reaching the same website is stopped by the website block.
        assert_eq!(rules.check("browser.exe", "cdn.example.com").unwrap().kind, Kind::Site);
    }

    /// The page asks for the list with its counts once a second, the relay
    /// checks every new connection against the list, and a block is made or
    /// allowed again whenever the person says: the three never end up waiting
    /// on each other, and no count is lost between them.
    #[test]
    fn the_list_the_checks_and_a_block_allowed_again_never_wait_on_each_other() {
        use std::sync::{mpsc, Arc};
        use std::time::Duration;

        const ROUNDS: usize = 20_000;
        let rules = Arc::new(Rules::load(None));
        let site = |name: String| NewRule { kind: Kind::Site, exe: None, app_name: None, site: Some(name), subdomains: true };
        let kept = rules.add(site("kept.example".into())).unwrap();
        let (done_tx, done_rx) = mpsc::channel::<&'static str>();
        let run = |name: &'static str, work: Box<dyn Fn(usize) + Send>| {
            let tx = done_tx.clone();
            std::thread::spawn(move || {
                for i in 0..ROUNDS {
                    work(i);
                }
                let _ = tx.send(name);
            });
        };
        let r = rules.clone();
        run("the list", Box::new(move |_| drop(r.list())));
        let r = rules.clone();
        run("the checks", Box::new(move |_| assert!(r.check("x.exe", "www.kept.example").is_some())));
        let r = rules.clone();
        run(
            "a block made and allowed again",
            Box::new(move |i| {
                let rule = r.add(site(format!("s{i}.example"))).unwrap();
                assert!(r.remove(rule.id));
            }),
        );
        let mut finished = Vec::new();
        for _ in 0..3 {
            match done_rx.recv_timeout(Duration::from_secs(20)) {
                Ok(name) => finished.push(name),
                Err(_) => panic!("stuck: only {finished:?} got through, the rest wait on each other for good"),
            }
        }
        let list = rules.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, kept.id);
        assert_eq!(list[0].hits, ROUNDS as u32, "every check counted");
    }
}
