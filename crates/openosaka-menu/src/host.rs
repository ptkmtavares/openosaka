//! What the menu and the application say to each other.
//!
//! Ordering: the application answers requests one at a time, in the order the menu sent them. Every operation request
//! (`Saves` Create, Copy, Rename, Delete, Export and Import; `Mods` SetEnabled and Move; `Presets` Create and Delete)
//! produces exactly one [`Reply::Done`], and no other request does, so the menu pairs each `Done` with the oldest
//! operation it has not seen answered. A `List`, `Owned` or picker request produces its own reply instead. When an
//! operation reached the saves, the mods or the presets, worked or not, the application follows its `Done` with the
//! new list, so the menu does not ask again; an export changes none of them and gets no list.
//!
//! The menu never touches the file system, the simulation or the GPU. It asks through [`Request`]s, which the
//! application answers with [`Reply`]s, and it starts from a [`Snapshot`] of what is running. Everything here is plain
//! data: owned values, no closures, no handles.

use std::path::PathBuf;
use std::time::SystemTime;

use openosaka_config::{SaveName, Settings};

/// What the menu asks the application to do. The application answers some with a [`Reply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Writes settings: each key with its new value as `--set` text, or `None` to reset the key to its default. Answered
    /// with [`Reply::Written`] and, once the running game has applied the keys it can, [`Reply::Applied`].
    Write(Vec<(&'static str, Option<String>)>),
    /// Writes the wallpaper's own value of shared settings (`[wallpaper.controls]`): the registry names, as in
    /// [`Request::Write`]; `None` removes the wallpaper's own value so that it reads the shared one again. Answered
    /// with [`Reply::WrittenWallpaper`]. The running game does not read these values.
    WriteWallpaper(Vec<(&'static str, Option<String>)>),
    /// A question about the saves.
    Saves(SavesRequest),
    /// A question about the mods.
    Mods(ModsRequest),
    /// A question about the presets.
    Presets(PresetsRequest),
    /// Adds an operation that runs when the game ends.
    Queue(ExitOp),
    /// Removes the waiting operation at this index.
    Unqueue(usize),
    /// Asks the player for a folder for the path setting `key`. Answered with [`Reply::Folder`].
    PickFolder {
        /// The path setting the folder is for.
        key: &'static str,
    },
    /// Asks the player for a file to read. Answered with [`Reply::Picked`].
    PickFile(FilePurpose),
    /// Asks the player where to write a file. Answered with [`Reply::Picked`].
    SaveFile {
        /// What the file is for.
        purpose: FilePurpose,
        /// The file name offered.
        suggested: String,
    },
    /// The pictures of these items. Answered with [`Reply::Stickers`], which leaves out an item that has no picture.
    Stickers {
        /// The items' keys.
        keys: Vec<String>,
        /// Whether an item without a picture of a mod gets the one OpenOsaka ships (`interface.item_stickers`).
        shipped: bool,
    },
    /// The graphics cards of this machine. Answered with [`Reply::Gpus`], which may take a moment.
    Gpus,
    /// The screens of this machine. Answered with [`Reply::Screens`].
    Screens,
    /// The sound output devices of this machine. Answered with [`Reply::SoundDevices`].
    SoundDevices,
    /// Plays feedback through the game's audio output while the menu is open.
    Cue(Cue),
    /// The menu closed: unpause the game.
    Resume,
    /// Quit the game now. The waiting [`ExitOp`]s run after it saves.
    Quit,
    /// Quit and start the game again. The waiting [`ExitOp`]s run in between.
    Restart,
}

/// Sound feedback for the OpenOsaka menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// The player moved to another tab, or followed a link into one.
    Tab,
    /// The player moved to another section of a page or another filter of a list.
    Section,
    /// The player moved to another row of a list.
    Row,
    /// A switch turned on.
    ToggleOn,
    /// A switch turned off.
    ToggleOff,
    /// A numeric control moved up.
    StepUp,
    /// A numeric control moved down.
    StepDown,
    /// The player committed a change or confirmed an action.
    Apply,
    /// The menu showed an informational notice.
    Notice,
    /// An action was refused or failed.
    Error,
    /// A destructive action was completed or queued.
    Delete,
    /// The menu, a dialog or another panel opened.
    PanelOpen,
    /// The menu, a dialog or another panel closed.
    PanelClose,
    /// An operation completed.
    Success,
    /// The pointer entered a sticker's responsive region.
    StickerHover,
    /// The badge star was clicked, with its current combo from 1 through 8.
    BadgeSpin(u8),
}

/// A question about the saves directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavesRequest {
    /// Every save. Answered with [`Reply::Saves`].
    List,
    /// The items of one save. Answered with [`Reply::Owned`].
    Owned(SaveName),
    /// A new save from the original's fresh state. Answered with [`Reply::Done`] and a fresh [`Reply::Saves`].
    Create(SaveName),
    /// A copy under a new name.
    Copy(SaveName, SaveName),
    /// Renames a save that is not the one that plays.
    Rename(SaveName, SaveName),
    /// Deletes a save that is not the one that plays.
    Delete(SaveName),
    /// Writes a save to a file that does not exist yet.
    Export(SaveName, PathBuf),
    /// Reads a file into a new save.
    Import(PathBuf, SaveName),
}

/// A question about the installed mods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModsRequest {
    /// The mod list. Answered with [`Reply::Mods`].
    List,
    /// Turns a mod on or off in the load order, from the next start.
    SetEnabled(String, bool),
    /// Moves a mod in the load order, from the next start.
    Move(String, Relative),
    /// Chooses the word of the option of this name (`<mod>:<slug>`), from the next start.
    SetOption(String, String),
}

