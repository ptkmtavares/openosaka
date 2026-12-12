//! `openosaka config show|get|set|reset|preset|explain|path|edit`: the settings file as the user sees it. Every key, its
//! values, default and documentation come from the registry (`openosaka_config::keys`); this module only formats them and
//! drives the writer (`Settings::update`, `Settings::reset_all`, `Preset::write`).
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
};

use openosaka_config::{
    Address, Change, Mode, Settings,
    cli::SettingsArgs,
    keys::{self, Key},
    locate,
    presets::{self, Preset},
};
use serde_json::{Value as Json, json};

use crate::{
    AppError,
    cli::{ConfigCommand, CreatePresetArgs, PresetCommand, ResetArgs},
    simulate,
};

/// Printed for a key without a value.
const UNSET: &str = "unset";

/// Runs one `config` subcommand.
pub(crate) fn run(args: &SettingsArgs, command: ConfigCommand) -> Result<(), AppError> {
    match command {
        ConfigCommand::Show { all, json, surface } => show(args, all, json, surface),
        ConfigCommand::Get { key, surface } => get(args, &key, surface),
        ConfigCommand::Set { key, value, surface } => set(args, &key, &value, surface),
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
    /// An uncommented line of the table of one frontend in the settings file (`[wallpaper.controls]`).
    Table(Mode),
    /// An uncommented line of the settings file.
    File,
    /// Nothing sets it: the built-in default.
    Default,
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Set => f.write_str("set"),
            Self::Preset => f.write_str("preset"),
            Self::Table(mode) => write!(f, "{} table", mode.as_str()),
            Self::File => f.write_str("file"),
            Self::Default => f.write_str("default"),
        }
    }
}

/// The setting `name`, written for `surface` when it is given: `controls.camera_key` is `wallpaper.controls.camera_key`
/// with `--surface wallpaper`.
fn address_of(name: &str, surface: Option<Mode>) -> Result<Address, AppError> {
    let qualified = surface.map_or_else(|| name.to_owned(), |mode| format!("{}.{name}", mode.as_str()));
    Ok(locate(&qualified)?)
}

/// The text of a value as the settings file would hold it, or `unset`.
fn literal(value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(|| UNSET.to_owned(), |value| value.to_string())
}

/// The registry's default as text, including the absence of a default.
fn default_text(key: &Key) -> &str {
    if key.default.is_empty() { UNSET } else { key.default }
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
        .or_else(|| openosaka_config::default_path(openosaka_config::host_env, openosaka_config::IS_WINDOWS))
        .ok_or("no default settings location (XDG_CONFIG_HOME/HOME, APPDATA); pass --config FILE")?)
}

/// The settings a write starts from (the file is created with the documented defaults when it is missing) and the
/// directories the settings file may not live in.
fn writable(args: &SettingsArgs) -> Result<(Settings, Vec<PathBuf>), AppError> {
    let settings = args.load(None)?;
    let protected = protected_of(&settings);
    Ok((settings, protected))
}

/// The directories a settings or preset file may not be written into.
fn protected_of(settings: &Settings) -> Vec<PathBuf> {
    simulate::settings_protected(&settings.content_path(), settings)
}

/// Settings that only say where the settings file and the content are: for a request that needs no value from a file
/// that may be missing or may not parse.
fn locating(args: &SettingsArgs) -> Result<Settings, AppError> {
    Ok(Settings { source: Some(settings_path(args)?), content: args.content.clone(), ..Settings::default() })
}

/// The settings of this command line, or [`locating`] ones when the file cannot be loaded.
fn lenient(args: &SettingsArgs) -> Result<Settings, AppError> {
    match args.load_existing(None) {
        Ok(settings) => Ok(settings),
        Err(_) => locating(args),
    }
}

/// Where the settings of this command line come from, besides the defaults.
struct Origins {
    /// The settings the file states, by name (`section.key`, `wallpaper.section.key`).
    defined: BTreeSet<String>,
    /// The settings of the preset on the command line, by name.
    preset: BTreeSet<String>,
}

/// The origins of `settings`, which `args` loaded.
fn origins(args: &SettingsArgs, settings: &Settings) -> Result<Origins, AppError> {
    let preset = match &args.preset {
        Some(name) => {
            presets::load(name, &settings.presets_dir())?.entries().map(|(address, _)| address.name()).collect()
        }
        None => BTreeSet::new(),
    };
    let defined = match &settings.source {
        Some(path) => openosaka_config::defined_keys(&std::fs::read_to_string(path)?)
            .map_err(|message| format!("settings file {}: {message}", path.display()))?,
        None => BTreeSet::new(),
    };
    Ok(Origins { defined, preset })
}

