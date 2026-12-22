//! `[mod_options]`: what the player chose for the options the installed mods declare. The keys are not in the registry,
//! since the mods name them: each is `"<mod>:<slug>"`, and its value is one of the option's words (a toggle's are `on`
//! and `off`, which `true` and `false` also say). The rules that declare an option check its value; one they do not
//! declare, such as that of a mod that is off, is kept and not read.

use crate::error::SettingsError;
use std::collections::BTreeMap;
use toml::Value;

/// The table of the settings file.
pub(crate) const SECTION: &str = "mod_options";
/// The longest word an option takes, in characters.
pub(crate) const MAX_WORD: usize = 32;

/// Whether `name` is `<mod>:<slug>`, each part lowercase letters, digits, `-` and `_`.
pub(crate) fn is_name(name: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && part.len() <= 64
            && part.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    };
    name.split_once(':').is_some_and(|(owner, slug)| part(owner) && part(slug))
}

/// Whether `word` can be the value of an option: 1 to [`MAX_WORD`] characters on one line.
pub(crate) fn is_word(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_WORD && !word.chars().any(char::is_control)
}

/// The values of the table `[mod_options]`.
pub(crate) fn read(table: Value) -> Result<BTreeMap<String, String>, SettingsError> {
    let Value::Table(table) = table else {
        return Err(SettingsError::TopLevelKey { key: SECTION.to_owned() });
    };
    let mut chosen = BTreeMap::new();
    for (name, value) in table {
        let word = match value {
            Value::Boolean(on) => Some(if on { "on" } else { "off" }.to_owned()),
            Value::String(word) if is_word(&word) => Some(word),
            _ => None,
        };
        let Some(word) = word.filter(|_| is_name(&name)) else {
            return Err(SettingsError::ModOption { name });
        };
        chosen.insert(name, word);
    }
    Ok(chosen)
}
