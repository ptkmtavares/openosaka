//! `openosaka-app`: the game (a window, or headless runs), its settings and diagnostics, and the developer tools.
//!
//! Modules: `cli` (the whole command tree), `config_cmd` (`config show|get|set|reset|explain|path|edit`), `doctor`
//! (the environment checks), `report` (`report`: packages a recorded session; the crash report), `import` (one-time
//! content/settings/save import), `mods` (`mod add|build|list`), `debug` (the developer suite: the MCP server,
//! scenarios, the world thread they share), `simulate`
//! (windowed/headless/capture run, HUD, splash, input, the F12 bug mark), `reference` (reference-profile capture),
//! `menu`, `cursor`, `shape` (window menu, cursor and window-shape helpers), `png` (PNG encoding and the `debug` tools'
//! pixel buffer). `main` parses the command line,
//! installs the crash hook and dispatches.
//! Must not depend on `openosaka-wallpaper` (it launches that executable as an optional plugin) or `openosaka-audio` directly.
//!
//! Cargo features (all on by default): `window` (winit/wgpu window, menu, cursor, shape; off = `play --headless` runs
//! only), `import` (the `import` subcommand), `mods` (the `mod` subcommand; needs `import`), `reference` (the
//! `debug reference` capture tool; needs `window`), `wallpaper` (the `display.mode = "wallpaper"` plugin launcher),
//! `audio` (sound, in `openosaka-runtime`), `debug` (the `debug` suite: the MCP server over stdio, whose `frame_capture`
//! tool also needs `window`; it includes `report`), `report` (the `report` subcommand and the crash report).
//! A request for a module the build left out prints a `warning:` line (`compiled_out`); it then continues without
//! the module when it can (`audio.enabled`, `display.mode = "wallpaper"`) and ends with an error when there is nothing to run.
#![expect(
    clippy::print_stdout,
    reason = "a command-line binary: stdout is its output; `debug mcp` writes only JSON-RPC there, checked by tests/mcp.rs"
)]
mod cli;
mod config_cmd;
#[cfg(feature = "window")]
mod cursor;
#[cfg(feature = "debug")]
mod debug;
mod doctor;
#[cfg(feature = "import")]
mod import;
#[cfg(feature = "window")]
mod menu;
#[cfg(feature = "mods")]
mod mods;
#[cfg(any(feature = "debug", all(feature = "report", feature = "window")))]
mod png;
#[cfg(feature = "window")]
mod ppm;
#[cfg(feature = "reference")]
mod reference;
#[cfg(feature = "report")]
mod report;
#[cfg(feature = "window")]
mod shape;
mod simulate;

#[cfg(feature = "wallpaper")]
use std::ffi::OsString;
use std::{error::Error, io, path::PathBuf, process, sync::OnceLock};

use clap::CommandFactory;
use cli::{Cli, Command, DebugCommand, ImportArgs, ModCommand, PlayArgs, ReferenceArgs};
use openosaka_config::{Mode, Overrides, Settings, cli::SettingsArgs};
use openosaka_runtime::journal::JournalSpec;

/// The session directory of this run, once its journal exists: where the crash hook writes `crash.json`.
static SESSION_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Exit status of a run that cannot start because the installation is not set up (no imported content).
const EXIT_NOT_SET_UP: i32 = 2;

/// The Cargo features of this binary, for `--version` and `doctor`: `(name, on)`.
const APP_FEATURES: [(&str, bool); 7] = [
    ("window", cfg!(feature = "window")),
    ("import", cfg!(feature = "import")),
    ("mods", cfg!(feature = "mods")),
    ("reference", cfg!(feature = "reference")),
    ("wallpaper", cfg!(feature = "wallpaper")),
    ("debug", cfg!(feature = "debug")),
    ("report", cfg!(feature = "report")),
];

/// What this binary was built from.
fn build_info() -> openosaka_runtime::BuildInfo {
    openosaka_runtime::build_info(&APP_FEATURES)
}

/// How a command ends unsuccessfully.
enum AppError {
    /// The installation is not set up (no imported content): exit status 2.
    NotSetUp(String),
    /// Any other failure: exit status 1.
    Other(Box<dyn Error>),
}

