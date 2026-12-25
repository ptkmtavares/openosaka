//! `openosaka import [--game DIR] [--save FILE] [--saves-dir DIR]`: one-time conversion of the original game into open
//! content (`openosaka-import`), plus the import of `tsu_han.cfg` into the settings file and of `tsu_han.dat` into the
//! native profile of the selected save (`game.save`). The original directory is only read. `--save FILE` without `--game` only seeds the profile (no
//! content, no settings). The global `--content DIR` and `--config FILE` place the content and the settings file.

use std::{
    collections::BTreeSet,
    error::Error,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

use openosaka_config::{
    Change, SaveName, Settings, WindowMode,
    cli::{PersistenceArgs, SettingsArgs},
    defined_keys,
};
use openosaka_rules::Ruleset;
use openosaka_runtime::{persistence::PRIMARY, saves::Saves};
use openosaka_sim::Tables;

use openosaka_import::{GameSource, ImportOutcome, Progress};

use crate::cli::ImportArgs;

/// The profile the legacy save is imported into: `--saves-dir` wins over the settings file, then the default state directory.
fn save_target(
    settings: &Settings,
    cli_saves_dir: Option<PathBuf>,
) -> Result<Option<openosaka_config::Persistence>, openosaka_config::SettingsError> {
    settings.persistence(
        &PersistenceArgs { saves_dir: cli_saves_dir, ..PersistenceArgs::default() },
        false,
        openosaka_config::host_env,
        openosaka_config::IS_WINDOWS,
    )
}

/// The original game directory is never written: refuses a profile directory that resolves to or under it.
fn ensure_outside(game: &Path, dir: &Path, what: &str) -> Result<(), Box<dyn Error>> {
    if openosaka_import::is_within(dir, game)? {
        return Err(format!(
            "{what} {} is inside the original game directory {}; choose another location",
            dir.display(),
            game.display()
        )
        .into());
    }
    Ok(())
}

/// Comment/value lines in the original's fixed field order; comments can contain CP932 bytes. Source: 00415c40.
const CFG_VALUE_COUNT: usize = 11;

fn cfg_values(cfg: &[u8]) -> Result<[i32; CFG_VALUE_COUNT], String> {
    let values = cfg
        .split(|&byte| byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty() && !line.starts_with(b"//"))
        .map(|line| {
            std::str::from_utf8(line)
                .ok()
                .and_then(|text| text.parse().ok())
                .ok_or_else(|| format!("tsu_han.cfg value {:?} is not an integer", String::from_utf8_lossy(line)))
        })
        .collect::<Result<Vec<i32>, String>>()?;
    values
        .try_into()
        .map_err(|values: Vec<i32>| format!("tsu_han.cfg has {} values, expected {CFG_VALUE_COUNT}", values.len()))
}

/// Settings implied by the 11 `tsu_han.cfg` integers (ShaderMode, WindowConfig, WindowMode, TopmostMode, FixMode,
/// InitX, InitY, SoundMode, CameraMode, HirahiraMode, ClearMode), restricted to keys not in `defined`. ShaderMode,
/// InitX/InitY and ClearMode are not settings. Returns the changes (dotted key, command-line text) and the warnings.
fn cfg_changes(
    values: &[i32; CFG_VALUE_COUNT],
    defined: &BTreeSet<String>,
) -> (Vec<(&'static str, &'static str)>, Vec<String>) {
    let [_, window_config, window_mode, topmost, fix, _, _, sound, camera, hirahira, _] = *values;
    let on = |value: bool| if value { "on" } else { "off" };
    let mut all: Vec<(&'static str, &'static str)> = Vec::new();
    let mut warnings = Vec::new();
    match window_config {
        0 => all.push(("display.resolution", "small")),
        1 => all.push(("display.resolution", "medium")),
        2 => all.push(("display.resolution", "big")),
        other => warnings.push(format!("tsu_han.cfg WindowConfig={other} is not 0/1/2; resolution not written")),
    }
    all.push(("audio.enabled", on(sound == 1)));
    all.push(("game.camera", if camera != 0 { "auto" } else { "manual" }));
    all.push(("game.hirahira", on(hirahira == 1)));
    all.push(("window.fix_position", on(fix != 0)));
    all.push(("window.topmost", on(topmost != 0)));
    match u8::try_from(window_mode).ok().and_then(|mode| WindowMode::try_from(mode).ok()) {
        Some(mode) => all.extend(mode.pairs()),
        _ => warnings.push(format!("tsu_han.cfg WindowMode={window_mode} is not 0/1/2; fullscreen/clip not written")),
    }
    // The window shape is one setting (window.fullscreen + window.clip): a user-set half keeps both halves untouched.
    let shape_defined = defined.contains("window.fullscreen") || defined.contains("window.clip");
    all.retain(|(key, _)| {
        !(defined.contains(*key) || shape_defined && matches!(*key, "window.fullscreen" | "window.clip"))
    });
    (all, warnings)
}

/// The most bytes `tsu_han.cfg` may hold, an importer limit.
const CFG_MAX_BYTES: u64 = 64 << 10;

/// A file of the original game that may be absent: a warning says it was skipped.
fn read_optional(
    source: &GameSource,
    rel: &str,
    max: u64,
    warnings: &mut Vec<String>,
) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    let bytes = source.read_optional(rel, max)?;
    if bytes.is_none() {
        warnings.push(format!("{rel} not found in the original game; skipped"));
    }
    Ok(bytes)
}

