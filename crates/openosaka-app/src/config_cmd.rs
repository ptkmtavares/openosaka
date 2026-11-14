//! `openosaka config show|get|set|reset|explain|path|edit`: the settings file as the user sees it. Every key, its
//! values, default and documentation come from the registry (`openosaka_config::keys`); this module only formats them and
//! drives the writer (`Settings::update`, `Settings::reset_all`).
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process,
};

use openosaka_config::{
    Change, Settings,
    cli::SettingsArgs,
    keys::{self, Key},
};
use serde_json::{Value as Json, json};

use crate::{
    AppError,
    cli::{ConfigCommand, ResetArgs},
    simulate,
};

/// Printed for a key without a value.
const UNSET: &str = "unset";

/// Runs one `config` subcommand.
pub(crate) fn run(args: &SettingsArgs, command: ConfigCommand) -> Result<(), AppError> {
    match command {
        ConfigCommand::Show { all, json } => show(args, all, json),
        ConfigCommand::Get { key } => get(args, &key),
        ConfigCommand::Set { key, value } => set(args, &key, &value),
        ConfigCommand::Reset(reset_args) => reset(args, &reset_args),
        ConfigCommand::Explain { key } => explain(key.as_deref()),
        ConfigCommand::Path => path(args),
        ConfigCommand::Edit => edit(args),
    }
}

/// Where a setting's current value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// `--set` (or `--content` for `paths.content`) on this command line.
    Set,
    /// An uncommented line of the settings file.
    File,
    /// Nothing sets it: the built-in default.
    Default,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::File => "file",
            Self::Default => "default",
        }
    }
}

/// The key `name`, or the error that lists the keys of its section.
fn key_named(name: &str) -> Result<&'static Key, AppError> {
    Ok(keys::key(name).ok_or_else(|| keys::unknown_key(name))?)
}

/// The text of a value as the settings file would hold it, or `unset`.
fn literal(value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(|| UNSET.to_owned(), |value| value.to_string())
}

/// The first sentence of a key's documentation.
fn first_sentence(doc: &str) -> &str {
    doc.find(". ").map_or(doc, |end| &doc[..=end])
}

/// Whether this build has the Cargo feature a key needs (always true for a key without one).
fn built(key: &Key, features: &[String]) -> bool {
    key.feature.is_none_or(|feature| features.iter().any(|built| built == feature))
}

/// The settings file of this command line: `--config`, else the default location.
fn settings_path(args: &SettingsArgs) -> Result<PathBuf, AppError> {
    Ok(args
        .config
        .clone()
        .or_else(|| openosaka_config::default_path(|key| std::env::var_os(key), cfg!(windows)))
        .ok_or("no default settings location (XDG_CONFIG_HOME/HOME, APPDATA); pass --config FILE")?)
}

/// The settings a write starts from (the file is created with the documented defaults when it is missing) and the
/// directories the settings file may not live in.
fn writable(args: &SettingsArgs) -> Result<(Settings, Vec<PathBuf>), AppError> {
    let settings = args.load()?;
    let protected = simulate::settings_protected(&settings.content_path(), &settings);
    Ok((settings, protected))
}

/// Where `source` came from for `key`.
fn source_of(key: &Key, args: &SettingsArgs, defined: &BTreeSet<String>) -> Source {
    let from_command_line =
        args.set.iter().any(|(name, _)| name == key.name) || (key.name == "paths.content" && args.content.is_some());
    if from_command_line {
        Source::Set
    } else if defined.contains(key.name) {
        Source::File
    } else {
        Source::Default
    }
}