impl<E: Into<Box<dyn Error>>> From<E> for AppError {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

fn main() {
    // SAFETY: first statement of `main`, before any thread is spawned.
    #[cfg(all(feature = "audio", target_os = "linux"))]
    unsafe {
        openosaka_runtime::export_pulse_server()
    };
    let cli = cli::parse();
    #[cfg(feature = "report")]
    {
        report::remember(&cli.settings);
        openosaka_runtime::journal::install_crash_hook(&SESSION_DIR, Some(report::on_crash));
    }
    #[cfg(not(feature = "report"))]
    openosaka_runtime::journal::install_crash_hook(&SESSION_DIR, Some(crashed_without_report));
    match run(cli) {
        Ok(()) => {}
        Err(AppError::NotSetUp(message)) => {
            eprintln!("openosaka: {message}");
            process::exit(EXIT_NOT_SET_UP);
        }
        Err(AppError::Other(error)) => {
            eprintln!("openosaka: {error}");
            process::exit(1);
        }
    }
}

/// The project's `warning:` line for a request that needs a module this build was compiled without.
#[cfg_attr(
    all(
        feature = "debug",
        feature = "import",
        feature = "mods",
        feature = "modern-physics",
        feature = "modern-visuals",
        feature = "reference",
        feature = "report",
        feature = "wallpaper",
        feature = "window"
    ),
    expect(dead_code, reason = "used only by builds that leave a feature out")
)]
fn compiled_out(feature: &str, request: &str) {
    eprintln!("warning: {request} is unavailable: this build has no `{feature}` feature");
}

/// The `compiled_out` warning, then the error of a command that has nothing left to run.
#[cfg_attr(
    all(
        feature = "debug",
        feature = "import",
        feature = "mods",
        feature = "modern-physics",
        feature = "modern-visuals",
        feature = "reference",
        feature = "report"
    ),
    expect(dead_code, reason = "used only by builds that leave a feature out")
)]
fn nothing_to_run(feature: &str, request: &str) -> AppError {
    compiled_out(feature, request);
    AppError::Other("nothing to run".into())
}

/// What a build without the `report` feature says after a crash: the session is on disk, but this build cannot zip it.
#[cfg(not(feature = "report"))]
fn crashed_without_report(session: &std::path::Path) {
    eprintln!(
        "openosaka crashed; the session journal is in {} (this build has no `report` feature to package it)",
        session.display()
    );
}

fn run(cli: Cli) -> Result<(), AppError> {
    let Cli { settings, command } = cli;
    match command.unwrap_or_else(|| Command::Play(PlayArgs::default())) {
        Command::Play(args) => play(&settings, args),
        Command::Import(args) => import_command(&settings, args),
        Command::Mod(command) => mod_command(&settings, command),
        Command::Config(command) => config_cmd::run(&settings, command),
        Command::Doctor(args) => doctor::run(&settings, args),
        Command::Report(args) => {
            #[cfg(feature = "report")]
            return report::run(&settings, args);
            #[cfg(not(feature = "report"))]
            {
                let _ = args;
                Err(nothing_to_run("report", "the `report` subcommand"))
            }
        }
        Command::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "openosaka", &mut io::stdout());
            Ok(())
        }
        Command::Debug { command: None } => {
            #[cfg(feature = "debug")]
            print!("{}", debug::DEBUG_GUIDE);
            // Without the suite there is no guide to give: the subcommands that remain are in the help.
            #[cfg(not(feature = "debug"))]
            {
                let mut command = Cli::command();
                command.build();
                if let Some(debug) = command.find_subcommand_mut("debug") {
                    debug.print_help()?;
                }
            }
            Ok(())
        }
        Command::Debug { command: Some(command) } => debug_command(&settings, command),
    }
}

/// `openosaka debug ...`: the developer suite.
#[cfg(feature = "debug")]
fn debug_command(settings: &SettingsArgs, command: DebugCommand) -> Result<(), AppError> {
    match command {
        DebugCommand::Mcp => Ok(debug::mcp::run(settings)?),
        DebugCommand::Reference(args) => reference_command(settings, args),
        DebugCommand::Tools(args) => Ok(debug::tools::list(args.json)?),
        DebugCommand::Run(args) => Ok(debug::scenario::run(settings, args)?),
        DebugCommand::Replay(args) => Ok(debug::replay::run(settings, args)?),
        DebugCommand::Trace(args) => Ok(debug::trace::run(settings, args)?),
        DebugCommand::Capture(args) => Ok(debug::capture::run(settings, args)?),
        DebugCommand::Compare(args) => Ok(debug::compare::run(args)?),
        DebugCommand::Bench(args) => Ok(debug::bench::run(settings, args)?),
        DebugCommand::Audit(command) => audit_command(settings, command),
        DebugCommand::CrashTest => crash_test(settings),
    }
}