/// The settings location and content directory an import of the game writes to.
struct Layout {
    settings_path: PathBuf,
    content: PathBuf,
}

impl Layout {
    fn new(settings: &Settings, content: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        let settings_path = settings
            .source
            .clone()
            .or_else(|| openosaka_config::default_path(openosaka_config::host_env, openosaka_config::IS_WINDOWS));
        let settings_path = settings_path.ok_or("no settings file location; pass --config FILE")?;
        let settings_dir = std::path::absolute(&settings_path)?.parent().map(Path::to_path_buf).unwrap_or_default();
        let content = std::path::absolute(
            content
                .map(Path::to_path_buf)
                .or_else(|| settings.content.clone())
                .unwrap_or_else(|| settings_dir.join("content")),
        )?;
        Ok(Self { settings_path, content })
    }
}

/// Shows the share of the conversion that is done, from 0 to 1, and says whether to go on.
pub(crate) type Bar<'a> = Box<dyn FnMut(f32) -> bool + 'a>;

/// How often a [`Bar`] is brought up to date.
const BAR_INTERVAL: Duration = Duration::from_millis(100);
/// Characters the bar of a terminal fills.
const BAR_WIDTH: usize = 30;

/// The line the bar of a terminal writes over itself.
fn bar_line(percent: usize) -> String {
    format!("[{:<BAR_WIDTH$}] {percent:3}%", "#".repeat(percent * BAR_WIDTH / 100))
}

/// The bar on a terminal's standard error: one line, blank again once it is dropped.
struct TerminalBar {
    percent: Option<usize>,
}

impl TerminalBar {
    fn show(&mut self, done: f32) {
        let percent = (done * 100.0) as usize;
        if self.percent.replace(percent) != Some(percent) {
            // A terminal that went away does not stop the import.
            let _ = write!(io::stderr(), "\r{}", bar_line(percent));
        }
    }
}

impl Drop for TerminalBar {
    fn drop(&mut self) {
        if self.percent.is_some() {
            // Spaces, because an old Windows console prints the escape that clears a line.
            let _ = write!(io::stderr(), "\r{:1$}\r", "", bar_line(100).len());
        }
    }
}

/// The bar of an import someone runs in a terminal, which Ctrl+C stops; none when standard error is not one.
pub(crate) fn terminal_bar() -> Option<Bar<'static>> {
    let mut bar = io::stderr().is_terminal().then_some(TerminalBar { percent: None })?;
    Some(Box::new(move |done| {
        bar.show(done);
        true
    }))
}

