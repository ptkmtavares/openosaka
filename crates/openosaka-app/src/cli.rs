//! The whole `openosaka-app` command tree (clap derive). Every command is always present; a build that left the feature
//! out answers with the `compiled_out` warning (see `main`). Help texts are written for the people who play the game;
//! the developer commands live under `openosaka debug`.
#![expect(
    dead_code,
    reason = "the tree is complete in every build, including arguments of commands whose feature is compiled out"
)]

use std::{ffi::OsString, path::PathBuf, sync::LazyLock};

use clap::{ArgAction, ArgGroup, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use openosaka_config::{
    Mode, SaveName,
    cli::{PersistenceArgs, SettingsArgs},
};
use openosaka_runtime::DAY_SECONDS;

use crate::debug_args::DebugCommand;

/// The `--version` text, built once at startup (clap keeps `&'static str`).
static LONG_VERSION: LazyLock<String> = LazyLock::new(|| crate::build_info().long_version());

/// OpenOsaka: play the game, configure it and diagnose problems. Without a command it plays the game.
#[derive(Parser, Debug)]
#[command(
    name = "openosaka",
    about = "OpenOsaka: play the game, change its settings and find out what is wrong",
    after_help = "Without a command the game starts (the same as `openosaka play`).\n\
                  The first run asks for the original game (a dialog, or a prompt in a terminal) and converts it (`openosaka import`).\n\
                  `openosaka PATH...` opens folders and files: the original game (a folder), a mod (a folder or .zip \
                  with mod.toml) or a saved game (tsu_han.dat); dropping them on the program's icon does the same. Options go \
                  before the paths, and a path named like a command is written `./name`.\n\
                  Settings live in a TOML file: `openosaka config explain` lists every setting, `openosaka config set KEY VALUE` changes one."
)]
pub(crate) struct Cli {
    #[command(flatten)]
    pub settings: SettingsArgs,
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Parses the process arguments; a usage error, `--help` and `--version` print and exit here.
pub(crate) fn parse() -> Cli {
    let matches = Cli::command()
        .version(env!("CARGO_PKG_VERSION"))
        .long_version(LONG_VERSION.as_str())
        .try_get_matches()
        .unwrap_or_else(|error| exit_error(error));
    match Cli::from_arg_matches(&matches) {
        Ok(cli) => {
            refuse_a_mistyped_command(&cli);
            cli
        }
        Err(error) => exit_error(error),
    }
}

/// The command tree without the paths: an unknown first word is a usage error, with clap's suggestion. The derive sets
/// both the setting and the value parser of the external subcommand, and either one turns it on.
fn command_without_paths() -> clap::Command {
    Cli::command()
        .allow_external_subcommands(false)
        .external_subcommand_value_parser(None::<clap::builder::ValueParser>)
}

/// A first word that is no command and no existing path is taken to be a mistyped command: the same arguments are parsed
/// again without paths, and clap says what it says for any unknown command, including the similar one (`improt` is
/// not `import`). Status 2, like every usage error.
fn refuse_a_mistyped_command(cli: &Cli) {
    let Some(Command::Open(words)) = &cli.command else { return };
    if words.first().is_some_and(|word| !std::path::Path::new(word).exists())
        && let Err(error) = command_without_paths().try_get_matches_from(std::env::args_os())
    {
        exit_error(error);
    }
}

/// Ends the process with `message` as a usage error (status 2), in the format of clap's own errors.
pub(crate) fn usage_error(message: impl std::fmt::Display) -> ! {
    exit_error(Cli::command().error(clap::error::ErrorKind::ValueValidation, message))
}

fn exit_error(error: clap::Error) -> ! {
    #[cfg(windows)]
    if error.use_stderr() {
        crate::windows_error::show_if_unavailable(&error.to_string());
    }
    error.exit()
}

/// What `openosaka-app` can do.
#[derive(Subcommand, Debug)]
pub(crate) enum Command {
    /// Play the game (the default)
    Play(PlayArgs),
    /// Convert the original game into the content this game reads (needed once)
    Import(ImportArgs),
    /// Choose the original game in a file dialog and import it, with no terminal needed
    Setup,
    /// Open the original game (a folder), a mod (a folder or .zip with mod.toml) or a saved game (tsu_han.dat):
    /// a word that is no command but is a file or folder is a path, as when files are dropped on the program's icon
    #[command(external_subcommand)]
    Open(Vec<OsString>),
    /// Show and change the settings file
    #[command(subcommand)]
    Config(ConfigCommand),
    /// List, make, copy, rename, delete and switch between your saves
    #[command(subcommand)]
    Save(SaveCommand),
    /// Install, rebuild and list mods
    #[command(name = "mod", subcommand)]
    Mod(ModCommand),
    /// Check build, settings, content, mods, save, graphics, audio, wallpaper and sessions
    Doctor(DoctorArgs),
    /// Package a recorded session into a zip to attach to a bug report
    Report(ReportArgs),
    /// Print a shell completion script
    Completions {
        /// The shell to complete for
        shell: clap_complete::Shell,
    },
    /// Developer tools: replay a recorded session, capture, trace, compare, benchmark, MCP server
    Debug {
        #[command(subcommand)]
        command: Option<DebugCommand>,
    },
}

/// `openosaka play`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct PlayArgs {
    /// Seed of the game's random numbers: the same seed repeats a run (default: a new random seed, printed at start)
    #[arg(long, value_name = "N")]
    pub seed: Option<u32>,
    /// Start the world at this time of day, in seconds from midnight (0 up to 86400)
    #[arg(long, value_name = "S", value_parser = parse_world_seconds)]
    pub world_seconds: Option<f32>,
    #[command(flatten)]
    pub persistence: PersistenceArgs,
    #[command(flatten)]
    pub developer: DeveloperArgs,
    /// Read the power state (battery, platform profile) from this directory instead of `/`: a fixture tree for the
    /// tests and for `openosaka debug power`, never the user's `/sys`
    #[arg(long, value_name = "DIR", hide = true)]
    pub sysfs_root: Option<PathBuf>,
    /// A file of failures from the operations the menu ran before it restarted the game: each line is shown as a
    /// warning, and the file is deleted. The menu passes it, nobody types it.
    #[arg(long, value_name = "FILE", hide = true)]
    pub restart_report: Option<PathBuf>,
    /// Start the GPU once on a hidden window and exit with the answer: a window run starts itself so to find out
    /// whether the graphics driver crashes. Nobody types it.
    #[arg(long, hide = true)]
    pub check_gpu: bool,
    /// Close the window when standard input ends: `mod dev` closes the window it opened so, and a window it leaves
    /// behind closes by itself. Nobody types it.
    #[arg(long, hide = true)]
    pub close_with_stdin: bool,
}

