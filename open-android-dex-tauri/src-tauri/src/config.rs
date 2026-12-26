//! The stream's settings on disk (`stream-config.json`, scrcpy.rs, "Stream
//! configuration"): one flat map of words, in the settings folder.
//!
//! In a file of its own because two programs keep it: this app, and the small
//! one that shows a phone's own screen (apps/screen), whose sound menu is the
//! same setting. Each reads it when it needs it, so what one writes the other
//! has at its next look; and it is always written whole, under another name
//! first, so neither ever reads half of it.

use std::collections::HashMap;
use std::path::Path;

const FILE: &str = "stream-config.json";

pub fn load(dir: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(dir.join(FILE)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(dir: &Path, map: &HashMap<String, String>) {
    let _ = std::fs::create_dir_all(dir);
    let Ok(json) = serde_json::to_string(map) else { return };
    let new = dir.join(format!("{FILE}.{}", std::process::id()));
    let kept = std::fs::write(&new, json).and_then(|()| std::fs::rename(&new, dir.join(FILE)));
    if let Err(e) = kept {
        log::warn!("the stream's settings were not kept: {e}");
        let _ = std::fs::remove_file(&new);
    }
}

/// "Where sound plays", as (forward, duplicate).
///
/// Three states behind two booleans: (true, false) moves the sound to this
/// computer (scrcpy's default source DIVERTS — the handset goes silent),
/// (true, true) plays it on both, (false, _) leaves the phone alone. Defaults
/// to "both", a deliberate reversal of scrcpy's own behaviour and the
/// commonest answer to "there is no sound" — MUST match DEF_AUDIO /
/// DEF_AUDIO_DUP in the launcher's DexPrefs.
pub fn sound(map: &HashMap<String, String>) -> (bool, bool) {
    let on = |key: &str| map.get(key).map(|v| v != "off").unwrap_or(true);
    (on("audio"), on("audiodup"))
}

/// The same setting, chosen in a window: stored as the launcher's cfg rows store it.
pub fn set_sound(dir: &Path, forward: bool, duplicate: bool) {
    let mut map = load(dir);
    if sound(&map) == (forward, duplicate) && map.contains_key("audio") && map.contains_key("audiodup") {
        return;
    }
    for (key, on) in [("audio", forward), ("audiodup", duplicate)] {
        map.insert(key.into(), if on { "on" } else { "off" }.into());
    }
    save(dir, &map);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_programs_read_what_either_wrote() {
        let dir = std::env::temp_dir().join(format!("oadx-config-{}", std::process::id()));
        assert_eq!(sound(&load(&dir)), (true, true), "both, before anything is chosen");
        save(&dir, &HashMap::from([("hz".to_string(), "120".to_string())]));
        set_sound(&dir, true, false);
        let map = load(&dir);
        assert_eq!(sound(&map), (true, false));
        assert_eq!(map.get("hz").map(String::as_str), Some("120"), "and nothing else is touched");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [FILE], "no half-written one is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