/// Converts the game into `content` on another thread, with this one showing how far it is.
fn convert(source: &GameSource, content: &Path, bar: Option<Bar<'_>>) -> openosaka_import::Result<ImportOutcome> {
    let progress = Progress::default();
    let Some(mut bar) = bar else { return openosaka_import::import_game(source, content, &progress) };
    std::thread::scope(|scope| {
        let (working, finished) = mpsc::channel::<()>();
        let progress = &progress;
        let work = scope.spawn(move || {
            let _working = working;
            openosaka_import::import_game(source, content, progress)
        });
        // The worker sends nothing: it drops its end when it is done.
        while finished.recv_timeout(BAR_INTERVAL) == Err(mpsc::RecvTimeoutError::Timeout) {
            if !bar(progress.fraction()) {
                progress.cancel();
            }
        }
        work.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// The content and settings half of the import: converts the game into `layout.content` and writes the settings
/// (`tsu_han.cfg` values for keys not yet defined, plus `content`).
fn import_game(
    source: &GameSource,
    layout: &Layout,
    settings: Settings,
    carry: Carry,
    bar: Option<Bar<'_>>,
    warnings: &mut Vec<String>,
) -> Result<(), Box<dyn Error>> {
    tracing::debug!(target: "openosaka::import", event = "import.stage", stage = "content", "Importing content");
    let Layout { settings_path, content } = layout;
    let outcome = convert(source, content, bar)?;
    let manifest = outcome.manifest;
    tracing::debug!(target: "openosaka::import", event = "import.content", resources = manifest.resources.len(), "Content imported");
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    for resource in &manifest.resources {
        let kind = resource.logical.split('/').next().unwrap_or("");
        match kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => kinds.push((kind, 1)),
        }
    }
    println!("content: {} resources written to {}", manifest.resources.len(), content.join("base").display());
    for (kind, n) in &kinds {
        println!("  {kind}: {n}");
    }

    // Preserve keys already present when importing settings.
    tracing::debug!(target: "openosaka::import", event = "import.stage", stage = "settings", "Importing settings");
    warnings.extend(outcome.warnings);
    let existing = match std::fs::read_to_string(settings_path) {
        Ok(text) => defined_keys(&text).map_err(|message| format!("{}: {message}", settings_path.display()))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => return Err(format!("{}: {error}", settings_path.display()).into()),
    };
    let mut changes: Vec<(&str, String)> = Vec::new();
    if carry.settings
        && let Some(cfg) = read_optional(source, "tsu_han.cfg", CFG_MAX_BYTES, warnings)?
    {
        let values = cfg_values(&cfg)?;
        let (pairs, cfg_warnings) = cfg_changes(&values, &existing);
        warnings.extend(cfg_warnings);
        changes.extend(pairs.into_iter().map(|(k, v)| (k, v.to_owned())));
    }
    if existing.contains("paths.content") {
        if settings.content.as_deref() != Some(content.as_path()) {
            warnings.push(format!(
                "settings already define paths.content; left unchanged (the new content is in {})",
                content.display()
            ));
        }
    } else {
        changes.push(("paths.content", content.to_string_lossy().into_owned()));
    }
    let edits: Vec<Change<'_>> = changes.iter().map(|(key, value)| Change::Set(key, value)).collect();
    let settings =
        if settings.source.is_some() { settings } else { Settings { source: Some(settings_path.clone()), ..settings } };
    settings.update(&edits, &[source.path().to_path_buf()])?;
    if changes.is_empty() {
        println!("settings: {} unchanged", settings_path.display());
    } else {
        println!("settings: wrote to {}:", settings_path.display());
        for (key, value) in &changes {
            println!("  {key} = {value}");
        }
    }
    Ok(())
}

/// What an import of the game brings over besides its content: the original's save (`tsu_han.dat`) and its settings
/// (`tsu_han.cfg`). The command line brings both; the guided setup asks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Carry {
    /// Import the original's save into the profile that plays, when it has none.
    pub save: bool,
    /// Write the original's settings into the settings file, for the keys it does not define yet.
    pub settings: bool,
}

impl Carry {
    /// Both, as `openosaka import` does.
    pub(crate) const ALL: Self = Self { save: true, settings: true };
}

/// What became of the original's saved game in an import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveImport {
    /// There was none to bring over, or the user chose not to.
    Absent,
    /// Persistence is off in the settings: there is nowhere to put it.
    PersistenceOff,
    /// The profile already had a save, which was kept.
    Kept,
    /// It is now the profile's save.
    Installed,
}