/// A time of day in seconds: finite and within one day.
fn parse_world_seconds(text: &str) -> Result<f32, String> {
    let seconds: f32 = text.parse().map_err(|_| format!("`{text}` is not a number"))?;
    if (0.0..DAY_SECONDS).contains(&seconds) { Ok(seconds) } else { Err("expected 0 up to 86400".to_owned()) }
}

/// Window-less and scripted runs, for tests and bug reproduction.
#[derive(Args, Clone, Debug, Default)]
#[command(next_help_heading = "Developer options")]
pub(crate) struct DeveloperArgs {
    /// Run UPDATES updates without a window, print the final state and exit
    #[arg(long, value_name = "UPDATES", conflicts_with = "capture")]
    pub headless: Option<u64>,
    /// Run the window for UPDATES updates, save the presented frame to FILE (a PPM image) and exit
    #[arg(long, num_args = 2, value_names = ["UPDATES", "FILE"], action = ArgAction::Set)]
    pub capture: Option<Vec<OsString>>,
    /// Left click at window pixel (X, Y) once UPDATE updates have run; repeatable
    #[arg(long, num_args = 3, value_names = ["UPDATE", "X", "Y"], allow_negative_numbers = true)]
    pub click: Vec<i64>,
    /// Play the calls of a `debug run` scenario in the window, to watch what it tests. Its first call, `world_start`,
    /// gives the seed, the time of day, the canvas and the save (none unless it names a `profile`)
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["seed", "world_seconds", "persistence", "saves_dir", "recover_backup", "headless", "capture", "click"]
    )]
    pub scenario: Option<PathBuf>,
    /// Play the calls after `world_start` again each time the scenario ends
    #[arg(long = "loop", requires = "scenario")]
    pub repeat_scenario: bool,
}

impl DeveloperArgs {
    /// `--capture UPDATES FILE`.
    pub(crate) fn capture(&self) -> Result<Option<(u64, PathBuf)>, String> {
        let Some(values) = &self.capture else { return Ok(None) };
        let [updates, file] = values.as_slice() else { return Err("--capture takes UPDATES and FILE".to_owned()) };
        let updates = updates
            .to_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| format!("invalid --capture UPDATES {updates:?}"))?;
        Ok(Some((updates, PathBuf::from(file))))
    }

    /// Every `--click UPDATE X Y` as `(update, x, y)`.
    pub(crate) fn clicks(&self) -> Result<Vec<(u64, i32, i32)>, String> {
        self.click
            .chunks(3)
            .map(|values| {
                let &[update, x, y] = values else { return Err("--click takes UPDATE X Y".to_owned()) };
                Ok((
                    u64::try_from(update).map_err(|_| format!("invalid --click UPDATE {update}"))?,
                    i32::try_from(x).map_err(|_| format!("invalid --click X {x}"))?,
                    i32::try_from(y).map_err(|_| format!("invalid --click Y {y}"))?,
                ))
            })
            .collect()
    }

    /// Whether any developer option was given.
    pub(crate) fn any(&self) -> bool {
        self.headless.is_some() || self.capture.is_some() || !self.click.is_empty() || self.scenario.is_some()
    }
}

/// `openosaka import`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct ImportArgs {
    /// Folder of the original game to convert (it is only read; unpack a .zip first)
    #[arg(long, value_name = "DIR")]
    pub game: Option<PathBuf>,
    /// A legacy `tsu_han.dat` save to import instead of the one in the game folder; without --game only the save is imported
    #[arg(long, value_name = "FILE")]
    pub save: Option<PathBuf>,
    /// Directory that holds the saves (default `paths.saves`, else `saves` in the user state directory); the save is
    /// imported into the one `game.save` names
    #[arg(long, value_name = "DIR")]
    pub saves_dir: Option<PathBuf>,
}