/// `openosaka debug ...` in a build without the suite: only `reference` and the audits' own message remain.
#[cfg(not(feature = "debug"))]
fn debug_command(settings: &SettingsArgs, command: DebugCommand) -> Result<(), AppError> {
    let name = match command {
        DebugCommand::Reference(args) => return reference_command(settings, args),
        DebugCommand::Audit(command) => return audit_command(settings, command),
        DebugCommand::Mcp => "mcp",
        DebugCommand::Tools(_) => "tools",
        DebugCommand::Run(_) => "run",
        DebugCommand::Replay(_) => "replay",
        DebugCommand::Trace(_) => "trace",
        DebugCommand::Capture(_) => "capture",
        DebugCommand::Compare(_) => "compare",
        DebugCommand::Bench(_) => "bench",
        DebugCommand::CrashTest => "crash-test",
    };
    Err(nothing_to_run("debug", &format!("the `debug {name}` subcommand")))
}

/// `debug audit transitions|dress`: the audits live in `openosaka-runtime` behind its `audit` feature, which `debug` turns on.
/// The transition audit needs `modern-visuals` and the dress audit `modern-physics` too; without them the request is
/// reported as compiled out.
fn audit_command(settings: &SettingsArgs, command: cli::AuditCommand) -> Result<(), AppError> {
    #[cfg(not(feature = "debug"))]
    {
        let _ = (settings, command);
        Err(nothing_to_run("debug", "the `debug audit` subcommand"))
    }
    #[cfg(feature = "debug")]
    match command {
        cli::AuditCommand::Transitions(args) => {
            #[cfg(feature = "modern-visuals")]
            return Ok(debug::audit::transitions(settings, *args)?);
            #[cfg(not(feature = "modern-visuals"))]
            {
                let _ = (settings, args);
                Err(nothing_to_run("modern-visuals", "the `debug audit transitions` subcommand"))
            }
        }
        cli::AuditCommand::Dress(args) => {
            #[cfg(all(feature = "modern-visuals", feature = "modern-physics"))]
            return Ok(debug::audit::dress(settings, *args)?);
            #[cfg(not(all(feature = "modern-visuals", feature = "modern-physics")))]
            {
                let _ = (settings, args);
                Err(nothing_to_run("modern-physics", "the `debug audit dress` subcommand"))
            }
        }
    }
}

/// Whether the user can answer a question: both the input and the prompt reach a terminal.
#[cfg(feature = "import")]
fn interactive() -> bool {
    use io::IsTerminal;
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Asks for the folder of the original game on stderr and reads one line from stdin; `None` when the line is empty.
#[cfg(feature = "import")]
fn prompt_game_dir(preamble: &str) -> io::Result<Option<PathBuf>> {
    use std::io::Write;
    eprint!("{preamble}Path to the original game folder (empty to cancel): ");
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let line = line.trim();
    Ok((!line.is_empty()).then(|| PathBuf::from(line)))
}

fn import_command(settings: &SettingsArgs, args: ImportArgs) -> Result<(), AppError> {
    #[cfg(feature = "import")]
    {
        let mut args = args;
        if !settings.set.is_empty() {
            return Err(
                "import does not take --set: it writes the settings file itself (see `openosaka config set`)".into()
            );
        }
        if args.game.is_none() && args.save.is_none() {
            if !interactive() {
                cli::usage_error("one of --game DIR or --save FILE is required");
            }
            match prompt_game_dir("")? {
                Some(game) => args.game = Some(game),
                None => return Err(AppError::NotSetUp("no original game folder given; nothing imported".to_owned())),
            }
        }
        Ok(import::run(&args, settings)?)
    }
    #[cfg(not(feature = "import"))]
    {
        let _ = (settings, args);
        Err(nothing_to_run("import", "the `import` subcommand"))
    }
}

fn mod_command(settings: &SettingsArgs, command: ModCommand) -> Result<(), AppError> {
    #[cfg(feature = "mods")]
    return Ok(mods::run(settings, command)?);
    #[cfg(not(feature = "mods"))]
    {
        let _ = (settings, command);
        Err(nothing_to_run("mods", "the `mod` subcommand"))
    }
}

/// `debug reference`: replays the original source fixtures through the GPU renderer.
fn reference_command(settings: &SettingsArgs, args: ReferenceArgs) -> Result<(), AppError> {
    #[cfg(feature = "reference")]
    {
        let settings = settings.load_existing()?;
        let (content, backend) = (settings.content_path(), settings.backend);
        let sample = reference::Sample::parse(&args.sample)?;
        match std::fs::symlink_metadata(&args.capture_dir) {
            Ok(_) => {
                return Err(format!("capture directory already exists: {}", args.capture_dir.display()).into());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("checking capture directory {}: {error}", args.capture_dir.display()),
                )
                .into());
            }
        }
        Ok(reference::run(&content, sample, &args.capture_dir, backend)?)
    }
    #[cfg(not(feature = "reference"))]
    {
        let _ = (settings, args);
        Err(nothing_to_run("reference", "the reference-capture tool"))
    }
}