/// The import of the command line: brings over everything, with a bar on the terminal, and tells what became of the
/// saved game.
pub(crate) fn run(args: &ImportArgs, settings_args: &SettingsArgs) -> Result<SaveImport, Box<dyn Error>> {
    run_carrying(args, settings_args, Carry::ALL, &terminal_bar)
}

/// [`run`], bringing over only what `carry` says. `open_bar` is called when the conversion starts, and its bar is dropped
/// when it ends. It works on the tables of the built-in rules.
pub(crate) fn run_carrying(
    args: &ImportArgs,
    settings_args: &SettingsArgs,
    carry: Carry,
    open_bar: &dyn Fn() -> Option<Bar<'static>>,
) -> Result<SaveImport, Box<dyn Error>> {
    let _span = tracing::info_span!(target: "openosaka::import", "import").entered();
    tracing::debug!(target: "openosaka::import", event = "import.stage", stage = "prepare", "Preparing import");
    let result = run_carrying_inner(args, settings_args, carry, open_bar);
    match &result {
        Ok(save) => {
            let save = match save {
                SaveImport::Absent => "absent",
                SaveImport::PersistenceOff => "persistence_off",
                SaveImport::Kept => "kept",
                SaveImport::Installed => "installed",
            };
            tracing::debug!(target: "openosaka::import", event = "import.result", outcome = "success", save, "Import completed");
        }
        Err(error) => {
            tracing::debug!(
                target: "openosaka::import", event = "import.result", outcome = "failure",
                detail = %error, "Import failed"
            )
        }
    }
    result
}

