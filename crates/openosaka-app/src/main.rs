//! `openosaka-app`: the game (a window, or headless runs), its settings and diagnostics, and the developer tools.
//!
//! Modules: `cli` (the whole command tree), `config_cmd` (`config show|get|set|reset|explain|path|edit`), `save_cmd`
//! (`save list|show|use|create|copy|rename|delete|export|import`), `doctor`
//! (the environment checks), `report` (`report`: packages a recorded session; the crash report), `import` (one-time
//! content/settings/save import), `mods` (`mod add|build|list`), `mod_dev` (`mod dev`: a mod folder watched, built and
//! played in a window that reopens), `debug` (the developer suite: the MCP server,
//! scenarios, the world thread they share, the reference-profile capture), `simulate`
//! (windowed/headless/capture run, HUD, splash, input, the F12 bug mark),
//! `menu`, `cursor`, `shape` (window menu, cursor and window-shape helpers), `wizard` (the guided setup),
//! `open` (path opening), `png` (PNG encoding and the debug tools' pixel buffer), and `ppm` (capture output).
//! `main` parses the command line, installs the crash hook and dispatches. The launcher and wallpaper launcher are
//! separate binaries. Production dependencies do not include `openosaka-wallpaper` or `openosaka-audio` directly.
//!
//! Cargo features (all on by default): `window` (winit/wgpu window, menu, cursor, shape; off = `play --headless` runs
//! only), `import` (the `import` subcommand), `mods` (the `mod` subcommand; needs `import`), `wallpaper` (the
//! `app.mode = "wallpaper"` plugin launcher), `wizard` (the `setup` command and the guided setup of a bare start; needs
//! `import`),
//! `audio` (sound, in `openosaka-runtime`), `debug` (the `debug` suite: the MCP server over stdio, whose `frame_capture`
//! tool and `debug reference` also need `window`). The `report` subcommand and the crash report are always built.
//! A request for a module the build left out prints a `warning:` line (`compiled_out`); it then continues without
//! the module when it can (`audio.enabled`, `app.mode = "wallpaper"`) and ends with an error when there is nothing to run.
#![expect(
    clippy::print_stdout,
    reason = "a command-line binary: stdout is its output; `debug mcp` writes only JSON-RPC there, checked by tests/it/mcp.rs"
)]
mod cli;
mod config_cmd;
#[cfg(feature = "window")]
mod cursor;
#[cfg(feature = "debug")]
mod debug;
// The command tree remains available when the debug implementation is compiled out.
#[path = "debug/args.rs"]
mod debug_args;
mod doctor;
#[cfg(feature = "window")]
mod exit_ops;
#[cfg(feature = "import")]
mod import;
#[cfg(all(feature = "window", any(feature = "debug", feature = "mods")))]
mod interrupt;
#[cfg(feature = "window")]
mod menu;
#[cfg(feature = "window")]
mod menu_data;
#[cfg(all(feature = "mods", feature = "window"))]
mod mod_dev;
#[cfg(all(feature = "mods", feature = "window"))]
mod mod_project;
#[cfg(feature = "mods")]
mod mods;
#[cfg(feature = "import")]
mod open;
#[cfg(any(feature = "debug", feature = "window"))]
mod png;
#[cfg(feature = "window")]
mod ppm;
mod report;
mod save_cmd;
#[cfg(feature = "window")]
mod shape;
mod simulate;
#[cfg(feature = "window")]
mod stickers;
#[cfg(feature = "wizard")]
mod wizard;
#[cfg(all(windows, any(feature = "window", feature = "wizard")))]
use openosaka_desktop::windows_error;
#[cfg(all(windows, not(any(feature = "window", feature = "wizard"))))]
// A feature-free Windows build still needs to report failures without a console.
#[path = "../../openosaka-desktop/src/windows_error.rs"]
pub mod windows_error;

#[cfg(feature = "wallpaper")]
use std::ffi::OsString;
use std::{error::Error, io, path::PathBuf, process, sync::OnceLock};