/// `openosaka save`.
#[derive(Subcommand, Debug)]
#[command(long_about = "List, make, copy, rename, delete, export, import and switch between your saves.\n\n\
A save is the progress of one game: its balance and what you own. Each save is a folder of the saves directory \
(`paths.saves`; default `saves` in the user state directory), named with lowercase letters, digits, `-` and `_`. \
`default` is the save the game makes for you when your first run ends.\n\n\
The save that plays is `game.save` (`openosaka save use NAME` writes it; `--set game.save=NAME` picks one for a \
single run). A save other than `default` must exist before it plays, so a mistyped name never starts a new game. \
A save that a running game has open cannot be renamed or deleted; it can be listed, copied and exported.\n\n\
A save is never replaced: copy, create, import and export refuse a name or file that exists.")]
pub(crate) enum SaveCommand {
    /// List the saves: balance, items owned, when each was last saved and which one plays
    List {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Show one save in detail (default: the one that plays)
    Show {
        /// The save
        name: Option<SaveName>,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Give a save items, money and counter values (the save must not be open in a game)
    Grant {
        /// The save
        name: SaveName,
        /// The item keys, such as `milk`, of the content and of the installed mods
        #[arg(required_unless_present_any = ["money", "counts"])]
        items: Vec<String>,
        /// Set a mod's counter, such as `tea:cups=3`; repeat for more than one
        #[arg(long = "count", value_name = "NAME=VALUE", value_parser = counter_value)]
        counts: Vec<(String, u32)>,
        /// Set the balance
        #[arg(long)]
        money: Option<u32>,
    },
    /// Make a save the one that plays, from the next start
    Use {
        /// The save
        name: SaveName,
    },
    /// Make a new save that starts from the original's fresh state
    Create {
        /// The name of the new save: lowercase letters, digits, `-` and `_`
        name: SaveName,
    },
    /// Copy a save, with its progress, to a new one: a backup, or a branch to try something
    Copy {
        /// The save to copy
        from: SaveName,
        /// The name of the new save
        to: SaveName,
    },
    /// Rename a save; the settings file follows when it names that save as the one that plays
    Rename {
        /// The save
        from: SaveName,
        /// Its new name
        to: SaveName,
    },
    /// Delete a save and its backup (the one that plays cannot be deleted)
    Delete {
        /// The save
        name: SaveName,
        /// Do not ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Write a save to a file, for a backup or to give it to someone
    Export {
        /// The save
        name: SaveName,
        /// The file to write; it must not exist
        file: PathBuf,
    },
    /// Make a new save from a file written by `export`
    Import {
        /// The file
        file: PathBuf,
        /// The name of the new save
        name: SaveName,
    },
}

/// `openosaka config`.
#[derive(Subcommand, Debug)]
pub(crate) enum ConfigCommand {
    /// Show the settings that differ from the defaults and where each comes from
    Show {
        /// Show every setting
        #[arg(long)]
        all: bool,
        /// Print JSON
        #[arg(long)]
        json: bool,
        /// Show the values the window or the wallpaper reads (default: the shared values alone)
        #[arg(long, value_name = "window|wallpaper", value_parser = parse_surface)]
        surface: Option<Mode>,
    },
    /// Print the value of one setting
    Get {
        /// The setting, as `section.key`
        key: String,
        /// The value the window or the wallpaper reads (default: the shared value); same as `wallpaper.section.key`
        #[arg(long, value_name = "window|wallpaper", value_parser = parse_surface)]
        surface: Option<Mode>,
    },
    /// Change one setting in the settings file
    Set {
        /// The setting, as `section.key`
        key: String,
        /// The new value
        #[arg(allow_negative_numbers = true)]
        value: String,
        /// Change the value that only the window or the wallpaper reads, in its own table (e.g. `[wallpaper.controls]`);
        /// same as `wallpaper.section.key`
        #[arg(long, value_name = "window|wallpaper", value_parser = parse_surface)]
        surface: Option<Mode>,
    },
    /// Put one setting, or all of them, back to the default
    Reset(ResetArgs),
    /// Show and apply presets: named groups of settings (`default`, `original`, and your own)
    #[command(subcommand)]
    Preset(PresetCommand),
    /// Explain one setting, or list them all
    Explain {
        /// The setting, as `section.key` (default: all)
        key: Option<String>,
    },
    /// Print the path of the settings file
    Path,
    /// Open the settings file in your editor ($VISUAL, else $EDITOR)
    Edit,
}

/// `--surface`: the frontend whose value a `config` command reads or writes.
fn parse_surface(text: &str) -> Result<Mode, String> {
    Mode::ALL
        .into_iter()
        .find(|mode| mode.as_str() == text)
        .ok_or_else(|| "expected `window` or `wallpaper`".to_owned())
}

/// `openosaka config preset`.
#[derive(Subcommand, Debug)]
#[command(long_about = "Show, apply, create, edit and delete presets: named groups of settings.\n\n\
default:  every setting of `original` back to its default.\n\
original: the original game's pacing and presentation (original pacing and interface, no modern smoothing).\n\n\
Your own presets are the files `presets/NAME.toml` next to the settings file, with the sections and keys of the \
settings file listing only what the preset sets. `apply` writes a preset into the settings file; `--preset NAME` \
applies one for a single run without writing it.\n\n\
create: with no settings named, a preset holds what `config show` lists as changed (the file, `--set` and `--preset` \
of this command), without settings that belong to this computer or to one run; naming settings puts exactly those in, \
and `--from` copies another preset.")]
pub(crate) enum PresetCommand {
    /// List the presets
    List,
    /// Show the settings a preset sets
    Show {
        /// The preset
        name: String,
    },
    /// Write a preset into the settings file
    Apply {
        /// The preset
        name: String,
    },
    /// Make a preset of your own from the settings in use, from settings you name, or as a copy of another preset
    Create(CreatePresetArgs),
    /// Delete a preset of your own (the settings file is not touched)
    Delete {
        /// The preset
        name: String,
        /// Do not ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Open a preset of your own in your editor ($VISUAL, else $EDITOR); the result is checked afterwards
    Edit {
        /// The preset
        name: String,
    },
}

/// `openosaka config preset create`.
#[derive(Args, Clone, Debug)]
pub(crate) struct CreatePresetArgs {
    /// The name of the new preset: lowercase letters, digits, `-` and `_`
    pub name: String,
    /// Settings to put in the preset, as `section.key`, at their current value (default: the settings that differ from
    /// the defaults)
    #[arg(conflicts_with = "from")]
    pub keys: Vec<String>,
    /// Copy this preset (`default`, `original` or one of yours) instead of reading the settings
    #[arg(long, value_name = "PRESET")]
    pub from: Option<String>,
    /// Replace the preset when it already exists
    #[arg(long)]
    pub force: bool,
}

/// `openosaka config reset`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ResetArgs {
    /// The setting to reset, as `section.key`
    #[arg(required_unless_present = "all", conflicts_with = "all")]
    pub key: Option<String>,
    /// Reset every setting: the file is replaced by the documented defaults
    #[arg(long)]
    pub all: bool,
    /// Reset the value that only the window or the wallpaper reads, in its own table (same as `wallpaper.section.key`)
    #[arg(long, value_name = "window|wallpaper", value_parser = parse_surface, conflicts_with = "all")]
    pub surface: Option<Mode>,
    /// Do not ask for confirmation
    #[arg(long, conflicts_with = "key")]
    pub yes: bool,
}

/// The type of project created by `mod init`.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ModTemplate {
    /// Replace a model material.
    Material,
    /// Add a decoration.
    Decor,
    /// Replace a sound event.
    SoundEvent,
    /// Change, add or delete game rules in Luau.
    Rules,
    /// Add a thing for the room that the TV shop sells: rules, model, card and sticker.
    Item,
    /// Add a behaviour with its own clip, face change and sound. Reads the imported content.
    Behavior,
}

/// `openosaka mod clip`.
#[derive(Subcommand, Debug)]
pub(crate) enum ModClipCommand {
    /// Write a clip of the content as a JSON file to edit
    #[command(long_about = "Write a clip of the content as a JSON file to edit.\n\n\
The file has the clip's period in frames at 60 Hz and, for each node, texture and material it drives, a number or a \
list of [frame, value] keys per value: tx ty tz, rx ry rz in degrees, sx sy sz and visible for a node; face, tu tv rw \
su sv for a texture; alpha for a material.\n\n\
The clip is what the game plays: the base content with the installed mods applied. The file derives from the original \
game you imported. Keep it for your own use.")]
    Dump {
        /// The clip, as `openosaka mod targets anims/` lists it
        clip: String,
        /// The .json file to write; it must not exist
        file: PathBuf,
    },
    /// Turn an edited JSON clip into the GLB a mod puts in `anims/`
    #[command(long_about = "Turn an edited JSON clip into the GLB a mod puts in `anims/`.\n\n\
The clip takes its name from the output file. A `base` key, as in \"base\": \"osakaStand01@0\", holds at that \
frame every value the file does not give, so a short file poses the whole body.\n\n\
An earlier compiled clip at the output is overwritten; any other file there is refused.")]
    Compile {
        /// The JSON file
        file: PathBuf,
        /// The .glb file to write, such as my-mod/anims/myClip.glb
        out: PathBuf,
    },
}

