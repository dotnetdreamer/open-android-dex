//! The phone's part: the program in our app there that reads and sends the
//! texts, and the one line by which this computer starts it.
//!
//! That line runs with adb's rights, more than any app has. So nothing in it is
//! taken from what the phone says at the door (`door`): where our app is not on
//! a phone, or an older one without the door, any other app can answer in its
//! name. The words are the ones below. Where our app lies is Android's own word
//! (`pm path`), and has to look like it. And only a build of it is started that
//! this computer knows: the one it brings, or the one it put on that phone
//! ([`super::OverAdb::looks_at_the_app`]).

use crate::adb::LAUNCHER_PACKAGE;

/// The program, in the launcher.
const PART: &str = "com.ccrstech.openandroiddex.launcher.PhoneHelper";

/// The launcher on a phone. Made by [`read`] alone, so there is none in a place
/// that does not look right.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Build {
    apk: String,
    /// The SHA-256 of that file, in hex: which build it is.
    pub sha256: String,
    /// Which version, as Android counts it; None when Android did not say.
    version: Option<u64>,
    /// It has Android's WRITE_SECURE_SETTINGS, without which it can't start its part by itself
    /// after a restart of the phone (adb.rs, let_launcher_run_alone).
    pub may_set: bool,
    /// The Linux inside it by its own name, "void" or "ubuntu". Only a debuggable build of the
    /// app lets that be seen, and the ones people have are none.
    pub linux: Option<String>,
}

/// Asks Android where the launcher is, which version and with which right, the
/// file itself which build, and the Linux inside for its name: a launcher from
/// before the texts cannot be asked for that, and would be updated for nothing
/// where another Linux than ours is in it.
pub(super) fn question() -> String {
    format!(
        "p=$(pm path {LAUNCHER_PACKAGE} | grep '/base[.]apk$' | head -n 1); echo \"$p\"; \
         sha256sum \"${{p#package:}}\"; dumpsys package {LAUNCHER_PACKAGE} | grep -E 'versionCode=|WRITE_SECURE_SETTINGS: granted='; \
         run-as {LAUNCHER_PACKAGE} cat files/linux/rootfs/etc/os-release 2>/dev/null | grep '^ID='; true"
    )
}

/// What [`question`] printed. None when the launcher is not on the phone.
pub(super) fn read(printed: &str) -> Option<Build> {
    let mut lines = printed.lines().map(str::trim);
    let apk = lines.next()?.strip_prefix("package:").filter(|apk| is_a_place_of_ours(apk))?;
    let sha256 = lines.next()?.strip_suffix(apk)?.trim_end();
    if sha256.len() != 64 || !sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let rest: Vec<&str> = lines.collect();
    let after = |what: &str| rest.iter().find_map(|l| l.strip_prefix(what));
    let version = after("versionCode=").and_then(|v| v.split(' ').next()?.parse().ok());
    let linux = after("ID=").map(|l| l.trim_matches('"')).filter(|l| {
        (1..=32).contains(&l.len()) && l.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    });
    let may_set = rest.iter().any(|l| l.contains("WRITE_SECURE_SETTINGS: granted=true"));
    Some(Build { apk: apk.to_string(), sha256: sha256.to_string(), version, may_set, linux: linux.map(String::from) })
}

/// Where Android keeps an app of our name: `/data/app/<name>-<letters>/base.apk`,
/// since Android 11 in one more folder of such letters, and with an SD card that
/// belongs to the phone's own storage under `/mnt/expand/<its id>` instead of `/data`.
fn is_a_place_of_ours(apk: &str) -> bool {
    let plain = |s: &str| !s.is_empty() && s.len() < 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=".contains(&b));
    let ours = |folder: &str| folder.strip_prefix(LAUNCHER_PACKAGE).and_then(|rest| rest.strip_prefix('-')).is_some_and(plain);
    match apk.split('/').collect::<Vec<_>>()[..] {
        ["", "data", "app", folder, "base.apk"] => ours(folder),
        ["", "data", "app", outer, folder, "base.apk"] => outer.strip_prefix("~~").is_some_and(plain) && ours(folder),
        ["", "mnt", "expand", card, "app", folder, "base.apk"] => plain(card) && ours(folder),
        ["", "mnt", "expand", card, "app", outer, folder, "base.apk"] => plain(card) && outer.strip_prefix("~~").is_some_and(plain) && ours(folder),
        _ => false,
    }
}