use clap::CommandFactory;
use cli::{Cli, Command, ImportArgs, ModCommand, PlayArgs};
use debug_args::{AuditCommand, DebugCommand};
use openosaka_config::{Mode, Overrides, Persistence, Settings, cli::SettingsArgs};
use openosaka_runtime::{diagnostics, journal::JournalSpec, session::Director};

/// The session directory of this run, once its journal exists: where the crash hook writes `crash.json`.
static SESSION_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Exit status of a run that cannot start because the installation is not set up (no imported content).
const EXIT_NOT_SET_UP: i32 = 2;

/// The Cargo features of this binary, for `--version` and `doctor`: `(name, on)`.
const APP_FEATURES: [(&str, bool); 6] = [
    ("window", cfg!(feature = "window")),
    ("import", cfg!(feature = "import")),
    ("mods", cfg!(feature = "mods")),
    ("wallpaper", cfg!(feature = "wallpaper")),
    ("wizard", cfg!(feature = "wizard")),
    ("debug", cfg!(feature = "debug")),
];

/// What this binary was built from.
fn build_info() -> openosaka_runtime::BuildInfo {
    openosaka_runtime::build_info(&APP_FEATURES)
}

/// How a command ends unsuccessfully.
enum AppError {
    /// The installation is not set up (no imported content): exit status 2.
    NotSetUp(String),
    #[cfg(feature = "wizard")]
    /// The user left the guided setup: no error box after the dialog closes.
    Declined(String),
    #[cfg(feature = "wizard")]
    /// The guided setup failed and already showed why in a box: exit status 1, and no second box.
    Shown(String),
    #[cfg(feature = "import")]
    /// Opening paths failed and each failure was already printed: exit status 1.
    Reported,
    /// Any other failure: exit status 1.
    Other(Box<dyn Error>),
}

impl<E: Into<Box<dyn Error>>> From<E> for AppError {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

/// How the program was started: with a command (a terminal, a script) or bare, as a desktop launcher, a double click or the
/// start menu does. Only a bare start opens the guided setup by itself when the game is not imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Launch {
    /// `openosaka <command> ...`, including `openosaka play`.
    Command,
    /// `openosaka` with no command.
    Bare,
}

fn main() {
    // SAFETY: first statement of `main`, before any thread is spawned.
    unsafe { openosaka_runtime::limit_allocator_arenas() };
    // SAFETY: still before any thread is spawned.
    #[cfg(all(feature = "audio", target_os = "linux"))]
    unsafe {
        openosaka_runtime::export_pulse_server()
    };
    let cli = cli::parse();
    diagnostics::install();
    let launch = if cli.command.is_none() { Launch::Bare } else { Launch::Command };
    report::remember(&cli.settings);
    openosaka_runtime::journal::install_crash_hook(&SESSION_DIR, Some(report::on_crash));
    match run(cli, launch) {
        Ok(()) => {}
        Err(AppError::NotSetUp(message)) => {
            write_fatal(format_args!("openosaka: {message}"));
            record_failure(Some(&message));
            show_fatal(launch, &message);
            process::exit(EXIT_NOT_SET_UP);
        }
        #[cfg(feature = "wizard")]
        Err(AppError::Declined(message)) => {
            write_fatal(format_args!("openosaka: {message}"));
            record_failure(Some(&message));
            desktop_error_shown();
            process::exit(if launch == Launch::Bare { EXIT_NOT_SET_UP } else { 1 });
        }
        #[cfg(feature = "import")]
        Err(AppError::Reported) => {
            record_failure(None);
            process::exit(1)
        }
        #[cfg(feature = "wizard")]
        Err(AppError::Shown(message)) => {
            write_fatal(format_args!("openosaka: {message}"));
            record_failure(Some(&message));
            desktop_error_shown();
            process::exit(1);
        }
        Err(AppError::Other(error)) => {
            write_fatal(format_args!("openosaka: {error}"));
            record_failure(Some(&error));
            show_fatal(launch, &error.to_string());
            process::exit(1);
        }
    }
}