/// A place in the load order, next to another mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relative {
    /// Just before this mod.
    Before(String),
    /// Just after this mod.
    After(String),
}

/// A question about the presets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresetsRequest {
    /// Every preset, built in and the player's. Answered with [`Reply::Presets`].
    List,
    /// Saves these settings, at the values they have now, as a preset of this name. The menu names the keys: those
    /// that differ from their defaults and belong to a way of playing (not to the machine), with the window width
    /// and height together.
    Create {
        /// The preset's name.
        name: String,
        /// The registry names of the settings the preset holds.
        keys: Vec<&'static str>,
    },
    /// Deletes a preset of the player's.
    Delete(String),
}

/// Something that runs once, when the game ends, in the order it was queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitOp {
    /// Renames the save that plays, and the setting that names it.
    RenamePlaying(SaveName),
    /// Installs a mod from this archive.
    ModAdd(PathBuf),
    /// Replaces the installed mod `id` with this archive, which must hold that mod.
    ModUpdate {
        /// The mod the player chose to update.
        id: String,
        /// The archive that replaces it.
        path: PathBuf,
    },
    /// Restores a save from its backup file, for a save that has no primary file.
    RecoverSave(SaveName),
    /// Builds a mod whose source changed.
    ModBuild(String),
    /// Removes a mod, keeping its files in the recovery folder.
    ModRemove(String),
}

/// What a picked file is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePurpose {
    /// A save to import.
    ImportSave,
    /// A mod to add.
    AddMod,
    /// The archive that replaces this mod.
    UpdateMod(String),
    /// Where this save is exported to.
    ExportSave(SaveName),
    /// A picture (PNG) for the path setting `key`.
    Picture(&'static str),
}

/// What the application tells the menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// The settings were written, or the reason they were not.
    Written(Result<(), String>),
    /// The answer to [`Request::WriteWallpaper`].
    WrittenWallpaper(Result<(), String>),
    /// Every save, as they are now.
    Saves(Vec<SaveRow>),
    /// The items of a save, or why they cannot be read.
    Owned(SaveName, Result<Owned, String>),
    /// The mod list; `None` when this build has no mods.
    Mods(Option<ModsView>),
    /// The presets.
    Presets(Vec<PresetRow>),
    /// The outcome of a save, mod or preset operation, with a sentence for the toast.
    Done(Result<String, String>),
    /// The file the player picked, or `None` when they cancelled or the platform has no file dialog.
    Picked(FilePurpose, Option<PathBuf>),
    /// The folder the player picked for a path setting, or `None`.
    Folder(&'static str, Option<PathBuf>),
    /// The settings the running game now uses, after it applied a change (also one made in a text editor).
    Applied(Box<Settings>),
    /// What the save that plays holds, once the pause that opened the menu took effect.
    Playing(Playing),
    /// A sentence for the toast that the menu did not ask for.
    Notice(String),
    /// The pictures that were asked for with [`Request::Stickers`] and exist. The menu keeps no copy of the pixels once
    /// they are uploaded.
    Stickers(Vec<StickerImage>),
    /// The graphics cards that [`Request::Gpus`] found, each once.
    Gpus(Vec<GpuCard>),
    /// The screens that [`Request::Screens`] found.
    Screens(Vec<Screen>),
    /// The sound output devices that [`Request::SoundDevices`] found, each once.
    SoundDevices(Vec<SoundDevice>),
}