/// `openosaka mod`.
#[derive(Subcommand, Debug)]
#[command(long_about = "Install, rebuild and manage mods.\n\n\
Mods live in the mods directory (`paths.mods`; default `mods` next to the content directory). \
The last enabled mod wins conflicts. Changes take effect on the next start. Close OpenOsaka and the wallpaper \
before building, updating or removing mods.")]
pub(crate) enum ModCommand {
    /// Install a mod from a folder or a .zip
    Add {
        /// The mod folder or zip
        path: PathBuf,
    },
    /// Convert installed mods again after editing them
    Build {
        /// The mod id (default: every mod)
        #[arg(conflicts_with = "check")]
        id: Option<String>,
        /// Validate a source folder or zip without installing it
        #[arg(long)]
        check: Option<PathBuf>,
        /// Pack a checked source folder into a new zip
        #[arg(long, requires = "check")]
        pack: Option<PathBuf>,
    },
    /// List what a mod can name: resources with image sizes and clip lengths, a model, a clip or the items
    Targets {
        /// Filter logical resource names (ASCII case-insensitive); a clip's whole name also shows what it moves; `items`
        /// lists every item with its class and price
        #[arg(conflicts_with = "model")]
        prefix: Option<String>,
        /// Show a model's materials with their textures, and its node tree with joints and bounds
        #[arg(long)]
        model: Option<String>,
    },
    /// Write a texture, UI image or sound of the content as PNG or WAV, to draw or cut a replacement over it
    #[command(long_about = "Write a texture, UI image or sound of the content as PNG or WAV, to draw or cut a \
replacement over it.\n\nWhat is written is what the game plays: the base content with the installed mods applied.\n\n\
The files derive from the original game you imported. Keep them for your own use; do not publish them, and do not ship \
them in a mod you share.")]
    Export {
        /// The resource, as `textures/<name>`, `ui/<name>` or `sounds/<name>` (`openosaka mod targets` lists them)
        resource: String,
        /// The .png or .wav file to write; it must not exist
        file: PathBuf,
    },
    /// Read and write animation clips as editable JSON
    Clip {
        #[command(subcommand)]
        command: ModClipCommand,
    },
    /// Try a mod folder while you edit it: the game opens with it, and opens again after each change
    #[command(long_about = "Try a mod folder while you edit it.\n\n\
Builds the folder, with the installed mods it `requires`, in a mods directory of its own under the system temp \
directory, so your installed mods stay as they are and nothing is saved. Then opens the game with it and watches the \
folder. After a change it builds again: a build that fails says why and leaves the window as it is, and one that \
passes closes the window and opens it again on the same scene. Close the window, or press Ctrl+C, to end.\n\n\
Without --script, --action or --scenario the game plays as it usually does.")]
    Dev(ModDevArgs),
    /// Create a mod project
    Init {
        /// The new mod's id
        id: String,
        /// Directory to create
        directory: PathBuf,
        /// Starter template
        #[arg(long, default_value = "material", value_enum)]
        template: ModTemplate,
    },
    /// Enable an installed mod at the end of the load order
    Enable {
        /// The installed mod id
        id: String,
    },
    /// Disable a mod without deleting it
    Disable {
        /// The installed mod id
        id: String,
    },
    /// Move an enabled mod before or after another enabled mod
    Move {
        /// The enabled mod to move
        id: String,
        /// Place before this mod
        #[arg(long, required_unless_present = "after", conflicts_with = "after")]
        before: Option<String>,
        /// Place after this mod
        #[arg(long, required_unless_present = "before", conflicts_with = "before")]
        after: Option<String>,
    },
    /// Replace an installed mod from a folder or zip, preserving its order
    Update {
        /// Replacement source folder or zip
        path: PathBuf,
    },
    /// Remove an installed mod and retain a recovery copy
    Remove {
        /// The installed mod id
        id: String,
    },
    /// Export or apply an ordered mod loadout
    Profile {
        #[command(subcommand)]
        command: ModProfileCommand,
    },
    /// List the installed mods
    List,
}

