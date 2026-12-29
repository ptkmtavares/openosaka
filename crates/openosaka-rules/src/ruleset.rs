//! The rules of one session as a value.
//!
//! A [`Ruleset`] holds what the data stage declared for a session: the plain tables every crate reads, and the means to
//! load the VM of the rules that carry Luau functions. It is built once and shared by reference; the rows the simulation
//! and the scene derive from it borrow it, and no crate reads the rules of a session from a global. [`Ruleset::builtin`] is
//! the built-in value, declared once per process and shared by reference. [`Ruleset::with_mods`] runs the files of the mods after the built-in
//! ones, so a session with mods owns its own ruleset.

use crate::declared::Rules;
use crate::event::EventSelector;
use crate::literals::fact_keys;
use crate::stage::{SourceFile, Touch};
use crate::tables::{self, TableDefs};
use crate::vm::ScriptError;
use openosaka_content::ModRules;
use std::fmt;
use std::sync::LazyLock;

/// The files of the built-in rules, in the order the data stage runs them: the rules that carry Luau functions, then the
/// plain tables. Each reader takes the prototypes of its own types from the one store they all declare in.
pub(crate) const BUILTIN_FILES: [(&str, &str); 14] = [
    ("gates.luau", include_str!("../rules/gates.luau")),
    ("choices.luau", include_str!("../rules/choices.luau")),
    ("scripts_original.luau", include_str!("../rules/scripts_original.luau")),
    ("scripts_openosaka.luau", include_str!("../rules/scripts_openosaka.luau")),
    ("commands.luau", include_str!("../rules/commands.luau")),
    ("items.luau", include_str!("../rules/items.luau")),
    ("registry.luau", include_str!("../rules/registry.luau")),
    ("clothing.luau", include_str!("../rules/clothing.luau")),
    ("sound.luau", include_str!("../rules/sound.luau")),
    ("shop.luau", include_str!("../rules/shop.luau")),
    ("ending.luau", include_str!("../rules/ending.luau")),
    ("catalog.luau", include_str!("../rules/catalog.luau")),
    ("world.luau", include_str!("../rules/world.luau")),
    ("overlay.luau", include_str!("../rules/overlay.luau")),
];

/// How many of the [`BUILTIN_FILES`] declare the rules that carry Luau functions (gates, choices, scripts and commands).
pub(crate) const FUNCTION_FILES: usize = 5;

/// The rules of a session: the plain tables, and the files of the rules that carry Luau functions.
#[derive(Debug)]
pub struct Ruleset {
    tables: TableDefs,
    mods: Vec<ModRules>,
    touches: Vec<Touch>,
    /// The name and event of each reaction, whose decorations and scene nodes the content must hold.
    pub(crate) reaction_events: Vec<(String, EventSelector)>,
    /// The name and sound of each ambience, which the sound must exist for and the build of a mod counts as used.
    pub(crate) loop_sounds: Vec<(String, String)>,
}

/// Why the rules with the mods' files do not load.
#[derive(Debug)]
pub enum ModRulesError {
    /// The first mod, in load order, with which the rules no longer load, given the mods before it.
    Mod {
        /// The mod.
        id: String,
        /// What went wrong.
        error: ScriptError,
    },
    /// The rules do not load and no single mod is to blame.
    Rules(ScriptError),
}

impl ModRulesError {
    /// The mod to blame, if there is one.
    pub fn mod_id(&self) -> Option<&str> {
        match self {
            Self::Mod { id, .. } => Some(id),
            Self::Rules(_) => None,
        }
    }

    /// What went wrong.
    pub fn script_error(&self) -> &ScriptError {
        match self {
            Self::Mod { error, .. } | Self::Rules(error) => error,
        }
    }
}

impl fmt::Display for ModRulesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mod { id, error } => write!(f, "the rules of mod `{id}` do not load: {error}"),
            Self::Rules(error) => write!(f, "the rules do not load: {error}"),
        }
    }
}

impl std::error::Error for ModRulesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.script_error())
    }
}

static BUILTIN: LazyLock<Ruleset> = LazyLock::new(builtin);

/// The files of the built-in rules, then those of `mods`, as the data stage runs them.
fn sources(mods: &[ModRules]) -> Vec<SourceFile<'_>> {
    let builtin = BUILTIN_FILES.iter().map(|&(name, source)| SourceFile::builtin(name, source));
    let owned = mods.iter().flat_map(|owner| {
        owner.files.iter().map(move |file| SourceFile { owner: Some(owner), name: &file.name, source: &file.source })
    });
    builtin.chain(owned).collect()
}

/// The ruleset [`assemble`] gives for no mod, at a fraction of its cost: the tables read nothing the files of
/// functions declare, those files declare no reaction, ambience or marker script, and the world that loads the rules
/// checks them. A test holds the two equal.
#[expect(clippy::expect_used, reason = "the embedded files are checked by every run that reads them")]
fn builtin() -> Ruleset {
    let (tables, touches) = tables::load_files(&sources(&[])[FUNCTION_FILES..]).expect("the built-in tables load");
    tables.check_complete().expect("the built-in tables are complete");
    Ruleset { tables, mods: Vec::new(), touches, reaction_events: Vec::new(), loop_sounds: Vec::new() }
}

