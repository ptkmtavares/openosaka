//! Source cue table (CONFIRMED; 24 rows at VA 0x4e5bf0): cue key -> sound00 member.
//! It names content (sound members), so both the importer and the playback engine read it from here.

/// Member of sound01 played by the source `PlayMusic`.
pub const MUSIC_MEMBER: &str = "ED_MIX_MASTER";

/// Source cue keys with the sound member each plays, in source order.
pub const CUES: [(&str, &str); 24] = [
    ("tvJingle", "AZU_005"),
    ("tvRegi", "REGISTER"),
    ("chime", "CHIME000"),
    ("lightSaber", "S_001"),
    ("teleporterIn", "ESP_001"),
    ("teleporterOut", "ESP_000"),
    ("conga0", "CONGA1"),
    ("conga1", "CONGA3B"),
    ("conga2", "CONGA4"),
    ("conga3", "CONGA2"),
    ("otama", "OTAMA"),
    ("bodyBlade", "HELI2"),
    ("doorOut", "LF001_EL"),
    ("doorIn", "LF010_EL"),
    ("chair0", "KO"),
    ("chair1", "GA"),
    ("furo0", "ZABAR"),
    ("furo1", "PITYA_1"),
    ("furo2", "PITYA_2"),
    ("furo3", "HANAUTA_1"),
    ("kettei", "KETTEI"),
    ("cancel", "CANSEL"),
    ("open", "OPEN"),
    ("tvBroken", "BAKUHATU"),
];

/// Member for a source cue key; `None` for an unknown key (source `PlayCue` misses silently with 0).
pub fn cue_member(key: &str) -> Option<&'static str> {
    CUES.iter().find(|(k, _)| *k == key).map(|&(_, member)| member)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_source_keys_and_rejects_unknown() {
        assert_eq!(cue_member("tvJingle"), Some("AZU_005"));
        assert_eq!(cue_member("conga1"), Some("CONGA3B"));
        assert_eq!(cue_member("conga3"), Some("CONGA2"));
        assert_eq!(cue_member("doorOut"), Some("LF001_EL"));
        assert_eq!(cue_member("cancel"), Some("CANSEL"));
        assert_eq!(cue_member("tvBroken"), Some("BAKUHATU"));
        assert_eq!(cue_member("TVJINGLE"), None);
        assert_eq!(cue_member(""), None);
    }

    #[test]
    fn keys_are_unique() {
        for (i, (key, _)) in CUES.iter().enumerate() {
            assert!(CUES[..i].iter().all(|(k, _)| k != key), "duplicate key {key}");
        }
    }
}
