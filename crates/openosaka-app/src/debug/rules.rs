//! `debug rules reference|types|dump|diff`: what the rules are, written from the game's own tables, and what the rules of a
//! session are once the mods' rule files have run.
//!
//! `reference` and `types` need no content. `dump` and `diff` open the imported content with its mods the way the game
//! does and resolve the rules the same way, so a mod left out for its rules is left out here too, with the same warning.
use std::error::Error;
use std::io::Write;

use openosaka_config::cli::SettingsArgs;
use openosaka_content::ContentStore;
use openosaka_rules::reference::{luau_definitions, markdown};
use openosaka_rules::{Difference, PrototypeView, Ruleset, diff};
use serde_json::json;

use crate::debug_args::RulesCommand;

/// Runs one `debug rules` subcommand.
pub(crate) fn run(settings: &SettingsArgs, command: RulesCommand) -> Result<(), Box<dyn Error>> {
    match command {
        RulesCommand::Reference => print(&markdown()),
        RulesCommand::Types => print(&luau_definitions()),
        RulesCommand::Dump => with_session(settings, |ruleset| {
            for view in ruleset.prototypes()? {
                let line =
                    json!({ "type": view.kind, "name": view.name, "origin": view.origin, "fields": view.fields });
                print(&format!("{line}\n"))?;
            }
            Ok(())
        }),
        RulesCommand::Diff => with_session(settings, |ruleset| {
            let differences = diff(&Ruleset::builtin().prototypes()?, &ruleset.prototypes()?, ruleset.touches());
            if differences.is_empty() {
                return print("The rules are the built-in rules.\n");
            }
            print(&differences.iter().map(describe).collect::<String>())
        }),
    }
}

/// Writes `text` to stdout; a closed pipe ends the command quietly.
fn print(text: &str) -> Result<(), Box<dyn Error>> {
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        other => Ok(other?),
    }
}

/// Opens the content with its mods, resolves the rules a play would run and hands them to `body`.
fn with_session(
    settings_args: &SettingsArgs,
    body: impl FnOnce(&Ruleset) -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let dir = settings.content_dir()?;
    let mods = settings.mods_dir();
    let opened = ContentStore::open_with_mods(&dir, &mods)
        .map_err(|error| format!("content at {} with the mods in {}: {error}", dir.display(), mods.display()))?;
    let resolution = openosaka_rules::resolve(&opened)?;
    for warning in resolution.content(&opened).warnings() {
        openosaka_runtime::warning!("tools", "{warning}");
    }
    body(resolution.ruleset())
}

/// One difference as the lines `diff` prints.
fn describe(difference: &Difference) -> String {
    let named = |view: &PrototypeView| format!("{} {}", view.kind, view.name);
    match difference {
        Difference::Added(view) => format!("+ {} ({})\n", named(view), view.origin),
        Difference::Removed(view) => format!("- {}\n", named(view)),
        Difference::Changed { kind, name, fields, functions } => {
            let mut text = String::new();
            for (field, before, after) in fields {
                let shown = |value: &Option<String>| value.as_deref().unwrap_or("(none)").to_owned();
                text.push_str(&format!("~ {kind} {name}: {field} {} -> {}\n", shown(before), shown(after)));
            }
            for (field, owner) in functions {
                text.push_str(&format!("~ {kind} {name}: {field} is a function set by mod `{owner}`\n"));
            }
            text
        }
    }
}