fn run_carrying_inner(
    args: &ImportArgs,
    settings_args: &SettingsArgs,
    carry: Carry,
    open_bar: &dyn Fn() -> Option<Bar<'static>>,
) -> Result<SaveImport, Box<dyn Error>> {
    let tables = Tables::of(Ruleset::builtin());
    if args.game.is_none() && args.save.is_none() {
        return Err("import requires --game DIR or --save FILE".into());
    }
    if args.game.is_none() && settings_args.content.is_some() {
        return Err("--content needs --game DIR (without --game only the profile is seeded)".into());
    }
    let opened = args
        .game
        .as_deref()
        .map(std::path::absolute)
        .transpose()?
        .map(|game| GameSource::open(&game).map(|source| (game, source)))
        .transpose()?;
    let game = opened.as_ref().map(|(game, _)| game.as_path());
    let source = opened.as_ref().map(|(_, source)| source);
    let settings = match &settings_args.config {
        Some(path) if path.exists() => Settings::load(Some(path), None)?,
        Some(path) => Settings { source: Some(path.clone()), ..Settings::default() },
        None => Settings::load(None, None)?,
    };
    // Without `--game` only the profile is seeded: no settings location, content or `tsu_han.cfg` is involved.
    let layout = game.map(|_| Layout::new(&settings, settings_args.content.as_deref())).transpose()?;

    // Targets, printed before anything is written.
    let persistence = save_target(&settings, args.saves_dir.clone())?;
    if let Some(p) = &persistence {
        if let Some(game) = game {
            ensure_outside(game, &p.saves, "saves directory")?;
        }
        // A save other than `default` must exist, as for a run, so a mistyped `game.save` makes nothing.
        let saves = Saves::at(&p.saves, &tables);
        if p.save.as_str() != SaveName::DEFAULT && !saves.exists(&p.save) {
            return Err(openosaka_runtime::ProfileError::UnknownSave(p.save.clone()).into());
        }
    }
    println!("targets:");
    if let Some(layout) = &layout {
        println!("  content:  {}", layout.content.join("base").display());
        println!("  settings: {}", layout.settings_path.display());
    }
    let has_save = persistence.as_ref().is_some_and(|p| p.dir().join(PRIMARY).exists());
    match &persistence {
        Some(p) if has_save => println!("  profile:  {} (already has a save: kept unchanged)", p.dir().display()),
        Some(p) => println!("  profile:  {} (no save yet: seeded from the legacy save)", p.dir().display()),
        None => println!("  profile:  persistence is off in the settings: the legacy save is not imported"),
    }

    // The legacy save (`--save FILE`, else `<game>/tsu_han.dat`) is read and converted by `openosaka-import` before
    // anything is written, so a bad file fails early.
    tracing::debug!(target: "openosaka::import", event = "import.stage", stage = "save_conversion", "Converting legacy save");
    let mut warnings = Vec::new();
    let legacy = match (&args.save, source) {
        (Some(path), _) => Some(openosaka_import::legacy_save::read_bounded(path)?),
        (None, Some(source)) if carry.save => {
            read_optional(source, "tsu_han.dat", openosaka_import::legacy_save::MAX_BYTES, &mut warnings)?
        }
        (None, Some(_)) => None,
        (None, None) => return Err("import requires --game DIR or --save FILE".into()),
    };
    let native = match (&legacy, &persistence) {
        (Some(dat), Some(_)) if !has_save => {
            let (image, dropped) = openosaka_import::legacy_save::to_native_image_with_dropped(dat)?;
            if dropped > 0 {
                warnings.push(format!("legacy save: {dropped} unknown item record(s) dropped"));
            }
            Some(image)
        }
        _ => None,
    };

    if let (Some(source), Some(layout)) = (source, &layout) {
        import_game(source, layout, settings, carry, open_bar(), &mut warnings)?;
    }

    // Install the converted legacy save as the profile's native save.
    tracing::debug!(target: "openosaka::import", event = "import.stage", stage = "save_installation", "Installing legacy save");
    let result = match (legacy, persistence) {
        (None, _) => {
            println!("save: not imported");
            SaveImport::Absent
        }
        (Some(_), None) => {
            println!("save: persistence is off in the settings; not imported");
            SaveImport::PersistenceOff
        }
        (Some(_), Some(persistence)) if has_save => {
            println!("save: {} already has a native save; kept unchanged", persistence.dir().display());
            SaveImport::Kept
        }
        (Some(_), Some(persistence)) => {
            let image = native.ok_or("internal error: the legacy save was not converted")?;
            openosaka_runtime::install_profile_image(&tables, &persistence.dir(), &image)?;
            println!("save: legacy save imported into {}", persistence.dir().display());
            SaveImport::Installed
        }
    };
    for warning in &warnings {
        openosaka_runtime::warning!("import", "{warning}");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    use openosaka_testkit::Scratch;

    #[test]
    fn legacy_settings_parser_accepts_byte_comments_and_rejects_malformed_values() {
        let mut cfg = b"// \x82\xa0\r\n".to_vec();
        for value in 0..CFG_VALUE_COUNT {
            cfg.extend_from_slice(format!("{value}\r\n").as_bytes());
        }
        assert_eq!(cfg_values(&cfg).unwrap(), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert!(cfg_values(b"1\n2\n").is_err());
        cfg.extend_from_slice(b"not-a-number\n");
        assert!(cfg_values(&cfg).is_err());
    }

    #[test]
    fn the_bar_of_a_terminal_keeps_its_length() {
        for (percent, filled) in [(0, 0), (50, 15), (99, 29), (100, 30)] {
            let line = bar_line(percent);
            assert_eq!(line.matches('#').count(), filled, "{percent}%");
            assert_eq!(line.len(), bar_line(100).len(), "{percent}%: what was there before is written over");
        }
    }

    #[test]
    fn saves_dir_flag_overrides_settings_value() {
        let dir = Scratch::new("import-savedir");
        let path = dir.join("settings.toml");
        std::fs::write(&path, "[paths]\nsaves = \"from-file\"\n[game]\nsave = \"second\"\n").unwrap();
        let settings = Settings::load(Some(&path), None).unwrap();
        let from_file = save_target(&settings, None).unwrap().unwrap();
        assert_eq!(from_file.dir(), dir.join("from-file").join("second"), "the save that plays gets the import");
        let cli = save_target(&settings, Some(PathBuf::from("from-cli"))).unwrap().unwrap();
        assert_eq!(cli.saves, PathBuf::from("from-cli"));
        assert!(!cli.recover);
    }

    #[test]
    fn import_needs_a_source_and_content_needs_the_game() {
        let none = ImportArgs::default();
        assert!(run(&none, &SettingsArgs::default()).is_err(), "neither --game nor --save");
        let save = ImportArgs { save: Some("legacy.dat".into()), ..ImportArgs::default() };
        let content = SettingsArgs { content: Some("c".into()), ..SettingsArgs::default() };
        let error = run(&save, &content).unwrap_err().to_string();
        assert!(error.contains("--content needs --game"), "{error}");
    }

    #[test]
    fn a_legacy_save_without_game_seeds_an_empty_profile_and_never_changes_it() {
        let dir = Scratch::new("import-profile-only");
        let legacy = dir.join("legacy.dat");
        let mut bytes = 0x10000u32.to_le_bytes().to_vec();
        for word in [0x44d6_fb8du32, 0x419a_c724, 0x4234_74b1, 0x4202_e474, 7940, 1] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.push(7);
        bytes.extend_from_slice(b"houchou");
        bytes.extend_from_slice(&1u32.to_le_bytes());
        std::fs::write(&legacy, bytes).unwrap();
        let (config, profile) = (dir.join("settings.toml"), dir.join("profile"));
        let run_import = || {
            run(
                &ImportArgs { save: Some(legacy.clone()), saves_dir: Some(profile.clone()), ..ImportArgs::default() },
                &SettingsArgs { config: Some(config.clone()), ..SettingsArgs::default() },
            )
        };
        run_import().expect("profile-only import");
        let saved = std::fs::read(profile.join("default").join(PRIMARY)).expect("the default save holds a native save");
        assert!(!config.exists(), "the settings file is not written without --game");
        assert!(!dir.join("content").exists(), "no content is converted without --game");
        // A profile that already has a save is never changed.
        run_import().expect("second import");
        assert_eq!(std::fs::read(profile.join("default").join(PRIMARY)).unwrap(), saved);
    }

    #[test]
    fn saves_dir_under_the_game_directory_is_refused() {
        let dir = Scratch::new("import-guard");
        let game = dir.join("game");
        std::fs::create_dir_all(&game).unwrap();
        for inside in [game.clone(), game.join("saves"), game.join("a/b")] {
            let err = ensure_outside(&game, &inside, "save directory").unwrap_err().to_string();
            assert!(err.contains("inside the original game directory"), "{err}");
        }
        ensure_outside(&game, &dir.join("saves"), "save directory").unwrap();
        // A sibling that merely shares the name prefix is outside.
        ensure_outside(&game, &dir.join("game2"), "save directory").unwrap();
    }

    #[test]
    fn cfg_maps_to_settings_without_overwriting() {
        let dir = Scratch::new("import-cfg");
        let path = dir.join("settings.toml");
        std::fs::write(&path, "[audio]\nenabled = false\n").unwrap();
        // ShaderMode, WindowConfig, WindowMode, TopmostMode, FixMode, InitX, InitY, SoundMode, CameraMode, Hirahira, Clear
        let values = [1, 2, 0, 1, 0, 10, 20, 1, 0, 1, 0];
        let settings = Settings::load(Some(&path), None).unwrap();
        let defined = defined_keys(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (pairs, warnings) = cfg_changes(&values, &defined);
        assert!(warnings.is_empty());
        let changes: Vec<Change<'_>> = pairs.iter().map(|(key, value)| Change::Set(key, value)).collect();
        settings.update(&changes, &[]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("enabled = false") && !text.contains("enabled = true"), "{text}");
        for line in [
            "resolution = \"big\"",
            "camera = \"manual\"",
            "hirahira = true",
            "fix_position = false",
            "topmost = true",
            "fullscreen = \"windowed\"",
            "clip = true",
        ] {
            assert!(text.lines().any(|l| l == line), "{line} missing in {text}");
        }
        assert!(!text.contains("InitX") && !text.contains("shader"));
        let (pairs, warnings) = cfg_changes(&[0, 7, 9, 0, 0, 0, 0, 0, 1, 0, 0], &BTreeSet::new());
        assert_eq!(warnings.len(), 2);
        assert!(!pairs.iter().any(|(k, _)| matches!(*k, "display.resolution" | "window.fullscreen" | "window.clip")));
    }
}