/// Tells the Windows launcher that a dialog already explained the failure or the user cancelled it.
#[cfg(feature = "wizard")]
fn desktop_error_shown() {
    #[cfg(windows)]
    if std::env::var_os("OPENOSAKA_DESKTOP_LAUNCH").is_some() {
        write_fatal(format_args!("\u{1e}openosaka-error-shown\u{1e}"));
    }
}

/// Writes a fatal diagnostic even if Windows has an invalid standard error handle.
fn write_fatal(message: std::fmt::Arguments<'_>) {
    use std::io::Write;
    drop(writeln!(std::io::stderr().lock(), "{message}"));
}

#[cfg(windows)]
fn show_fatal(_launch: Launch, message: &str) {
    windows_error::show_if_unavailable(message);
}

/// Retains the existing bare-launch policy on platforms other than Windows.
#[cfg(not(windows))]
fn show_fatal(launch: Launch, message: &str) {
    #[cfg(feature = "wizard")]
    if launch == Launch::Bare {
        wizard::tell(openosaka_desktop::dialogs::Level::Error, message);
    }
    #[cfg(not(feature = "wizard"))]
    let _ = (launch, message);
}

/// The project's `warning:` line for a request that needs a module this build was compiled without.
#[cfg_attr(
    all(
        feature = "debug",
        feature = "import",
        feature = "mods",
        feature = "wallpaper",
        feature = "window",
        feature = "wizard"
    ),
    expect(dead_code, reason = "used only by builds that leave a feature out")
)]
fn compiled_out(feature: &str, request: &str) {
    openosaka_runtime::warning!("startup", "{request} is unavailable: this build has no `{feature}` feature");
}

/// Records that the command ended in failure; `detail` is the text the player is shown.
fn record_failure(detail: Option<&dyn std::fmt::Display>) {
    tracing::debug!(
        target: "openosaka::startup", event = "process.failed", detail = detail.map(tracing::field::display),
        "OpenOsaka could not complete the command"
    );
}

/// Applies the settings to the diagnostics (see [`diagnostics::configure`]).
fn capture_if_enabled(settings: &Settings) {
    diagnostics::configure(settings);
}

/// [`capture_if_enabled`] for a command that has no settings loaded: the existing file is read and none is created.
fn capture_for(args: &SettingsArgs) {
    if let Ok(settings) = args.load_existing(None) {
        capture_if_enabled(&settings);
    }
}

/// The `compiled_out` warning, then the error of a command that has nothing left to run.
#[cfg_attr(
    all(feature = "debug", feature = "import", feature = "mods", feature = "window", feature = "wizard"),
    expect(dead_code, reason = "used only by builds that leave a feature out")
)]
fn nothing_to_run(feature: &str, request: &str) -> AppError {
    compiled_out(feature, request);
    AppError::Other("nothing to run".into())
}