/// The imported content directory of a run. Without one, a terminal is asked for the original game folder and the
/// import runs before the game starts; otherwise the run ends as "not set up" with the import hint.
fn content_dir(args: &SettingsArgs, settings: &mut Settings) -> Result<PathBuf, AppError> {
    let missing = match settings.content_dir() {
        Ok(dir) => return Ok(dir),
        Err(message) => message,
    };
    let hint = format!("{missing}\nRun: openosaka import --game <original-game-dir>");
    #[cfg(feature = "import")]
    if interactive() {
        let preamble = format!("Imported content not found at {}.\n", settings.content_path().display());
        let Some(game) = prompt_game_dir(&preamble)? else { return Err(AppError::NotSetUp(hint)) };
        import::run(&ImportArgs { game: Some(game), ..ImportArgs::default() }, args)?;
        *settings = args.load()?;
        return settings.content_dir().map_err(AppError::NotSetUp);
    }
    let _ = args;
    Err(AppError::NotSetUp(hint))
}

fn play(settings_args: &SettingsArgs, args: PlayArgs) -> Result<(), AppError> {
    let PlayArgs { seed, world_seconds, persistence: persistence_args, developer } = args;
    let (capture, clicks) = match (developer.capture(), developer.clicks()) {
        (Ok(capture), Ok(clicks)) => (capture, clicks),
        (Err(message), _) | (_, Err(message)) => cli::usage_error(message),
    };
    // Read before `load`, which creates the new file and silences it.
    let old_format = old_format_warning(settings_args);
    let mut settings = settings_args.load()?;
    // The profile is resolved first: a bad persistence request ends the run before any content or profile is touched.
    let headless_passes = developer.headless;
    let persistence = settings.persistence(
        persistence_args.clone().into_cli(),
        headless_passes.is_some() || capture.is_some(),
        |key| std::env::var_os(key),
        cfg!(windows),
    )?;
    if settings.mode == Mode::Wallpaper {
        #[cfg(feature = "wallpaper")]
        {
            if developer.any() || world_seconds.is_some() {
                return Err("--headless, --capture, --click and --world-seconds are window-only and cannot be used with display.mode = \"wallpaper\"".into());
            }
            content_dir(settings_args, &mut settings)?;
            return run_wallpaper_plugin(&wallpaper_args(settings_args, seed, &persistence_args));
        }
        #[cfg(not(feature = "wallpaper"))]
        compiled_out("wallpaper", "display.mode = \"wallpaper\" (running as an ordinary window instead)");
    }
    let content = content_dir(settings_args, &mut settings)?;
    let overrides: Overrides = settings_args.overrides();
    let mut warnings: Vec<String> = old_format.into_iter().collect();
    warnings.extend(openosaka_runtime::warn_compiled_out(&settings));
    let frontend = match (headless_passes, &capture) {
        (Some(_), _) => "headless",
        (None, Some(_)) => "capture",
        (None, None) => "window",
    };
    let journal = JournalSpec::for_play(frontend, build_info(), &settings, &overrides, warnings);
    if let Some(journal) = &journal {
        // Set once per process: nothing else sets it before this point.
        drop(SESSION_DIR.set(journal.dir.clone()));
    }
    let options = simulate::Options {
        content,
        seed: seed.or(settings.seed),
        backend: settings.backend,
        fit: settings.fit,
        headless_passes,
        capture,
        world_seconds,
        pacing: settings.pacing,
        visual: settings.visual,
        clicks,
        size: settings.size,
        fullscreen: settings.fullscreen,
        vsync: settings.vsync,
        max_fps: settings.max_fps,
        audio: settings.audio,
        volume: settings.volume,
        persistence,
        overrides,
        settings: settings.clone(),
        journal,
    };
    println!("{}", settings.describe());
    Ok(simulate::run(options)?)
}

