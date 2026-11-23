//! `openosaka config show|get|set|reset|preset|explain|path|edit`: the settings file as the user sees it. Every key, its
//! values, default and documentation come from the registry (`openosaka_config::keys`); this module only formats them and
//! drives the writer (`Settings::update`, `Settings::reset_all`, `Preset::write`).
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process,
};

use openosaka_config::{
    Change, Settings,
    cli::SettingsArgs,
    keys::{self, Key},
    presets,
};
use serde_json::{Value as Json, json};

use crate::{
    AppError,
    cli::{ConfigCommand, PresetCommand, ResetArgs},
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
        ConfigCommand::Preset(command) => preset(args, command),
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
    /// `--preset` on this command line.
    Preset,
    /// An uncommented line of the settings file.
    File,
    /// Nothing sets it: the built-in default.
    Default,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Preset => "preset",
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

/// Where `source` came from for `key`; `preset` holds the keys of the preset on this command line.
fn source_of(key: &Key, args: &SettingsArgs, defined: &BTreeSet<String>, preset: &BTreeSet<&str>) -> Source {
    let from_command_line =
        args.set.iter().any(|(name, _)| name == key.name) || (key.name == "paths.content" && args.content.is_some());
    if from_command_line {
        Source::Set
    } else if preset.contains(key.name) {
        Source::Preset
    } else if defined.contains(key.name) {
        Source::File
    } else {
        Source::Default
    }
}

/// `config show`: the settings that differ from the defaults (all of them with `--all`; the JSON always lists all).
fn show(args: &SettingsArgs, all: bool, json: bool) -> Result<(), AppError> {
    let settings = args.load_existing()?;
    let preset_keys: BTreeSet<&str> = match &args.preset {
        Some(name) => presets::load(name, &settings.presets_dir())?.entries().map(|(key, _)| key.name).collect(),
        None => BTreeSet::new(),
    };
    let defined = match &settings.source {
        Some(path) => openosaka_config::defined_keys(&std::fs::read_to_string(path)?)
            .map_err(|message| format!("settings file {}: {message}", path.display()))?,
        None => BTreeSet::new(),
    };
    let file = settings.source.as_ref().map(|path| path.display().to_string());
    if json {
        let entries: Vec<Json> = keys::keys()
            .iter()
            .map(|key| {
                json!({
                    "key": key.name,
                    "value": key.get(&settings).and_then(|value| serde_json::to_value(&value).ok()),
                    "default": key.default_value().and_then(|value| serde_json::to_value(&value).ok()),
                    "source": source_of(key, args, &defined, &preset_keys).name(),
                    "doc": key.doc,
                    "values": key.values,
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
        let source = source_of(key, args, &defined, &preset_keys);
        if source == Source::Default && !all {
            continue;
        }
        if key.section() != section {
            section = key.section();
            println!("[{section}]");
        }
        println!(
            "  {} = {}   ({})   {}",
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

/// `config preset list|show|apply`.
fn preset(args: &SettingsArgs, command: PresetCommand) -> Result<(), AppError> {
    match command {
        PresetCommand::List => preset_list(args),
        PresetCommand::Show { name } => preset_show(args, &name),
        PresetCommand::Apply { name } => preset_apply(args, &name),
    }
}

/// The presets directory of this command line's settings file, found from its path alone: a settings file that is
/// missing or does not parse does not hide the built-in presets, and nothing is created.
fn presets_dir(args: &SettingsArgs) -> Result<PathBuf, AppError> {
    Ok(settings_path(args)?.parent().unwrap_or(Path::new("")).join(presets::DIR))
}

/// `config preset list`: the built-in presets, then the files of the presets directory; a `.toml` file there that no
/// preset name reaches is reported on stderr, so a preset that is never used does not look like one that works.
fn preset_list(args: &SettingsArgs) -> Result<(), AppError> {
    let dir = presets_dir(args)?;
    let listing = presets::list(&dir)?;
    for name in &listing.names {
        if presets::is_built_in(name) {
            println!("{name}   built in");
        } else {
            println!("{name}   {}", dir.join(format!("{name}.toml")).display());
        }
    }
    for ignored in &listing.ignored {
        let reason = match ignored.reason {
            presets::IgnoredReason::BuiltIn => "its name is a built-in preset, which cannot be replaced",
            presets::IgnoredReason::InvalidName => {
                "its name is not a preset name (lowercase letters, digits, `-` and `_`, not a Windows device name)"
            }
        };
        eprintln!("warning: {} is ignored: {reason}", ignored.path.display());
    }
    Ok(())
}

/// `config preset show NAME`: the settings the preset sets and their values.
fn preset_show(args: &SettingsArgs, name: &str) -> Result<(), AppError> {
    let preset = presets::load(name, &presets_dir(args)?)?;
    println!("{}", preset.name());
    for (key, value) in preset.entries() {
        println!("  {} = {value}", key.name);
    }
    Ok(())
}

/// `config preset apply NAME`: the preset's settings written into the settings file in one publication.
fn preset_apply(args: &SettingsArgs, name: &str) -> Result<(), AppError> {
    // The preset is found before the writer starts, so a name that does not exist leaves no new settings file behind.
    let preset = presets::load(name, &presets_dir(args)?)?;
    let (settings, protected) = writable(args)?;
    let updated = preset.write(&settings, &protected)?;
    println!(
        "preset {name} written to {} ({} settings); it takes effect at the next start",
        written_path(&updated, args)?.display(),
        preset.entries().count()
    );
    Ok(())
}

/// `config explain [KEY]`.
fn explain(name: Option<&str>) -> Result<(), AppError> {
    match name {
        Some(name) => {
            let key = key_named(name)?;
            println!("{}", key.name);
            println!("  values:  {}", key.values);
            println!("  default: {}", if key.default.is_empty() { UNSET } else { key.default });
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
                println!("  {}   {}   (default {default})", key.name, key.values);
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
    fn a_set_on_the_command_line_wins_the_source() {
        let key = keys::key("display.vsync").expect("display.vsync exists");
        let args = SettingsArgs { set: vec![("display.vsync".into(), "off".into())], ..SettingsArgs::default() };
        let defined = BTreeSet::from(["display.vsync".to_owned()]);
        let preset = BTreeSet::from(["display.vsync"]);
        let none = BTreeSet::new();
        assert_eq!(source_of(key, &args, &defined, &preset), Source::Set);
        assert_eq!(source_of(key, &SettingsArgs::default(), &defined, &preset), Source::Preset);
        assert_eq!(source_of(key, &SettingsArgs::default(), &defined, &none), Source::File);
        assert_eq!(source_of(key, &SettingsArgs::default(), &BTreeSet::new(), &none), Source::Default);
    }
}