/// This app's version, counted the way the launcher counts its own
/// (versionCode in its build.gradle.kts), for the two carry the same.
fn count(version: &str) -> u64 {
    let digits = |n: &str| n.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    version.split('.').map(digits).fold(0, |all, n: u64| all * 100 + n)
}

impl Build {
    /// `brings`, the build beside this app, is a newer version. Another build of the same one is no update.
    pub fn is_outdated(&self, brings: Option<&str>) -> bool {
        brings.is_some_and(|b| b != self.sha256) && self.version.is_some_and(|v| v < count(env!("CARGO_PKG_VERSION")))
    }

    /// It is from a newer version than this app: another computer has put it there,
    /// or its owner has. The older one does not go over it.
    pub fn is_newer(&self) -> bool {
        self.version.is_some_and(|v| v > count(env!("CARGO_PKG_VERSION")))
    }

    /// The line that starts the part, for the phone's shell. It waits until the
    /// part leads a session of its own, or the end of this shell would be its
    /// end too: 3 s at most, and the first look as a rule
    /// (PhoneHelperLink.DETACH_WAIT in the launcher, where that was measured).
    pub fn start(&self) -> String {
        format!(
            "CLASSPATH={} setsid nohup app_process / {PART} {LAUNCHER_PACKAGE} --register >/dev/null 2>&1 </dev/null & \
             p=$!; i=0; while [ $i -lt 150 ]; do s=$(cat /proc/$p/stat 2>/dev/null) || break; s=${{s##*) }}; set -- $s; \
             [ \"$1\" = Z ] && break; [ \"$4\" = \"$p\" ] && break; sleep 0.02; i=$((i+1)); done; echo started",
            self.apk
        )
    }
}

#[cfg(test)]
pub(super) const A_PLACE: &str = "/data/app/~~8Jx_w-Q==/com.ccrstech.openandroiddex.launcher-Zp3-xA==/base.apk";