/// Where the value of `key` that `surface` reads comes from.
fn source_of(key: &'static Key, args: &SettingsArgs, origins: &Origins, surface: Option<Mode>) -> Source {
    let own = surface.map(|mode| (mode, Address { mode: Some(mode), key }.name()));
    let states =
        |names: &BTreeSet<String>| names.contains(key.name) || own.as_ref().is_some_and(|(_, own)| names.contains(own));
    let from_command_line =
        args.set.iter().any(|(name, _)| name == key.name || own.as_ref().is_some_and(|(_, own)| name == own))
            || (key.name == "paths.content" && args.content.is_some());
    if from_command_line {
        Source::Set
    } else if states(&origins.preset) {
        Source::Preset
    } else if let Some((mode, own)) = &own
        && origins.defined.contains(own)
    {
        Source::Table(*mode)
    } else if origins.defined.contains(key.name) {
        Source::File
    } else {
        Source::Default
    }
}

/// `config show`: the settings that differ from the defaults (all of them with `--all`; the JSON always lists all), as
/// `surface` reads them.
fn show(args: &SettingsArgs, all: bool, json: bool, surface: Option<Mode>) -> Result<(), AppError> {
    let settings = args.load_existing(surface)?;
    let origins = origins(args, &settings)?;
    let file = settings.source.as_ref().map(|path| path.display().to_string());
    if json {
        let entries: Vec<Json> = keys::keys()
            .map(|key| {
                Ok(json!({
                    "key": key.name,
                    "value": key.get(&settings).map(|value| serde_json::to_value(&value)).transpose()?,
                    "default": key.default_value().map(|value| serde_json::to_value(&value)).transpose()?,
                    "source": source_of(key, args, &origins, surface).to_string(),
                    "scope": key.scope.as_str(),
                    "doc": key.doc,
                    "values": key.values,
                }))
            })
            .collect::<Result<_, serde_json::Error>>()?;
        println!("{}", serde_json::to_string_pretty(&json!({ "file": file, "keys": entries }))?);
        return Ok(());
    }
    println!("Settings file: {}", file.as_deref().unwrap_or("none (defaults)"));
    let mut shown = 0;
    let mut section = "";
    for key in keys::keys() {
        let source = source_of(key, args, &origins, surface);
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
            source,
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
fn get(args: &SettingsArgs, name: &str, surface: Option<Mode>) -> Result<(), AppError> {
    let address = address_of(name, surface)?;
    let settings = args.load_existing(address.mode)?;
    println!("{}", literal(address.key.get(&settings)));
    Ok(())
}

/// Writes one change to the settings file (created with the documented defaults when missing) and returns the file it
/// went to.
pub(crate) fn change_setting(args: &SettingsArgs, change: Change<'_>) -> Result<PathBuf, AppError> {
    let (settings, protected) = writable(args)?;
    let updated = settings.update(&[change], &protected)?;
    written_path(&updated, args)
}

/// `config set KEY VALUE`.
fn set(args: &SettingsArgs, name: &str, value: &str, surface: Option<Mode>) -> Result<(), AppError> {
    let address = address_of(name, surface)?;
    let parsed = address.key.parse_cli(value)?;
    let name = address.name();
    let path = change_setting(args, Change::Set(&name, value))?;
    println!("{name} = {parsed} written to {}; it takes effect at the next start", path.display());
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
    let address = address_of(reset.key.as_deref().ok_or("config reset needs a key or --all")?, reset.surface)?;
    let name = address.name();
    let path = change_setting(args, Change::Reset(&name))?;
    if address.mode.is_some() {
        println!("{name} is removed from {}: the frontend reads the shared value again", path.display());
    } else {
        let default = default_text(address.key);
        println!("{name} is back to its default ({default}) in {}", path.display());
    }
    Ok(())
}

/// Asks `question` on the terminal. Without a terminal `refusal` makes the error that says to pass `--yes`, which skips
/// the question.
pub(crate) fn confirmed(yes: bool, question: &str, refusal: impl FnOnce() -> String) -> Result<bool, AppError> {
    if yes {
        return Ok(true);
    }
    if !crate::interactive() {
        return Err(refusal().into());
    }
    eprint!("{question} [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

/// `config reset --all`: the file is replaced by the documented defaults, even when it no longer parses.
fn reset_all(args: &SettingsArgs, yes: bool) -> Result<(), AppError> {
    let path = settings_path(args)?;
    let question = format!("Replace {} with the documented defaults?", path.display());
    let refusal = || {
        format!("config reset --all replaces {} with the documented defaults; pass --yes to confirm", path.display())
    };
    if !confirmed(yes, &question, refusal)? {
        println!("Nothing changed.");
        return Ok(());
    }
    // A file that does not parse cannot be loaded; the writer only needs its path.
    let settings = match args.load(None) {
        Ok(settings) => settings,
        Err(_) => locating(args)?,
    };
    let protected = protected_of(&settings);
    settings.reset_all(&protected)?;
    println!("{} now holds the documented defaults", path.display());
    Ok(())
}

/// `config preset list|show|apply|create|delete|edit`.
fn preset(args: &SettingsArgs, command: PresetCommand) -> Result<(), AppError> {
    match command {
        PresetCommand::List => preset_list(args),
        PresetCommand::Show { name } => preset_show(args, &name),
        PresetCommand::Apply { name } => preset_apply(args, &name),
        PresetCommand::Create(create) => preset_create(args, &create),
        PresetCommand::Delete { name, yes } => preset_delete(args, &name, yes),
        PresetCommand::Edit { name } => preset_edit(args, &name),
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
        openosaka_runtime::warning!("config", "{} is ignored: {reason}", ignored.path.display());
    }
    Ok(())
}

/// `config preset show NAME`: the settings the preset sets and their values.
fn preset_show(args: &SettingsArgs, name: &str) -> Result<(), AppError> {
    let preset = presets::load(name, &presets_dir(args)?)?;
    println!("{}", preset.name());
    for (address, value) in preset.entries() {
        println!("  {} = {value}", address.name());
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

/// `config preset create NAME [KEY...] [--from PRESET] [--force]`.
fn preset_create(args: &SettingsArgs, create: &CreatePresetArgs) -> Result<(), AppError> {
    let dir = presets_dir(args)?;
    let (preset, left_out, settings) = match (&create.from, create.keys.as_slice()) {
        // A copy takes no value from the settings file, which may be missing or may not parse.
        (Some(from), _) => (presets::load(from, &dir)?.copied_as(&create.name)?, Vec::new(), lenient(args)?),
        (None, []) => {
            let settings = args.load_existing(None)?;
            let origins = origins(args, &settings)?;
            let changed: Vec<&Key> =
                keys::keys().filter(|key| source_of(key, args, &origins, None) != Source::Default).collect();
            let (preset, left_out) = Preset::from_changed(&create.name, &settings, &changed)?;
            (preset, left_out, settings)
        }
        (None, names) => {
            let settings = args.load_existing(None)?;
            let chosen = names
                .iter()
                .map(|name| {
                    let address = address_of(name, None)?;
                    if address.mode.is_some() {
                        return Err(AppError::from(format!(
                            "`{name}` is the value of one frontend: a preset made from settings holds shared values; add the frontend's table to the preset file with `config preset edit`"
                        )));
                    }
                    Ok(address.key)
                })
                .collect::<Result<Vec<_>, _>>()?;
            (Preset::from_keys(&create.name, &settings, &chosen)?, Vec::new(), settings)
        }
    };
    let path = presets::create_file(&preset, &dir, create.force, &protected_of(&settings))?;
    println!(
        "preset {} created in {} ({} settings); use it with --preset {0} or `config preset apply {0}`",
        preset.name(),
        path.display(),
        preset.entries().count()
    );
    if !left_out.is_empty() {
        let names: Vec<&str> = left_out.iter().map(|key| key.name).collect();
        println!("not included, they belong to this computer (name them to include them): {}", names.join(", "));
    }
    Ok(())
}

/// `config preset delete NAME [--yes]`: the preset's file; the settings file keeps any line `apply` wrote.
fn preset_delete(args: &SettingsArgs, name: &str, yes: bool) -> Result<(), AppError> {
    let dir = presets_dir(args)?;
    // What cannot be deleted is refused before anything is asked.
    let path = presets::user_path(name, &dir)?;
    let question = format!("Delete the preset {name} ({})?", path.display());
    let refusal = || format!("config preset delete removes {}; pass --yes to confirm", path.display());
    if !confirmed(yes, &question, refusal)? {
        println!("Nothing changed.");
        return Ok(());
    }
    let removed = presets::delete_file(name, &dir, &protected_of(&lenient(args)?))?;
    println!("preset {name} deleted ({}); the settings file is unchanged", removed.display());
    Ok(())
}

/// `config preset edit NAME`: your own preset in the editor, checked afterwards.
fn preset_edit(args: &SettingsArgs, name: &str) -> Result<(), AppError> {
    let dir = presets_dir(args)?;
    let path = presets::user_path(name, &dir)?;
    let editor = editor_for(&path)?;
    run_editor(&editor, &path)?;
    presets::load(name, &dir)?;
    Ok(())
}

/// `config explain [KEY]`.
fn explain(name: Option<&str>) -> Result<(), AppError> {
    match name {
        Some(name) => {
            let key = address_of(name, None)?.key;
            println!("{}", key.name);
            println!("  values:  {}", key.values);
            println!("  default: {}", default_text(key));
            println!("  scope:   {}", key.scope.describe());
            println!("  reload:  {}", if key.reloadable() { "live" } else { "restart" });
            if key.scope.overridable() {
                for mode in Mode::ALL {
                    println!(
                        "  {}: [{}] {} = ...",
                        mode.as_str(),
                        Address { mode: Some(mode), key }.table(),
                        key.short_name()
                    );
                }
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
                let default = default_text(key);
                let reload = if key.reloadable() { "live" } else { "restart" };
                println!("  {}   {}   (default {default}; {}; {reload})", key.name, key.values, key.scope.as_str());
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

/// The editor of `$VISUAL`, else `$EDITOR`, for a request to edit `path`.
fn editor_for(path: &Path) -> Result<OsString, AppError> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|value| !value.is_empty())
        .ok_or_else(|| format!("no editor: set VISUAL or EDITOR, or edit {}", path.display()))?;
    Ok(editor)
}

/// Runs `editor` on `path` and waits.
fn run_editor(editor: &OsStr, path: &Path) -> Result<(), AppError> {
    // A whole existing path takes precedence over a command with whitespace-separated arguments.
    let mut command = if Path::new(editor).is_file() {
        let path = Path::new(editor);
        if path.components().count() == 1 && path.is_relative() {
            process::Command::new(Path::new(".").join(path))
        } else {
            process::Command::new(path)
        }
    } else {
        let editor = editor.to_string_lossy();
        let mut words = editor.split_whitespace();
        let program = words.next().ok_or("the editor command is empty")?;
        let mut command = process::Command::new(program);
        command.args(words);
        command
    };
    let program = command.get_program().to_os_string();
    let status = command
        .arg(path)
        .status()
        .map_err(|error| format!("starting the editor {}: {error}", program.to_string_lossy()))?;
    if !status.success() {
        return Err(format!("the editor {} ended with {status}", program.to_string_lossy()).into());
    }
    Ok(())
}

/// `config edit`: the editor of `$VISUAL`, else `$EDITOR`, on the settings file; the result is checked afterwards.
fn edit(args: &SettingsArgs) -> Result<(), AppError> {
    let path = settings_path(args)?;
    let editor = editor_for(&path)?;
    if !path.exists() {
        args.load(None)?; // creates the documented default file
    }
    run_editor(&editor, &path)?;
    Settings::load(Some(&path), None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The source of a value is the highest layer that states it, for the frontend that reads it: the other frontend's
    /// table does not count.
    #[test]
    fn the_source_of_a_value_is_the_highest_layer_that_states_it_for_the_frontend() {
        const KEY: &str = "controls.camera_key";
        const TABLE: &str = "wallpaper.controls.camera_key";
        let key = keys::key(KEY).expect("controls.camera_key exists");
        let check = |set: &[&str], defined: &[&str], preset: &[&str], surface: Option<Mode>, expected: Source| {
            let args = SettingsArgs {
                set: set.iter().map(|name| ((*name).into(), "off".into())).collect(),
                ..SettingsArgs::default()
            };
            let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
            let origins = Origins { defined: names(defined), preset: names(preset) };
            assert_eq!(
                source_of(key, &args, &origins, surface),
                expected,
                "{set:?} {defined:?} {preset:?} {surface:?}"
            );
        };
        let wallpaper = Some(Mode::Wallpaper);
        check(&[KEY], &[KEY], &[KEY], None, Source::Set);
        check(&[], &[KEY], &[KEY], None, Source::Preset);
        check(&[], &[KEY], &[], None, Source::File);
        check(&[], &[], &[], None, Source::Default);
        check(&[TABLE], &[], &[], wallpaper, Source::Set);
        check(&[], &[KEY, TABLE], &[], wallpaper, Source::Table(Mode::Wallpaper));
        check(&[], &[KEY, TABLE], &[], Some(Mode::Window), Source::File);
        check(&[], &[TABLE], &[], None, Source::Default);
    }
}