/// One sound output device the game can play through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundDevice {
    /// Its name, as `audio.device` takes it.
    pub name: String,
    /// Whether the system plays through it unless told otherwise.
    pub default: bool,
}

/// One screen the wallpaper can cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// Its name, as `wallpaper.output` takes it (`DP-1`).
    pub name: String,
    /// Its size in pixels.
    pub size: (u32, u32),
}

/// What kind of graphics card an adapter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuKind {
    /// A card of its own.
    Discrete,
    /// The graphics of the processor.
    Integrated,
    /// A program that draws on the processor.
    Software,
    /// Anything else.
    Other,
}

/// One graphics card the game can draw with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuCard {
    /// Its name, as `graphics.gpu` takes it.
    pub name: String,
    /// What kind it is.
    pub kind: GpuKind,
}

/// The name of the UI image that carries the picture of an item, before the item's key: a mod provides
/// `ui/sticker_<item key>` as a square PNG with alpha (see `docs/modding/Textures-and-UI.md`).
pub const STICKER_IMAGE_PREFIX: &str = "ui/sticker_";

/// The picture of one item, as straight (not premultiplied) RGBA8 pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickerImage {
    /// The item's key.
    pub key: String,
    /// Width and height in pixels.
    pub size: [usize; 2],
    /// `size[0] * size[1] * 4` bytes.
    pub rgba: Vec<u8>,
}

/// What is running, when the menu opens.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// The settings the game uses now, with the command line's overrides on top.
    pub settings: Settings,
    /// The settings the game started with: what keys that need a restart still use.
    pub running: Settings,
    /// Keys the command line forces: their rows show a lock, and the value the menu writes is for runs without it.
    pub forced: Vec<String>,
    /// The display system, which decides what a window may do.
    pub platform: Platform,
    /// What this build contains.
    pub build: Build,
    /// The save that plays.
    pub save: SaveName,
    /// What that save holds; `None` until the game has paused.
    pub playing: Option<Playing>,
    /// Every item the game sells, with its class and price.
    pub catalogue: Vec<CatalogueItem>,
    /// What the application still has queued for the exit from earlier visits to the menu.
    pub ops: Vec<ExitOp>,
    /// The mods as the game started with them, once the application has listed them.
    pub mods_at_start: Option<ModsView>,
    /// The settings as the wallpaper reads them: the shared values with its own tables applied.
    pub wallpaper: Settings,
    /// The shared settings the file gives the wallpaper a value of its own for, by registry name.
    pub wallpaper_own: Vec<String>,
}

/// The display system of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Wayland: a window cannot place itself.
    Wayland,
    /// X11.
    X11,
    /// Windows.
    Windows,
}

/// What this build of the game contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build {
    /// It can play sound.
    pub sound: bool,
    /// It reads mods.
    pub mods: bool,
    /// It has the wallpaper.
    pub wallpaper: bool,
}

/// The state of the save that plays at the moment the game paused.
#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    /// Yen.
    pub balance: u32,
    /// Share of the priced items owned, 0.0 to 100.0.
    pub completion: f32,
    /// The game was finished: Osaka has her new television.
    pub cleared: bool,
    /// Seconds of the game day: the room clock the theme follows.
    pub day_seconds: f32,
    /// The items it owns.
    pub owned: Owned,
}

/// The items of one save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owned {
    /// Owned items the game sells, by key.
    pub items: Vec<String>,
    /// Owned items of mods that are not applied: the save keeps them until their mods come back.
    pub kept: Vec<String>,
}

/// One item of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueItem {
    /// The name the rules give the item; `None` spells out the key.
    pub label: Option<String>,
    /// The game's key: `clothCheerLeader`.
    pub key: String,
    /// What kind of item it is.
    pub class: ItemClass,
    /// Its price in yen.
    pub price: u32,
}