/// `openosaka mod dev`.
#[derive(Args, Clone, Debug)]
#[command(group(ArgGroup::new("scene").args(["script", "action", "scenario"])))]
pub(crate) struct ModDevArgs {
    /// The mod folder, the one that holds `mod.toml`
    pub directory: PathBuf,
    /// Play this script again and again, by key, as `force_script` takes it (a mod's is `<mod>:<slug>`)
    #[arg(long, value_name = "KEY")]
    pub script: Option<String>,
    /// Play this action or clip again and again, as `list_actions` names it
    #[arg(long, value_name = "NAME")]
    pub action: Option<String>,
    /// Play this scenario again and again, as `play --scenario FILE --loop` does; it must not name a `profile`
    #[arg(long, value_name = "FILE")]
    pub scenario: Option<PathBuf>,
    /// Give her this item first, so that what the script or action uses is in the room or in her hand; repeatable
    #[arg(long, value_name = "KEY", requires = "scene", conflicts_with = "scenario")]
    pub grant: Vec<String>,
}

/// `openosaka mod profile`.
#[derive(Subcommand, Debug)]
pub(crate) enum ModProfileCommand {
    /// Export the enabled mods to a new profile file
    Export {
        /// Destination profile file
        file: PathBuf,
    },
    /// Apply a profile using already installed and built mods
    Apply {
        /// Profile file to apply
        file: PathBuf,
    },
}

/// `openosaka doctor`.
#[derive(Args, Clone, Debug, Default)]
pub(crate) struct DoctorArgs {
    /// Print JSON
    #[arg(long)]
    pub json: bool,
    /// Skip the graphics check
    #[arg(long, hide = true)]
    pub no_gpu: bool,
}

/// `openosaka report`.
#[derive(Args, Clone, Debug)]
pub(crate) struct ReportArgs {
    /// The recorded session to package: its id, or `latest` (default: latest)
    #[arg(long, value_name = "ID|latest")]
    pub session: Option<String>,
    /// List the recorded sessions instead
    #[arg(long, conflicts_with_all = ["session", "out"])]
    pub list: bool,
    /// Where to write the zip (default: the `reports` folder of the user state directory)
    #[arg(long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Attach one diagnostic log: its file name in the `logs` folder of the user state directory, or `latest`
    #[arg(long, value_name = "FILE|latest", conflicts_with = "list")]
    pub include_log: Option<String>,
    /// List the diagnostic logs instead, with the file names `--include-log` takes
    #[arg(long, conflicts_with_all = ["session", "out", "list", "include_log"])]
    pub list_logs: bool,
}