/// `config show`: the settings that differ from the defaults (all of them with `--all`; the JSON always lists all).
fn show(args: &SettingsArgs, all: bool, json: bool) -> Result<(), AppError> {
    let settings = args.load_existing()?;
    let defined = match &settings.source {
        Some(path) => openosaka_config::defined_keys(&std::fs::read_to_string(path)?)
            .map_err(|message| format!("settings file {}: {message}", path.display()))?,
        None => BTreeSet::new(),
    };
    let build = crate::build_info();
    let file = settings.source.as_ref().map(|path| path.display().to_string());
    if json {
        let entries: Vec<Json> = keys::keys()
            .iter()
            .map(|key| {
                json!({
                    "key": key.name,
                    "value": key.get(&settings).and_then(|value| serde_json::to_value(&value).ok()),
                    "default": key.default_value().and_then(|value| serde_json::to_value(&value).ok()),
                    "source": source_of(key, args, &defined).name(),
                    "doc": key.doc,
                    "values": key.values,
                    "feature": key.feature,
                    "built": built(key, &build.features),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&json!({ "file": file, "keys": entries }))?);
        return Ok(());
    }
    println!("Settings file: {}", file.as_deref().unwrap_or("none (defaults)"));
    let mut shown = 0;
    let mut section = "";
    for key in keys::keys() {
        let source = source_of(key, args, &defined);
        if source == Source::Default && !all {
            continue;
        }
        if key.section() != section {
            section = key.section();
            println!("[{section}]");
        }
        let compiled_out = if built(key, &build.features) { "" } else { "   (compiled out in this build)" };
        println!(
            "  {} = {}   ({}){compiled_out}   {}",
            key.short_name(),
            literal(key.get(&settings)),
            source.name(),
            first_sentence(key.doc)
        );
        shown += 1;
    }
    if shown == 0 {
        println!("Every setting has its default value (`config show --all` lists them).");
    }
    Ok(())
}

/// `config get KEY`: the value as the settings file holds it, or `unset`.
fn get(args: &SettingsArgs, name: &str) -> Result<(), AppError> {
    let key = key_named(name)?;
    let settings = args.load_existing()?;
    println!("{}", literal(key.get(&settings)));
    Ok(())
}

/// `config set KEY VALUE`.
fn set(args: &SettingsArgs, name: &str, value: &str) -> Result<(), AppError> {
    let key = key_named(name)?;
    let parsed = key.parse_cli(value)?;
    let (settings, protected) = writable(args)?;
    let updated = settings.update(&[Change::Set(name, value)], &protected)?;
    println!(
        "{name} = {parsed} written to {}; it takes effect at the next start",
        written_path(&updated, args)?.display()
    );
    Ok(())
}

/// The file a write went to.
fn written_path(updated: &Settings, args: &SettingsArgs) -> Result<PathBuf, AppError> {
    match &updated.source {
        Some(path) => Ok(path.clone()),
        None => settings_path(args),
    }
}

/// `config reset KEY` and `config reset --all`.
fn reset(args: &SettingsArgs, reset: &ResetArgs) -> Result<(), AppError> {
    if reset.all {
        return reset_all(args, reset.yes);
    }
    let name = reset.key.as_deref().ok_or("config reset needs a key or --all")?;
    let key = key_named(name)?;
    let (settings, protected) = writable(args)?;
    let updated = settings.update(&[Change::Reset(name)], &protected)?;
    let default = if key.default.is_empty() { UNSET } else { key.default };
    println!("{name} is back to its default ({default}) in {}", written_path(&updated, args)?.display());
    Ok(())
}

/// `config reset --all`: the file is replaced by the documented defaults, even when it no longer parses.
fn reset_all(args: &SettingsArgs, yes: bool) -> Result<(), AppError> {
    let path = settings_path(args)?;
    if !yes {
        if !(io::stdin().is_terminal() && io::stderr().is_terminal()) {
            return Err(format!(
                "config reset --all replaces {} with the documented defaults; pass --yes to confirm",
                path.display()
            )
            .into());
        }
        eprint!("Replace {} with the documented defaults? [y/N] ", path.display());
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Nothing changed.");
            return Ok(());
        }
    }
    // A file that does not parse cannot be loaded; the writer only needs its path.
    let settings = args.load().unwrap_or_else(|_| Settings {
        source: Some(path.clone()),
        content: args.content.clone(),
        ..Settings::default()
    });
    let protected = simulate::settings_protected(&settings.content_path(), &settings);
    settings.reset_all(&protected)?;
    println!("{} now holds the documented defaults", path.display());
    Ok(())
}

/// `config explain [KEY]`.
fn explain(name: Option<&str>) -> Result<(), AppError> {
    let features = crate::build_info().features;
    match name {
        Some(name) => {
            let key = key_named(name)?;
            println!("{}", key.name);
            println!("  values:  {}", key.values);
            println!("  default: {}", if key.default.is_empty() { UNSET } else { key.default });
            if let Some(feature) = key.feature {
                let note = if built(key, &features) { "" } else { " (compiled out in this build)" };
                println!("  needs:   the `{feature}` feature{note}");
            }
            println!("\n{}", key.doc);
        }
        None => {
            let mut section = "";
            for key in keys::keys() {
                if key.section() != section {
                    if !section.is_empty() {
                        println!();
                    }
                    section = key.section();
                    println!("[{section}]");
                }
                let default = if key.default.is_empty() { UNSET } else { key.default };
                let note = if built(key, &features) { "" } else { "   (compiled out in this build)" };
                println!("  {}   {}   (default {default}){note}", key.name, key.values);
                println!("      {}", first_sentence(key.doc));
            }
            println!("\n`openosaka config explain KEY` gives the full description of one setting.");
        }
    }
    Ok(())
}

/// `config path`.
fn path(args: &SettingsArgs) -> Result<(), AppError> {
    println!("{}", settings_path(args)?.display());
    Ok(())
}

/// `config edit`: the editor of `$VISUAL`, else `$EDITOR`, on the settings file; the result is checked afterwards.
fn edit(args: &SettingsArgs) -> Result<(), AppError> {
    let path = settings_path(args)?;
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
        .ok_or_else(|| format!("no editor: set VISUAL or EDITOR, or edit {}", path.display()))?;
    if !path.exists() {
        args.load()?; // creates the documented default file
    }
    // The variable may hold a command with arguments (`code -w`).
    let editor = editor.to_string_lossy().into_owned();
    let mut words = editor.split_whitespace().map(OsString::from);
    let program = words.next().ok_or("the editor command is empty")?;
    let status = process::Command::new(&program)
        .args(words)
        .arg(&path)
        .status()
        .map_err(|error| format!("starting the editor {}: {error}", program.to_string_lossy()))?;
    if !status.success() {
        return Err(format!("the editor {} ended with {status}", program.to_string_lossy()).into());
    }
    Settings::load(Some(&path))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_sentence_ends_at_the_first_period_followed_by_a_space() {
        assert_eq!(first_sentence("One. Two."), "One.");
        assert_eq!(first_sentence("No period"), "No period");
        assert_eq!(first_sentence("Ends here."), "Ends here.");
    }

    #[test]
    fn a_key_without_a_feature_is_always_built() {
        let backend = keys::key("display.backend").expect("display.backend exists");
        assert!(built(backend, &[]));
        let smooth = keys::key("modern.smooth_transitions").expect("modern.smooth_transitions exists");
        assert!(!built(smooth, &[]));
        assert!(built(smooth, &["modern-visuals".to_owned()]));
    }

    #[test]
    fn a_set_on_the_command_line_wins_the_source() {
        let key = keys::key("display.vsync").expect("display.vsync exists");
        let args = SettingsArgs { set: vec![("display.vsync".into(), "off".into())], ..SettingsArgs::default() };
        let defined = BTreeSet::from(["display.vsync".to_owned()]);
        assert_eq!(source_of(key, &args, &defined), Source::Set);
        assert_eq!(source_of(key, &SettingsArgs::default(), &defined), Source::File);
        assert_eq!(source_of(key, &SettingsArgs::default(), &BTreeSet::new()), Source::Default);
    }
}
