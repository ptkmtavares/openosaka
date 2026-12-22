//! What is in effect for the options of the mods (`option`), which `f.option` and `a.option` read. It is fixed when the
//! world starts: it is no part of the save or of the routine. Not in the original.

use openosaka_rules::tables::OptionDef;
use std::collections::BTreeMap;

/// The word in effect of one option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionValue {
    /// A toggle: on or off.
    Toggle(bool),
    /// One of the words of a choice.
    Word(Box<str>),
}

/// The options the mods declare, each with what is in effect.
#[derive(Debug, Clone, Default)]
pub struct ModOptions(Vec<(Box<str>, OptionValue)>);

impl ModOptions {
    /// The options of no mod.
    pub const NONE: Self = Self(Vec::new());

    /// `declared` with what the player `chosen`, by name; an option with no choice, or with a word its mod no longer
    /// offers, has its default.
    pub fn new(declared: &[OptionDef], chosen: &BTreeMap<String, String>) -> Self {
        let resolve = |option: &OptionDef| {
            let index = option.index_of(chosen.get(&option.name).map(String::as_str));
            if option.toggle {
                OptionValue::Toggle(index == 1)
            } else {
                OptionValue::Word(option.words[index].as_str().into())
            }
        };
        Self(declared.iter().map(|option| (option.name.as_str().into(), resolve(option))).collect())
    }

    /// What is in effect for the option `name`, or `None` when no mod declares it.
    pub fn value(&self, name: &str) -> Option<&OptionValue> {
        self.0.iter().find(|(declared, _)| **declared == *name).map(|(_, value)| value)
    }
}