/// The ruleset the built-in files and the files of `mods` declare, in that order, checked as a whole: the tables, and
/// the rules that carry functions, which come with it.
fn assemble(mods: &[ModRules]) -> Result<(Ruleset, Rules), ScriptError> {
    let (tables, touches) = tables::load_files(&sources(mods))?;
    tables.check_complete()?;
    let mut ruleset =
        Ruleset { tables, mods: mods.to_vec(), touches, reaction_events: Vec::new(), loop_sounds: Vec::new() };
    // A mod that breaks the functions' references is refused before a world runs them.
    let rules = ruleset.rules()?;
    rules.check_gates_read_by_the_game()?;
    rules.check_choices_are_read(&ruleset.touches)?;
    rules.check_removed_actions(&ruleset.tables, &ruleset.touches)?;
    for reaction in rules.reactions() {
        let invalid = |what: String| ScriptError::invalid(format!("reaction `{}` names {what}", reaction.name));
        if rules.script_key(&reaction.script).is_none() {
            return Err(invalid(format!("an unavailable script `{}`", reaction.script)));
        }
        if let Some((kind, name)) = ruleset.tables.unavailable_reference(&reaction.selector) {
            return Err(invalid(format!("an unavailable {kind} `{name}`")));
        }
    }
    ruleset.loop_sounds =
        rules.ambiences().iter().map(|ambience| (ambience.name.clone(), ambience.sound.clone())).collect();
    ruleset.reaction_events =
        rules.reactions().iter().map(|reaction| (reaction.name.clone(), reaction.selector.clone())).collect();
    for binding in &ruleset.tables.marker_scripts {
        if rules.script_key(&binding.script).is_none() {
            return Err(ScriptError::invalid(format!(
                "marker_script `{}` names an unavailable script `{}`",
                binding.name, binding.script
            )));
        }
    }
    Ok((ruleset, rules))
}

/// Fails on a key a mod's file writes in a call on the facts that names nothing, with the mod of the file. It is checked
/// against the rules of every mod, so it runs once they all load.
fn check_fact_keys(rules: &Rules, mods: &[ModRules]) -> Result<(), ModRulesError> {
    for owner in mods {
        for file in &owner.files {
            for call in fact_keys(&file.source) {
                let (known, what) = match call.method {
                    "active" | "worn" => (rules.names_item(call.key), "item"),
                    "count" => (rules.names_counter(call.key), "counter"),
                    "option" => (rules.names_option(call.key), "option"),
                    _ => (rules.names_script(call.key), "script"),
                };
                if !known {
                    let error = ScriptError::invalid(format!(
                        "{}:{}: `f.{}(\"{}\")` names no {what}",
                        file.name, call.line, call.method, call.key
                    ));
                    return Err(ModRulesError::Mod { id: owner.id.clone(), error });
                }
            }
        }
    }
    Ok(())
}

impl Ruleset {
    /// The built-in rules, declared once per process.
    pub fn builtin() -> &'static Self {
        &BUILTIN
    }

    /// The built-in rules followed by the rule files of `mods`, which run in the order given, each seeing what the files
    /// before it declared. When they do not load, the error names the first mod that breaks them given the mods
    /// before it, so a caller can leave that mod out and try again.
    pub fn with_mods(mods: &[ModRules]) -> Result<Self, ModRulesError> {
        let error = match assemble(mods) {
            Ok((ruleset, rules)) => return check_fact_keys(&rules, mods).map(|()| ruleset),
            Err(error) => error,
        };
        for (at, rules) in mods.iter().enumerate() {
            if let Err(error) = assemble(&mods[..=at]) {
                return Err(ModRulesError::Mod { id: rules.id.clone(), error });
            }
        }
        Err(ModRulesError::Rules(error))
    }

    /// The plain tables: items, wardrobe, registered actions, sound cues, shop and ending tuning, catalogs, lighting.
    pub fn tables(&self) -> &TableDefs {
        &self.tables
    }

    /// The files of the rules, the built-in ones first, as the data stage runs them.
    pub(crate) fn sources(&self) -> Vec<SourceFile<'_>> {
        sources(&self.mods)
    }

    /// What the mods' files did to the store, in the order they ran.
    pub fn touches(&self) -> &[Touch] {
        &self.touches
    }

    /// The scene nodes a reaction or a sound waits for a click on, each once: the reactions' in declaration order, then
    /// the sounds'.
    pub fn poke_nodes(&self) -> Vec<&str> {
        let reactions = self.reaction_events.iter().map(|(_, selector)| selector);
        let sounds = self.tables.audio_events.iter().filter_map(|event| event.selector.as_ref());
        let mut nodes = Vec::new();
        for selector in reactions.chain(sounds) {
            if let EventSelector::Poke { node: Some(node) } = selector
                && !nodes.contains(&node.as_str())
            {
                nodes.push(node.as_str());
            }
        }
        nodes
    }

    /// A VM with the rules that carry Luau functions (gates, choices, replacements, scripts). Each world has its own: a
    /// VM stays on the thread that built it.
    pub fn rules(&self) -> Result<Rules, ScriptError> {
        Rules::load_files(&self.sources())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_ruleset_is_what_assembling_every_file_gives() {
        let (assembled, _) = assemble(&[]).expect("the built-in rules load");
        let builtin = Ruleset::builtin();
        assert_eq!(format!("{:?}", builtin.tables), format!("{:?}", assembled.tables));
        assert_eq!(builtin.touches, assembled.touches);
        assert_eq!(builtin.reaction_events, assembled.reaction_events);
        assert_eq!(builtin.loop_sounds, assembled.loop_sounds);
    }
}