fn run(cli: Cli, launch: Launch) -> Result<(), AppError> {
    let Cli { settings, command } = cli;
    let command = command.unwrap_or_else(|| Command::Play(PlayArgs::default()));
    match command {
        Command::Play(args) => play(&settings, args, launch),
        Command::Setup => setup_command(&settings),
        Command::Open(words) => {
            let paths: Vec<PathBuf> = words.into_iter().map(PathBuf::from).collect();
            open_command(&settings, &paths)
        }
        Command::Import(args) => {
            capture_for(&settings);
            import_command(&settings, args)
        }
        Command::Mod(command) => {
            capture_for(&settings);
            mod_command(&settings, command)
        }
        Command::Config(command) => config_cmd::run(&settings, command),
        Command::Save(command) => save_cmd::run(&settings, command),
        Command::Doctor(args) => doctor::run(&settings, args),
        Command::Report(args) => report::run(&settings, args),
        Command::Completions { shell } => Ok(completions(shell, &mut io::stdout().lock())?),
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

fn completions(shell: clap_complete::Shell, output: &mut dyn io::Write) -> io::Result<()> {
    // Some clap_complete generators also unwrap errors inside their fallible implementation.
    struct Output<'a> {
        writer: &'a mut dyn io::Write,
        error: Option<io::Error>,
    }
    impl io::Write for Output<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.error.is_none()
                && let Err(error) = self.writer.write_all(bytes)
            {
                self.error = Some(error);
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut output = Output { writer: output, error: None };
    clap_complete::generate(shell, &mut Cli::command(), "openosaka", &mut output);
    if output.error.is_none() {
        output.error = output.writer.flush().err();
    }
    match output.error {
        None => Ok(()),
        Some(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Some(error) => Err(error),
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
        DebugCommand::Record(args) => record_command(settings, args),
        DebugCommand::Preview(args) => Ok(debug::preview::run(settings, args)?),
        DebugCommand::Compare(args) => Ok(debug::compare::run(args)?),
        DebugCommand::Guard(args) => Ok(debug::guard::run(settings, args)?),
        DebugCommand::Bench(args) => Ok(debug::bench::run(settings, args)?),
        DebugCommand::Power(args) => Ok(debug::power::run(settings, args)?),
        DebugCommand::Audit(command) => audit_command(settings, command),
        DebugCommand::Rules(command) => Ok(debug::rules::run(settings, command)?),
        DebugCommand::CrashTest => crash_test(settings),
    }
}

/// `openosaka debug ...` in a build without the suite: only the audits' own message remains.
#[cfg(not(feature = "debug"))]
fn debug_command(settings: &SettingsArgs, command: DebugCommand) -> Result<(), AppError> {
    let name = match command {
        DebugCommand::Audit(command) => return audit_command(settings, command),
        DebugCommand::Reference(_) => "reference",
        DebugCommand::Mcp => "mcp",
        DebugCommand::Tools(_) => "tools",
        DebugCommand::Run(_) => "run",
        DebugCommand::Replay(_) => "replay",
        DebugCommand::Trace(_) => "trace",
        DebugCommand::Capture(_) => "capture",
        DebugCommand::Record(_) => "record",
        DebugCommand::Preview(_) => "preview",
        DebugCommand::Compare(_) => "compare",
        DebugCommand::Guard(_) => "guard",
        DebugCommand::Bench(_) => "bench",
        DebugCommand::Power(_) => "power",
        DebugCommand::Rules(_) => "rules",
        DebugCommand::CrashTest => "crash-test",
    };
    Err(nothing_to_run("debug", &format!("the `debug {name}` subcommand")))
}

/// `debug audit transitions|dress|fit|jumps`: the first three are `openosaka_runtime::debug`, which only `debug`
/// reaches; `jumps` draws frames, so it needs `window` too.
fn audit_command(settings: &SettingsArgs, command: AuditCommand) -> Result<(), AppError> {
    #[cfg(not(feature = "debug"))]
    {
        let _ = (settings, command);
        Err(nothing_to_run("debug", "the `debug audit` subcommand"))
    }
    #[cfg(feature = "debug")]
    match command {
        AuditCommand::Transitions(args) => Ok(debug::audit::transitions(settings, *args)?),
        AuditCommand::Dress(args) => Ok(debug::audit::dress(settings, *args)?),
        AuditCommand::Fit(args) => Ok(debug::audit::fit(settings, args)?),
        #[cfg(feature = "window")]
        AuditCommand::Jumps(args) => Ok(debug::jumps::run(settings, *args)?),
        #[cfg(not(feature = "window"))]
        AuditCommand::Jumps(_) => Err(nothing_to_run("window", "the `debug audit jumps` subcommand")),
    }
}

/// Whether the user can answer a question: both the input and the prompt reach a terminal.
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

/// An import writes the settings file itself, so `--set` and `--preset` (which only shape one run) have no meaning in it.
#[cfg(feature = "import")]
fn refuse_run_only_settings(settings: &SettingsArgs) -> Result<(), AppError> {
    if !settings.set.is_empty() || settings.preset.is_some() {
        return Err(
            "import does not take --set or --preset: it writes the settings file itself (see `openosaka config set`)"
                .into(),
        );
    }
    Ok(())
}

fn import_command(settings: &SettingsArgs, args: ImportArgs) -> Result<(), AppError> {
    #[cfg(feature = "import")]
    {
        let mut args = args;
        refuse_run_only_settings(settings)?;
        if args.game.is_none() && args.save.is_none() {
            if !interactive() {
                cli::usage_error("one of --game DIR or --save FILE is required");
            }
            match prompt_game_dir("")? {
                Some(game) => args.game = Some(game),
                None => return Err(AppError::NotSetUp("no original game folder given; nothing imported".to_owned())),
            }
        }
        import::run(&args, settings)?;
        Ok(())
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

/// `debug record`: films a world with the offscreen renderer (needs `window`).
#[cfg(feature = "debug")]
fn record_command(settings: &SettingsArgs, args: debug_args::RecordArgs) -> Result<(), AppError> {
    #[cfg(feature = "window")]
    return Ok(debug::record::run(settings, args)?);
    #[cfg(not(feature = "window"))]
    {
        let _ = (settings, args);
        Err(nothing_to_run("window", "the `debug record` subcommand"))
    }
}

/// `debug reference`: replays the original source fixtures through the GPU renderer (needs `window`).
#[cfg(feature = "debug")]
fn reference_command(settings: &SettingsArgs, args: debug_args::ReferenceArgs) -> Result<(), AppError> {
    #[cfg(feature = "window")]
    {
        let settings = settings.load_existing(Some(Mode::Window))?;
        let (content, backend) = (settings.content_path(), settings.graphics.backend);
        let sample = debug::reference::Sample::parse(&args.sample)?;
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
        Ok(debug::reference::run(&content, sample, &args.capture_dir, backend)?)
    }
    #[cfg(not(feature = "window"))]
    {
        let _ = (settings, args);
        Err(nothing_to_run("window", "the reference-capture tool"))
    }
}

/// The imported content directory of a run. Without one, a terminal is asked for the original game folder and the
/// import runs before the game starts; otherwise the run ends as "not set up" with the import hint.
fn content_dir(args: &SettingsArgs, settings: &mut Settings, launch: Launch) -> Result<PathBuf, AppError> {
    let missing = match settings.content_dir() {
        Ok(dir) => return Ok(dir),
        Err(error) => error.to_string(),
    };
    let hint = format!("{missing}\nRun: openosaka import --game <original-game-dir>");
    // A bare start (a launcher, a double click) opens the guided setup. If its dialogs cannot appear or the user
    // leaves, a terminal still gets the question below.
    #[cfg(feature = "wizard")]
    if launch == Launch::Bare
        && let Some(outcome) = wizard::guided(args, None, true)
    {
        match outcome {
            wizard::Outcome::Imported => {
                *settings = args.load(Some(Mode::Window))?;
                return settings.content_dir().map_err(|error| AppError::NotSetUp(error.to_string()));
            }
            wizard::Outcome::Failed(message) => return Err(AppError::Shown(message)),
            wizard::Outcome::Cancelled if !interactive() => {
                return Err(AppError::Declined(format!(
                    "{hint}\nThe setup was cancelled. Run `openosaka setup` to try again; if no dialog appeared, install `zenity`."
                )));
            }
            wizard::Outcome::Cancelled => {}
        }
    }
    let _ = launch;
    #[cfg(feature = "import")]
    if interactive() {
        let preamble = format!("Imported content not found at {}.\n", settings.content_path().display());
        let Some(game) = prompt_game_dir(&preamble)? else { return Err(AppError::NotSetUp(hint)) };
        import::run(&ImportArgs { game: Some(game), ..ImportArgs::default() }, args)?;
        *settings = args.load(Some(Mode::Window))?;
        return settings.content_dir().map_err(|error| AppError::NotSetUp(error.to_string()));
    }
    let _ = args;
    Err(AppError::NotSetUp(hint))
}

/// `openosaka PATH...`: opens what was handed to the program (dropped on its icon, "Open with"): the original game, a
/// mod or a saved game of the original.
fn open_command(settings: &SettingsArgs, paths: &[PathBuf]) -> Result<(), AppError> {
    #[cfg(feature = "import")]
    {
        refuse_run_only_settings(settings)?;
        if open::run(settings, paths) { Ok(()) } else { Err(AppError::Reported) }
    }
    #[cfg(not(feature = "import"))]
    {
        let _ = (settings, paths);
        Err(nothing_to_run("import", "opening a path"))
    }
}

/// `openosaka setup`: the guided setup, on demand.
fn setup_command(settings: &SettingsArgs) -> Result<(), AppError> {
    #[cfg(feature = "wizard")]
    {
        match wizard::guided(settings, None, false) {
            Some(wizard::Outcome::Imported) => Ok(()),
            Some(wizard::Outcome::Cancelled) => Err(AppError::Declined(
                "the setup was cancelled and nothing was imported; if no dialog appeared, install `zenity` or run: openosaka import --game <original-game-dir>".into(),
            )),
            Some(wizard::Outcome::Failed(message)) => Err(AppError::Shown(message)),
            None => Err("there is no graphical session to show the setup in; run: openosaka import --game <original-game-dir>".into()),
        }
    }
    #[cfg(not(feature = "wizard"))]
    {
        let _ = settings;
        Err(nothing_to_run("wizard", "the `setup` command"))
    }
}

fn play(settings_args: &SettingsArgs, args: PlayArgs, launch: Launch) -> Result<(), AppError> {
    let PlayArgs {
        seed,
        world_seconds,
        persistence: persistence_args,
        developer,
        sysfs_root,
        restart_report,
        check_gpu,
        close_with_stdin,
    } = args;
    if check_gpu {
        #[cfg(feature = "window")]
        simulate::gpu_check::run(&settings_args.load_existing(Some(Mode::Window))?);
        #[cfg(not(feature = "window"))]
        return Err(nothing_to_run("window", "`play --check-gpu`"));
    }
    let notices = restart_report.map(|file| read_restart_report(&file)).unwrap_or_default();
    let (capture, clicks) = match (developer.capture(), developer.clicks()) {
        (Ok(capture), Ok(clicks)) => (capture, clicks),
        (Err(message), _) | (_, Err(message)) => cli::usage_error(message),
    };
    let _span = tracing::info_span!(target: "openosaka::startup", "startup").entered();
    let mut settings_args = settings_args.clone();
    // `mod dev` reads stdin's end: its terminal is for build results, not for the calls of every loop.
    let scenario = developer
        .scenario
        .as_deref()
        .map(|file| scenario_play(&mut settings_args, file, developer.repeat_scenario, !close_with_stdin));
    let scenario = scenario.transpose()?;
    let settings_args = &settings_args;
    let mut settings = settings_args.load(Some(Mode::Window))?;
    if scenario.is_some() && settings.game.pacing != openosaka_config::Pacing::Modern {
        return Err("--scenario needs the modern game clock: add --set game.pacing=modern".into());
    }
    let headless_passes = developer.headless;
    // The plugin records its own run: a wallpaper handoff opens a capture here only when it fails.
    let wallpaper_handoff = cfg!(feature = "wallpaper") && settings.mode == Mode::Wallpaper;
    if !wallpaper_handoff {
        capture_if_enabled(&settings);
    }
    tracing::debug!(
        target: "openosaka::startup", event = "startup.settings",
        mode = ?settings.mode, headless = headless_passes.is_some(),
        "Settings loaded"
    );
    // The profile is resolved first: a bad persistence request ends the run before any content or profile is touched.
    let resolve = |settings: &Settings| {
        settings.persistence(
            &persistence_args,
            headless_passes.is_some() || capture.is_some(),
            openosaka_config::host_env,
            openosaka_config::IS_WINDOWS,
        )
    };
    if settings.mode == Mode::Wallpaper {
        #[cfg(feature = "wallpaper")]
        {
            let handoff = (|| -> Result<(), AppError> {
                resolve(&settings)?;
                if developer.any() || world_seconds.is_some() {
                    return Err("--headless, --capture, --click, --scenario and --world-seconds are window-only and cannot be used with app.mode = \"wallpaper\"".into());
                }
                content_dir(settings_args, &mut settings, launch)?;
                run_wallpaper_plugin(&openosaka_config::cli::frontend_args(
                    settings_args,
                    seed,
                    &persistence_args,
                    sysfs_root.as_deref(),
                ))
            })();
            if handoff.is_err() {
                capture_if_enabled(&settings);
                tracing::debug!(
                    target: "openosaka::startup", event = "wallpaper.handoff_failed",
                    "The wallpaper plugin could not be started"
                );
            }
            return handoff;
        }
        #[cfg(not(feature = "wallpaper"))]
        compiled_out("wallpaper", "app.mode = \"wallpaper\" (running as an ordinary window instead)");
    }
    // A scenario names its own save, so that watching it never writes the player's.
    let persistence = match &scenario {
        Some(scenario) => scenario.persistence.clone(),
        None => resolve(&settings)?,
    };
    let content = content_dir(settings_args, &mut settings, launch)?;
    let overrides: Overrides = settings_args.overrides();
    let frontend = match (headless_passes, &capture) {
        (Some(_), _) => "headless",
        (None, Some(_)) => "capture",
        (None, None) => "window",
    };
    // A journal could not replay the calls a scenario makes.
    let journal =
        scenario.is_none().then(|| JournalSpec::for_play(frontend, build_info(), &settings, &overrides)).flatten();
    if let Some(journal) = &journal {
        // Set once per process: nothing else sets it before this point.
        drop(SESSION_DIR.set(journal.dir.clone()));
    }
    #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
    let wallpaper = if cfg!(feature = "wallpaper")
        && settings.tray
        && settings.game.pacing == openosaka_config::Pacing::Modern
        && !developer.any()
        && !close_with_stdin
        && world_seconds.is_none()
    {
        openosaka_desktop::handoff::companion("openosaka-wallpaper").map(|mut command| {
            command.args(openosaka_config::cli::switch_args(
                settings_args,
                &content,
                seed,
                persistence.as_ref(),
                sysfs_root.as_deref(),
                Mode::Wallpaper,
            ));
            command
        })
    } else {
        None
    };
    // Restart now: this executable again, on the settings the menu just changed, once the queued operations ran.
    #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
    // A window `mod dev` opened is its to reopen: another process started from it would outlive it.
    let restart = (!developer.any() && world_seconds.is_none() && !close_with_stdin)
        .then(|| std::env::current_exe().ok())
        .flatten()
        .map(|executable| {
            let mut command = process::Command::new(executable);
            command.arg("play").args(openosaka_config::cli::restart_args(
                settings_args,
                &persistence_args,
                seed,
                sysfs_root.as_deref(),
            ));
            command
        });
    // Only on Windows was a driver seen to crash as the GPU starts. A scripted run takes the settings as they are.
    #[cfg(feature = "window")]
    let gpu_check =
        (cfg!(windows) && !developer.any()).then(|| simulate::gpu_check::find(settings_args, &settings)).transpose()?;
    let options = simulate::Options {
        content,
        seed: scenario.as_ref().map(|scenario| scenario.seed).or(seed).or(settings.game.seed),
        #[cfg(feature = "window")]
        gpu_check,
        fit: settings.fit,
        headless_passes,
        capture,
        world_seconds: scenario.as_ref().map_or(world_seconds, |scenario| scenario.start_time),
        date: scenario.as_ref().map(|scenario| scenario.date),
        pacing: settings.game.pacing,
        visual: settings.visual,
        clicks,
        size: settings.window.size,
        fullscreen: settings.window.fullscreen,
        present_mode: settings.frame.present_mode,
        max_fps: settings.frame.max_fps,
        sysfs_root,
        audio: settings.audio.enabled,
        volume: settings.audio.volume,
        persistence,
        overrides,
        settings: settings.clone(),
        journal,
        #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
        wallpaper,
        #[cfg(all(feature = "window", any(target_os = "linux", windows)))]
        restart,
        notices,
        director: scenario.map(|scenario| scenario.director),
        close_with_stdin,
    };
    if headless_passes.is_some() {
        println!("{}", settings.describe());
    }
    Ok(simulate::run(options)?)
}

/// What `play --scenario` changes about an ordinary run.
struct ScenarioPlay {
    seed: u32,
    start_time: Option<f32>,
    date: openosaka_runtime::session::Date,
    persistence: Option<Persistence>,
    director: Box<dyn Director>,
}

/// Loads the scenario of `play --scenario` and adds to `settings_args` what its world needs: the settings of a debug
/// session, on the canvas the scenario names. As overrides of this run they survive a reload of the settings file.
#[cfg(all(feature = "debug", feature = "window"))]
fn scenario_play(
    settings_args: &mut SettingsArgs,
    file: &std::path::Path,
    repeat: bool,
    echo: bool,
) -> Result<ScenarioPlay, AppError> {
    let live = debug::live::Live::load(file, repeat)?;
    settings_args.set.extend(
        [("display.resolution", live.resolution), ("game.autobuy", "false"), ("game.initialize", "false")]
            .map(|(key, value)| (key.to_owned(), value.to_owned())),
    );
    Ok(ScenarioPlay {
        seed: live.seed,
        start_time: live.start_time,
        date: live.date,
        persistence: live.profile.clone().map(|dir| Persistence::new(dir, openosaka_config::SaveName::default())),
        director: live.director(echo),
    })
}

#[cfg(not(all(feature = "debug", feature = "window")))]
fn scenario_play(_: &mut SettingsArgs, _: &std::path::Path, _: bool, _: bool) -> Result<ScenarioPlay, AppError> {
    let feature = if cfg!(feature = "debug") { "window" } else { "debug" };
    Err(nothing_to_run(feature, "`play --scenario`"))
}

/// The failure lines a restarting run left in `file`; the file is removed. Each line is shown as a warning.
fn read_restart_report(file: &std::path::Path) -> Vec<String> {
    let lines = std::fs::read_to_string(file)
        .map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .unwrap_or_default();
    drop(std::fs::remove_file(file));
    for line in &lines {
        openosaka_runtime::warning!("window", "{line}");
    }
    lines
}

/// `debug crash-test`: starts a session journal with no world and panics, to try the crash report.
#[cfg(feature = "debug")]
#[expect(clippy::panic, reason = "the command exists to panic: it tests the crash hook")]
fn crash_test(settings_args: &SettingsArgs) -> Result<(), AppError> {
    let settings = settings_args.load_existing(Some(Mode::Window))?;
    let spec = JournalSpec::for_play("crash-test", build_info(), &settings, &settings_args.overrides())
        .ok_or("the session journal is off (debug.journal = false, or there is no state directory)")?;
    drop(SESSION_DIR.set(spec.dir.clone()));
    let _journal = openosaka_runtime::journal::Journal::create(&spec.dir, &spec.header, None)?;
    panic!("crash-test: deliberate panic");
}

/// `app.mode = "wallpaper"`: the wallpaper frontend is the optional `openosaka-wallpaper` executable installed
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
    #[cfg(windows)]
    if std::env::var_os("OPENOSAKA_DESKTOP_LAUNCH").is_some() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completions_write_complete_scripts_and_report_io_errors() {
        use clap::ValueEnum;

        struct Failed(io::ErrorKind);
        impl io::Write for Failed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        struct FlushFailed(io::ErrorKind);
        impl io::Write for FlushFailed {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(self.0.into())
            }
        }

        for &shell in clap_complete::Shell::value_variants() {
            let mut expected = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "openosaka", &mut expected);
            let mut actual = Vec::new();
            completions(shell, &mut actual).unwrap();
            assert!(!actual.is_empty(), "{shell:?}");
            assert_eq!(actual, expected, "{shell:?}");
            assert!(completions(shell, &mut Failed(io::ErrorKind::BrokenPipe)).is_ok(), "{shell:?}");
            assert!(completions(shell, &mut FlushFailed(io::ErrorKind::BrokenPipe)).is_ok(), "{shell:?}");
            assert_eq!(
                completions(shell, &mut FlushFailed(io::ErrorKind::PermissionDenied)).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied,
                "{shell:?}"
            );
            assert_eq!(
                completions(shell, &mut Failed(io::ErrorKind::PermissionDenied)).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied,
                "{shell:?}"
            );
        }
    }
}