/// The old-settings-format warning that loading the settings is about to print (the default file is created by the
/// load, which silences it afterwards).
fn old_format_warning(args: &SettingsArgs) -> Option<String> {
    if args.config.is_some() {
        return None;
    }
    let path = openosaka_config::default_path(|key| std::env::var_os(key), cfg!(windows))?;
    openosaka_config::old_format_warning(&path)
}

/// `debug crash-test`: starts a session journal with no world and panics, to try the crash report.
#[cfg(feature = "debug")]
#[expect(clippy::panic, reason = "the command exists to panic: it tests the crash hook")]
fn crash_test(settings_args: &SettingsArgs) -> Result<(), AppError> {
    let settings = settings_args.load_existing()?;
    let spec = JournalSpec::for_play("crash-test", build_info(), &settings, &settings_args.overrides(), Vec::new())
        .ok_or("the session journal is off (debug.journal = false, or there is no state directory)")?;
    drop(SESSION_DIR.set(spec.dir.clone()));
    let _journal = openosaka_runtime::journal::Journal::create(&spec.dir, &spec.header, None)?;
    panic!("crash-test: deliberate panic");
}

/// The command line the wallpaper plugin receives: the same settings and profile options, none of the window-only ones.
#[cfg(feature = "wallpaper")]
fn wallpaper_args(
    settings: &SettingsArgs,
    seed: Option<u32>,
    persistence: &openosaka_config::cli::PersistenceArgs,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    if let Some(config) = &settings.config {
        args.extend(["--config".into(), config.into()]);
    }
    if let Some(content) = &settings.content {
        args.extend(["--content".into(), content.into()]);
    }
    for (key, value) in &settings.set {
        args.extend(["--set".into(), format!("{key}={value}").into()]);
    }
    if let Some(seed) = seed {
        args.extend(["--seed".into(), seed.to_string().into()]);
    }
    if let Some(on) = persistence.persistence {
        args.extend(["--persistence".into(), if on { "on" } else { "off" }.into()]);
    }
    if let Some(dir) = &persistence.save_dir {
        args.extend(["--save-dir".into(), dir.into()]);
    }
    if persistence.recover_backup {
        args.push("--recover-backup".into());
    }
    args
}

/// `display.mode = "wallpaper"`: the wallpaper frontend is the optional `openosaka-wallpaper` executable installed
/// next to this one. It receives the same settings and profile options. On Unix the plugin replaces this
/// process (native PID, signals and exit status); on Windows it is spawned and its status is ours.
#[cfg(feature = "wallpaper")]
fn run_wallpaper_plugin(args: &[OsString]) -> Result<(), AppError> {
    let name = format!("openosaka-wallpaper{}", std::env::consts::EXE_SUFFIX);
    let plugin = std::env::current_exe()?
        .parent()
        .map(|directory| directory.join(&name))
        .filter(|path| path.is_file())
        .ok_or_else(|| {
            format!("wallpaper mode requires the optional {name} plugin, which is not installed next to openosaka")
        })?;
    let mut command = process::Command::new(&plugin);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // `exec` only returns on failure.
        Err(format!("starting {}: {}", plugin.display(), command.exec()).into())
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(|error| format!("starting {}: {error}", plugin.display()))?;
        process::exit(status.code().unwrap_or(1));
    }
}