/// The kinds of items the shelf groups by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemClass {
    /// Worn as the outfit.
    Clothes,
    /// Worn on top of the outfit.
    Accessory,
    /// Put in the room.
    Room,
}

/// One save as it is on disk now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveRow {
    /// Its name.
    pub name: SaveName,
    /// What its primary file is.
    pub condition: SaveCondition,
    /// A backup file exists.
    pub backup: bool,
    /// A game has it open.
    pub in_use: bool,
    /// When it was last written, where the platform says.
    pub modified: Option<SystemTime>,
}

/// What a save's primary file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveCondition {
    /// A valid save.
    Ready {
        /// Yen.
        balance: u32,
        /// How many of the items the game sells it owns: what the completion percent counts.
        owned: usize,
        /// How many items the game sells.
        items: usize,
        /// The game was finished: Osaka has her new television.
        cleared: bool,
    },
    /// There is no primary but there is a backup: a recovery restores it.
    NeedsRecovery,
    /// The file does not read; why.
    Damaged(String),
    /// A newer version of the game wrote it.
    NewerVersion(u32),
    /// The folder could not be read; why.
    Unreadable(String),
}

/// The installed mods in load order, and where they meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsView {
    /// Every mod: the load order first, then those installed but not listed.
    pub mods: Vec<ModRow>,
    /// Resources and rules that more than one applied mod provides.
    pub conflicts: Vec<ModConflict>,
}

/// One installed mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModRow {
    /// Its identifier.
    pub id: String,
    /// Its display name, when it can be read.
    pub name: Option<String>,
    /// Its version, when it can be read.
    pub version: Option<String>,
    /// What it says it does.
    pub description: Option<String>,
    /// What its last build warned about.
    pub warnings: Vec<String>,
    /// 1-based place in the load order; `None` when it is not listed.
    pub position: Option<usize>,
    /// Whether the game applies it.
    pub state: ModStatus,
    /// What it provides, sorted by path.
    pub provides: Vec<Provided>,
    /// What its rule files add, change or remove, in the order they run.
    pub rule_changes: Vec<RuleChange>,
    /// The mods it needs, with the version when one is demanded.
    pub requires: Vec<Requirement>,
    /// The options it offers the player, in the order its rules declare them; empty while it is not applied.
    pub options: Vec<ModOption>,
}

/// An option of a mod and what is chosen for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModOption {
    /// `<mod>:<slug>`, which [`ModsRequest::SetOption`] takes.
    pub name: String,
    /// What the menu calls it.
    pub label: String,
    /// The words offered; a toggle's are `off` and `on`.
    pub words: Vec<String>,
    /// The index of the word the settings file gives it, which is its default when the file gives none.
    pub chosen: usize,
}

/// One thing a mod's rule files do to the game's rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleChange {
    /// What it does.
    pub operation: RuleOperation,
    /// The kind of rule: `item`, `action`...
    pub kind: String,
    /// The rule's name.
    pub name: String,
    /// The rule file it comes from, as the mod lists it: `rules/<name>.luau`.
    pub file: String,
}

/// What a rule change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOperation {
    /// Adds a rule.
    Add,
    /// Changes a rule.
    Modify,
    /// Removes a rule.
    Remove,
}

/// Whether the game applies a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModStatus {
    /// Applied.
    Ok,
    /// Its source changed since it was built: the game skips it until it is built again.
    Stale,
    /// Installed but not in the load order.
    Disabled,
    /// Left out for the reason given.
    Ignored(String),
}

/// One resource a mod provides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provided {
    /// Its logical name: `models/KOTATSU.glb`.
    pub path: String,
    /// The base content has it too, so the mod replaces it.
    pub replaces_base: bool,
}

/// A mod another mod needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The mod's identifier.
    pub id: String,
    /// The version it must have, when one is demanded.
    pub version: Option<String>,
}

/// A resource that several applied mods provide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConflict {
    /// What they all provide: a resource name, or `rules: item `name``.
    pub resource: String,
    /// The mods that provide it, in load order. The last one wins.
    pub mods: Vec<String>,
}

/// One preset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetRow {
    /// Its name.
    pub name: String,
    /// One of the two the game ships: `default` and `original`.
    pub built_in: bool,
    /// The settings it sets over the defaults, as `--set` text. A preset leaves the rest at their defaults.
    pub values: Vec<(&'static str, String)>,
}