/// `NAME=VALUE` of `save grant --count`.
fn counter_value(text: &str) -> Result<(String, u32), String> {
    let (name, value) = text.split_once('=').ok_or_else(|| format!("`{text}` is not NAME=VALUE"))?;
    let value = value.parse().map_err(|_| format!("`{value}` is not a whole number"))?;
    Ok((name.to_owned(), value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug_args::{AuditCommand, Canvas, Crop, ToolsArgs, TraceWith};

    fn parse_from(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["openosaka"].into_iter().chain(args.iter().copied()))
    }

    #[test]
    fn a_wallpaper_handover_is_accepted_by_the_real_window_parser() {
        let settings = SettingsArgs {
            config: Some("settings file.toml".into()),
            content: Some("old content".into()),
            preset: Some("original".into()),
            set: vec![
                ("app.mode".into(), "wallpaper".into()),
                ("game.initialize".into(), "true".into()),
                ("game.save".into(), "old".into()),
            ],
        };
        let profile = openosaka_config::Persistence::new("save folder".into(), SaveName::new("chosen").unwrap());
        for persistence in [Some(&profile), None] {
            let args = openosaka_config::cli::switch_args(
                &settings,
                std::path::Path::new("content folder"),
                Some(42),
                persistence,
                Some(std::path::Path::new("sysfs root")),
                Mode::Window,
            );
            let cli =
                Cli::try_parse_from([OsString::from("openosaka"), OsString::from("play")].into_iter().chain(args))
                    .unwrap();
            let Some(Command::Play(play)) = cli.command else { panic!("handover must run play") };
            assert_eq!(cli.settings.config.as_deref(), Some(std::path::Path::new("settings file.toml")));
            assert_eq!(cli.settings.content.as_deref(), Some(std::path::Path::new("content folder")));
            assert_eq!(cli.settings.preset.as_deref(), Some("original"));
            assert_eq!(play.seed, Some(42));
            assert_eq!(play.persistence.persistence, Some(persistence.is_some()));
            assert_eq!(play.persistence.saves_dir.as_deref(), persistence.map(|_| std::path::Path::new("save folder")));
            assert!(!play.persistence.recover_backup);
            assert_eq!(
                play.sysfs_root.as_deref(),
                cfg!(target_os = "linux").then_some(std::path::Path::new("sysfs root"))
            );
            let effective = openosaka_config::Settings::default().with_overrides(&cli.settings.overrides()).unwrap();
            assert_eq!(effective.mode, Mode::Window);
            assert!(!effective.game.initialize);
            assert_eq!(effective.game.save.as_str(), if persistence.is_some() { "chosen" } else { "old" });
        }
    }

    #[test]
    fn the_command_tree_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_command_plays_and_global_options_work_after_a_subcommand() {
        let cli = parse_from(&[]).unwrap();
        assert!(cli.command.is_none());
        let cli =
            parse_from(&["play", "--set", "frame.present_mode=immediate", "--content", "c", "--seed", "7"]).unwrap();
        assert_eq!(cli.settings.set, vec![("frame.present_mode".to_owned(), "immediate".to_owned())]);
        assert_eq!(cli.settings.content, Some(PathBuf::from("c")));
        assert!(matches!(cli.command, Some(Command::Play(PlayArgs { seed: Some(7), .. }))));
    }

    #[test]
    fn a_word_that_is_no_command_is_a_path_and_the_options_go_before_it() {
        let cli = parse_from(&["--content", "c", "game.zip", "mod-folder"]).unwrap();
        assert_eq!(cli.settings.content, Some(PathBuf::from("c")));
        let Some(Command::Open(words)) = cli.command else { panic!("not a path") };
        assert_eq!(words, ["game.zip", "mod-folder"].map(OsString::from));
        assert!(matches!(parse_from(&["play"]).unwrap().command, Some(Command::Play(_))), "a command is not a path");
    }

    #[test]
    fn without_paths_a_mistyped_command_is_an_error_that_suggests_the_command() {
        let error = command_without_paths().try_get_matches_from(["openosaka", "improt", "--game", "x"]).unwrap_err();
        assert!(error.to_string().contains("similar subcommand exists: 'import'"), "{error}");
    }

    #[test]
    fn developer_options_parse_and_conflict() {
        let cli =
            parse_from(&["play", "--headless", "5", "--click", "1", "-2", "3", "--click", "4", "5", "6"]).unwrap();
        let Some(Command::Play(play)) = cli.command else { panic!("not play") };
        assert_eq!(play.developer.headless, Some(5));
        assert_eq!(play.developer.clicks().unwrap(), vec![(1, -2, 3), (4, 5, 6)]);
        let capture = parse_from(&["play", "--capture", "9", "out.ppm"]).unwrap();
        let Some(Command::Play(play)) = capture.command else { panic!("not play") };
        assert_eq!(play.developer.capture().unwrap(), Some((9, PathBuf::from("out.ppm"))));
        assert!(parse_from(&["play", "--headless", "1", "--capture", "1", "a"]).is_err());
        assert!(parse_from(&["play", "--scenario", "s.jsonl", "--loop"]).is_ok());
        for refused in [["--seed", "3"], ["--headless", "1"], ["--persistence", "off"]] {
            assert!(parse_from(&["play", "--scenario", "s.jsonl", refused[0], refused[1]]).is_err(), "{refused:?}");
        }
        assert!(parse_from(&["play", "--loop"]).is_err());
        assert!(parse_from(&["play", "--world-seconds", "86400"]).is_err());
        assert!(parse_from(&["play", "--backend", "vulkan"]).is_err(), "--backend became --set graphics.backend");
    }

    #[test]
    fn every_debug_command_parses_its_arguments() {
        let debug = |args: &[&str]| {
            let cli = parse_from(&[&["debug"], args].concat()).unwrap();
            match cli.command {
                Some(Command::Debug { command: Some(command) }) => command,
                other => panic!("not a debug command: {other:?}"),
            }
        };
        assert!(matches!(debug(&["tools", "--json"]), DebugCommand::Tools(ToolsArgs { json: true })));
        let DebugCommand::Run(run) = debug(&["run", "s.jsonl", "--out", "o", "--keep-going"]) else { panic!("run") };
        assert_eq!((run.out, run.keep_going), (Some(PathBuf::from("o")), true));
        let DebugCommand::Replay(replay) = debug(&[
            "replay",
            "b.zip",
            "--until",
            "9",
            "--capture-marks",
            "--capture-at",
            "1,2",
            "--trace-every",
            "5",
            "--json",
        ]) else {
            panic!("replay")
        };
        assert_eq!((replay.until, replay.capture_at, replay.trace_every), (Some(9), vec![1, 2], Some(5)));
        let DebugCommand::Trace(trace) = debug(&[
            "trace",
            "--seed",
            "7",
            "--updates",
            "100",
            "--every",
            "10",
            "--with",
            "physics,events",
            "--option",
            "a=b",
            "--canvas",
            "big",
        ]) else {
            panic!("trace")
        };
        assert_eq!(
            (trace.every, trace.with, trace.world.options.len()),
            (10, vec![TraceWith::Physics, TraceWith::Events], 1)
        );
        assert_eq!(trace.world.canvas, Canvas::Big);
        let DebugCommand::Compare(compare) = debug(&["compare", "a", "b", "--tolerance", "3"]) else {
            panic!("compare")
        };
        assert_eq!(compare.tolerance, 3);
        let DebugCommand::Bench(bench) = debug(&["bench", "--frame", "--repeat", "2"]) else { panic!("bench") };
        assert_eq!((bench.seed, bench.updates, bench.warmup, bench.repeat, bench.frame), (1, 30000, 600, 2, true));
        assert!(matches!(debug(&["audit", "dress", "--out", "d"]), DebugCommand::Audit(AuditCommand::Dress(_))));
        assert!(matches!(debug(&["crash-test"]), DebugCommand::CrashTest));
        let DebugCommand::Capture(capture) =
            debug(&["capture", "--seed", "1", "--at", "5", "--crop", "1,2,3,4", "--out", "c"])
        else {
            panic!("capture")
        };
        assert_eq!(capture.crop, Some(Crop { x: 1, y: 2, width: 3, height: 4 }));
    }

    #[test]
    fn the_debug_options_for_comparing_guarding_and_tuning_parse_and_refuse_what_cannot_work() {
        let debug = |args: &[&str]| parse_from(&[&["debug"], args].concat());
        let command = |args: &[&str]| match debug(args).unwrap().command {
            Some(Command::Debug { command: Some(command) }) => command,
            other => panic!("not a debug command: {other:?}"),
        };
        let DebugCommand::Compare(compare) =
            command(&["compare", "a", "b", "--crop", "1,2,3,4", "--out", "d", "--strip", "--zoom", "8"])
        else {
            panic!("compare")
        };
        assert_eq!(
            (compare.crop, compare.strip, compare.zoom),
            (Some(Crop { x: 1, y: 2, width: 3, height: 4 }), true, 8)
        );
        assert!(debug(&["compare", "a", "b", "--strip"]).is_err(), "a strip needs somewhere to go");
        assert!(debug(&["compare", "a", "b", "--out", "d", "--zoom", "17"]).is_err(), "zoom stops at 16");
        let DebugCommand::Guard(guard) = command(&["guard", "--record", "--baseline", "b"]) else { panic!("guard") };
        assert_eq!((guard.record, guard.baseline), (true, PathBuf::from("b")));
        assert!(debug(&["guard"]).is_err(), "the baseline is required");
        let DebugCommand::Bench(bench) = command(&[
            "bench",
            "--compare",
            "old",
            "new",
            "--rounds",
            "3",
            "--render",
            "--gpu-passes",
            "--tune",
            "FILTER_REACH=2",
        ]) else {
            panic!("bench")
        };
        assert_eq!(bench.compare, Some(vec![PathBuf::from("old"), PathBuf::from("new")]));
        assert_eq!(
            (bench.rounds, bench.gpu_passes, bench.tune.tune),
            (3, true, vec![("FILTER_REACH".into(), "2".into())])
        );
        assert!(debug(&["bench", "--compare", "only-one"]).is_err(), "two builds are needed");
        assert!(debug(&["bench", "--compare", "a", "b", "--power"]).is_err(), "--power measures one process");
        assert!(debug(&["bench", "--gpu-passes"]).is_err(), "passes are timed on the offscreen renderer");
        assert!(debug(&["bench", "--rounds", "3"]).is_err(), "--rounds belongs to --compare");
        let DebugCommand::Capture(capture) =
            command(&["capture", "--seed", "1", "--at", "5", "--out", "c", "--tune", "A=1", "--tune", "B=2"])
        else {
            panic!("capture")
        };
        assert_eq!(capture.tune.tune.len(), 2);
    }

    #[test]
    fn debug_power_measures_a_pid_or_a_spawned_command() {
        let power = |args: &[&str]| match parse_from(&[&["debug", "power"], args].concat()) {
            Ok(Cli { command: Some(Command::Debug { command: Some(DebugCommand::Power(power)) }), .. }) => Ok(power),
            Ok(other) => panic!("not power: {other:?}"),
            Err(error) => Err(error),
        };
        let pid = power(&["--pid", "12", "--seconds", "5", "--interval", "0.5", "--baseline", "3", "--json"]).unwrap();
        assert_eq!((pid.pid, pid.seconds, pid.interval, pid.baseline, pid.json), (Some(12), 5, 0.5, 3, true));
        let spawn =
            power(&["--spawn", "--seconds", "60", "--settle", "5", "--", "openosaka-wallpaper", "--content", "c"])
                .unwrap();
        assert_eq!((spawn.spawn, spawn.settle, spawn.seconds), (true, 5, 60));
        assert_eq!(spawn.command, ["openosaka-wallpaper", "--content", "c"].map(OsString::from));
        assert_eq!(power(&["--pid", "1"]).unwrap().seconds, 10, "the default is a short run");
        for refused in [
            &[][..],
            &["--pid", "1", "--spawn", "--", "x"],
            &["--spawn"],
            &["--pid", "1", "--", "x"],
            &["--pid", "1", "--interval", "0.01"],
            &["--pid", "1", "--seconds", "0"],
        ] {
            assert!(power(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn mod_and_debug_commands_take_their_arguments() {
        assert!(matches!(
            parse_from(&["mod", "add", "pack.zip"]).unwrap().command,
            Some(Command::Mod(ModCommand::Add { path })) if path.as_path() == std::path::Path::new("pack.zip")
        ));
        assert!(matches!(
            parse_from(&["mod", "build", "x"]).unwrap().command,
            Some(Command::Mod(ModCommand::Build { id: Some(id), .. })) if id == "x"
        ));
        assert!(matches!(
            parse_from(&["mod", "build"]).unwrap().command,
            Some(Command::Mod(ModCommand::Build { id: None, .. }))
        ));
        assert!(parse_from(&["mod", "list", "extra"]).is_err() && parse_from(&["mod", "add"]).is_err());
        let dev = |args: &[&str]| parse_from(&[&["mod", "dev", "folder"], args].concat());
        assert!(matches!(
            dev(&["--script", "x:y", "--grant", "leaf"]).unwrap().command,
            Some(Command::Mod(ModCommand::Dev(ModDevArgs { script: Some(script), .. }))) if script == "x:y"
        ));
        for refused in
            [&["--script", "a", "--action", "b"][..], &["--grant", "leaf"], &["--scenario", "s", "--grant", "k"]]
        {
            assert!(dev(refused).is_err(), "{refused:?}");
        }
        assert!(matches!(
            parse_from(&["debug", "reference", "--sample", "s", "--capture-dir", "d"]).unwrap().command,
            Some(Command::Debug { command: Some(DebugCommand::Reference(_)) })
        ));
        assert!(matches!(parse_from(&["debug"]).unwrap().command, Some(Command::Debug { command: None })));
        let capture = parse_from(&[
            "debug",
            "capture",
            "--seed",
            "7",
            "--at",
            "600,1200",
            "--variant",
            "on:secondary_physics=true",
            "--variant",
            "off:secondary_physics=false",
            "--sheet",
            "--out",
            "c",
        ])
        .unwrap();
        let Some(Command::Debug { command: Some(DebugCommand::Capture(capture)) }) = capture.command else {
            panic!("not capture")
        };
        assert_eq!((capture.at, capture.variant.len(), capture.sheet), (vec![600, 1200], 2, true));
    }

    #[test]
    fn reset_needs_a_key_or_all() {
        assert!(parse_from(&["config", "reset"]).is_err());
        assert!(parse_from(&["config", "reset", "frame.present_mode", "--all"]).is_err());
        assert!(parse_from(&["config", "reset", "--all", "--yes"]).is_ok());
        assert!(parse_from(&["config", "reset", "frame.present_mode", "--yes"]).is_err());
    }

    /// A setting may be negative (`graphics.mipmap_bias`): `config set KEY -0.5` takes it as the value, not a flag.
    #[test]
    fn config_set_takes_a_negative_number_as_the_value() {
        let cli = parse_from(&["config", "set", "graphics.mipmap_bias", "-0.5"]).unwrap();
        let Some(Command::Config(ConfigCommand::Set { key, value, .. })) = cli.command else {
            panic!("not config set")
        };
        assert_eq!((key.as_str(), value.as_str()), ("graphics.mipmap_bias", "-0.5"));
    }
}