/// What a phone with this build of the launcher prints, for the tests.
#[cfg(test)]
pub(super) fn printed(sha256: &str, version: u64) -> String {
    format!("package:{A_PLACE}\r\n{sha256}  {A_PLACE}\r\n    versionCode={version} minSdk=26 targetSdk=36\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "6de50e8d7f39bf193d07a1c0056c3fd668456cef43cf2a7be1990f0e2d3c4b5a";

    #[test]
    fn a_build_is_read_and_started_by_our_own_words() {
        let b = read(&printed(HASH, 340)).unwrap();
        assert_eq!((b.sha256.as_str(), b.version, b.may_set), (HASH, Some(340), false));
        let granted = |yes: bool| format!("{}      android.permission.WRITE_SECURE_SETTINGS: granted={yes}\r\n", printed(HASH, 340));
        assert!(read(&granted(true)).unwrap().may_set && !read(&granted(false)).unwrap().may_set);
        // To the letter what the launcher itself runs (PhoneHelperLink.selfStartCommand), but for the grant in front of it.
        assert_eq!(
            b.start(),
            "CLASSPATH=/data/app/~~8Jx_w-Q==/com.ccrstech.openandroiddex.launcher-Zp3-xA==/base.apk setsid nohup app_process / \
             com.ccrstech.openandroiddex.launcher.PhoneHelper com.ccrstech.openandroiddex.launcher --register >/dev/null 2>&1 </dev/null & \
             p=$!; i=0; while [ $i -lt 150 ]; do s=$(cat /proc/$p/stat 2>/dev/null) || break; s=${s##*) }; set -- $s; \
             [ \"$1\" = Z ] && break; [ \"$4\" = \"$p\" ] && break; sleep 0.02; i=$((i+1)); done; echo started"
        );
    }

    #[test]
    fn a_phone_without_our_app_has_no_build() {
        // What the question prints then.
        assert_eq!(read("\r\nsha256sum: : No such file or directory\r\n"), None);
        assert_eq!(read(""), None);
        assert_eq!(read(&format!("package:{A_PLACE}\nsha256sum: {A_PLACE}: Permission denied\n")), None);
        // No version is no reason: which build it is says the hash.
        assert_eq!(read(&format!("package:{A_PLACE}\n{HASH}  {A_PLACE}\n")).map(|b| b.version), Some(None));
        // The Linux inside, where the phone lets it be seen, and nothing that is no name of one.
        let inside = |id: &str| read(&format!("{}{id}\n", printed(HASH, 340))).unwrap().linux;
        assert_eq!((inside("ID=ubuntu").as_deref(), inside("ID=\"void\"").as_deref()), (Some("ubuntu"), Some("void")));
        assert_eq!((inside(""), inside("ID="), inside("ID=$(reboot)")), (None, None, None));
        // The hash of another file is not this one's.
        assert_eq!(read(&format!("package:{A_PLACE}\n{HASH}  /data/app/x/base.apk\n")), None);
        assert_eq!(read(&printed(&HASH.to_uppercase(), 340)), None);
    }

    #[test]
    fn an_update_is_offered_over_an_older_version_only() {
        assert_eq!((count("0.3.40"), count("1.12.3"), count("0.3.40-beta")), (340, 11203, 340));
        let ours = count(env!("CARGO_PKG_VERSION"));
        let outdated = |version, brings| read(&printed(HASH, version)).unwrap().is_outdated(brings);
        let other = "b".repeat(64);
        assert!(outdated(ours - 1, Some(&other)));
        // The same version, built on another computer: nobody would gain anything.
        assert!(!outdated(ours, Some(&other)));
        assert!(!outdated(ours + 1, Some(&other)));
        assert!(!outdated(ours - 1, Some(HASH)));
        assert!(!outdated(ours - 1, None), "this copy of the app brings none");
        let nameless = read(&format!("package:{A_PLACE}\n{HASH}  {A_PLACE}\n")).unwrap();
        assert!(!nameless.is_outdated(Some(&other)));
        // And which one is newer than this app.
        let newer = |version| read(&printed(HASH, version)).unwrap().is_newer();
        assert_eq!((newer(ours - 1), newer(ours), newer(ours + 1), nameless.is_newer()), (false, false, true, false));
    }

    #[test]
    fn only_a_place_of_ours_gets_into_a_line() {
        for right in [
            A_PLACE,
            "/data/app/com.ccrstech.openandroiddex.launcher-1/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-Yk3_a-Q==/base.apk",
            "/mnt/expand/57f8f4bc-abf4-655f-bf67-946fc0f9f25b/app/~~a==/com.ccrstech.openandroiddex.launcher-b==/base.apk",
        ] {
            assert!(is_a_place_of_ours(right), "{right}");
        }
        for wrong in [
            "",
            "/base.apk",
            "/data/app/base.apk",
            "/data/local/tmp/base.apk",
            "/data/app/com.example.app-1/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher.evil-1/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1/../../local/tmp/base.apk",
            "/data/app/../local/tmp/com.ccrstech.openandroiddex.launcher-1/base.apk",
            "/data/app/~~/com.ccrstech.openandroiddex.launcher-1/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1/base.apk ; reboot",
            "/data/app/com.ccrstech.openandroiddex.launcher-$(reboot)/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-`reboot`/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1;reboot;/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1' 'x/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1\"/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-1\u{7}/base.apk",
            "/data/app/com.ccrstech.openandroiddex.launcher-\u{e9}/base.apk",
            "/sdcard/data/app/com.ccrstech.openandroiddex.launcher-1/base.apk",
        ] {
            assert!(!is_a_place_of_ours(wrong), "{wrong}");
            assert_eq!(read(&format!("package:{wrong}\n{HASH}  {wrong}\n")), None, "{wrong}");
        }
        assert!(!is_a_place_of_ours(&format!("/data/app/com.ccrstech.openandroiddex.launcher-{}/base.apk", "a".repeat(5000))));
    }
}
