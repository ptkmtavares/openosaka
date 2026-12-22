//! The options the mods offer the player, which the menu shows and the rules read with `option`.

use super::TableDefs;
use crate::read::{flag, only_fields, required_strings, required_text};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// The longest `label` of an option, and the longest of its words, in characters.
const MAX_LABEL: usize = 64;
const MAX_WORD: usize = 32;
/// The most words an option offers: what a row of the menu holds.
const MAX_WORDS: usize = 8;

/// An option of a mod: a choice among a few words, or a toggle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionDef {
    /// `<mod>:<slug>`.
    pub name: String,
    /// What the menu calls it.
    pub label: String,
    /// The words offered; a toggle's are `off` and `on`.
    pub words: Vec<String>,
    /// The index of the word in effect until the player chooses another.
    pub default: usize,
    /// Whether it is on or off, which the rules read as a boolean.
    pub toggle: bool,
}

impl OptionDef {
    /// The index of the word in effect when the player chose `chosen`: the default when nothing was chosen, or when the
    /// mod no longer offers that word.
    pub fn index_of(&self, chosen: Option<&str>) -> usize {
        chosen.and_then(|chosen| self.words.iter().position(|word| word == chosen)).unwrap_or(self.default)
    }
}

pub(super) fn declare_option(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("option"), what)?;
    let line = |text: &str, max: usize| {
        !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
    };
    let label = required_text(prototype, "label", what)?;
    if !line(&label, MAX_LABEL) {
        return Err(ScriptError::invalid(format!(
            "{what}: `label` is 1 to {MAX_LABEL} characters on one line, not all spaces"
        )));
    }
    let toggle = !prototype.contains_key("values").map_err(|error| ScriptError::lua(what, error))?;
    let (words, default) = if toggle {
        let on = flag(prototype, "default", what)?
            .ok_or_else(|| ScriptError::invalid(format!("{what}: `default` is missing")))?;
        (vec!["off".to_owned(), "on".to_owned()], usize::from(on))
    } else {
        let words = required_strings(prototype, "values", what)?;
        let distinct = words.iter().enumerate().all(|(index, word)| !words[..index].contains(word));
        if !(2..=MAX_WORDS).contains(&words.len()) || !distinct || !words.iter().all(|word| line(word, MAX_WORD)) {
            return Err(ScriptError::invalid(format!(
                "{what}: `values` is 2 to {MAX_WORDS} different words of 1 to {MAX_WORD} characters"
            )));
        }
        let chosen = required_text(prototype, "default", what)?;
        let default = words.iter().position(|word| *word == chosen).ok_or_else(|| {
            ScriptError::invalid(format!("{what}: `default` is `{chosen}`, which is not one of its `values`"))
        })?;
        (words, default)
    };
    defs.options.push(OptionDef { name: name.to_owned(), label, words, default, toggle });
    Ok(())
}
