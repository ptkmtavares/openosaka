//! Menu state, reducer and application replies.

mod dialog;
mod icons;
mod mods;
mod pending;
mod position;
mod saves;
mod settings;
mod sound;

pub(crate) use dialog::{BubbleSide, Button, ButtonKind, Dialog, DialogInput, InputRule, Tone};
pub(crate) use mods::{has_shaders, mod_applied, mod_items, mod_problem, mod_summary, overlaps, req_status};
pub(crate) use pending::{Pending, pending_items};
pub(crate) use position::Position;
pub(crate) use saves::input_error;
pub(crate) use settings::{
    availability, binding_label, default_of, is_changed, nearest_preset, needs, pending_setting, preset_changes,
    screen_value, summary, visible_settings, wallpaper_overridable,
};

use crate::catalog::Group;
use crate::host::{
    Cue, ExitOp, FilePurpose, ModsView, Owned, Playing, PresetRow, Reply, Request, SaveRow, SavesRequest, Snapshot,
    StickerImage,
};
use egui::Id;
use openosaka_config::SaveName;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

/// The active page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Settings page.
    Settings,
    /// Saves page.
    Saves,
    /// Mods page.
    Mods,
}
/// The settings list filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsView {
    /// Frequently used settings.
    Basics,
    /// Settings differing from their defaults.
    Changed,
    /// Preset list.
    Presets,
    /// All settings.
    All,
    /// Scroll to a settings group.
    Group(Group),
}
/// The saves list order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveSort {
    /// Most recently modified first.
    Recent,
    /// Alphabetical by name.
    Name,
    /// By balance.
    Money,
}
/// The mods list filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModFilter {
    /// Every mod.
    All,
    /// Mods the game leaves out.
    LeftOut,
}
/// A shelf filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShelfClass {
    /// Every item class.
    All,
    /// Clothes.
    Clothes,
    /// Accessories.
    Accessories,
    /// Room items.
    Room,
}
/// What the shelf shows the items of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ShelfSource {
    /// What a save owns.
    Save(SaveName),
    /// What the mod of this id adds.
    Mod(String),
}
/// The open shelf and its filter.
#[derive(Debug, Clone)]
pub(crate) struct Shelf {
    /// Whose items are shown.
    pub(crate) source: ShelfSource,
    /// Selected item class.
    pub(crate) class: ShelfClass,
}
/// The screen that covers the menu while the game saves and ends.
#[derive(Debug, Clone)]
pub(crate) struct Busy {
    /// Progress message.
    pub(crate) text: String,
}
/// One event consumed by the drawing and motion layer.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    /// Turn the badge.
    Spin,
    /// Animate the selected setting value.
    Stamp(&'static str, String),
    /// Animate a setting applied to the running game.
    Applied(&'static str),
    /// Animate a change waiting for restart.
    Queued {
        /// Origin of the animation, when known.
        from: Option<Id>,
    },
    /// Show a message with an optional undo action.
    Toast {
        /// Message text.
        text: String,
        /// Message severity.
        tone: Tone,
        /// Action offered by the toast.
        undo: Option<Box<Action>>,
    },
    /// Scroll the settings list to this group.
    ScrollToGroup(Group),
    /// Reveal the current detail page.
    Reveal,
    /// Flash a mod row.
    RowFlash(String),
}
/// What an outstanding wallpaper write replaced: the wallpaper's own value of each key, or `None` for a key it had none
/// of.
type WallpaperBefore = Vec<(&'static str, Option<Option<toml::Value>>)>;

/// A player interaction or a deferred dialog action.
#[derive(Debug, Clone)]
pub(crate) enum Action {
    /// Play feedback produced by a visual interaction.
    Cue(Cue),
    /// Select a tab, loading its list on first use.
    Tab(Tab),
    /// Select a settings view.
    View(SettingsView),
    /// Change a tab's search text.
    Search(Tab, String),
    /// Select a setting key.
    SelectSetting(&'static str),
    /// Select a preset name.
    SelectPreset(String),
    /// Select a save.
    SelectSave(SaveName),
    /// Select a mod identifier.
    SelectMod(String),
    /// A page drew items whose pictures it does not have yet.
    NeedStickers(Vec<String>),
    /// The page of the graphics card setting is open and the cards are not known yet.
    NeedGpus,
    /// The page of the wallpaper screen setting is open and the screens are not known yet.
    NeedScreens,
    /// The page of the sound device setting is open and the devices are not known yet.
    NeedSoundDevices,
    /// Ask the player for a picture for a path setting.
    ChoosePicture(&'static str),
    /// Show the item shelf for a save.
    ShelfOpen(SaveName),
    /// Show the item shelf of what a mod adds.
    ShelfOpenMod(String),
    /// Show or hide the warnings, files and rules of a mod page.
    ToggleModDetails,
    /// Filter the open shelf.
    ShelfClass(ShelfClass),
    /// Close the item shelf.
    ShelfClose,
    /// Change save ordering.
    SaveSort(SaveSort),
    /// Change the mod filter.
    ModFilter(ModFilter),
    /// Show a setting's detail page.
    GotoSetting(&'static str),
    /// Show the playing save.
    GotoSave,
    /// Show a mod's detail page.
    GotoMod(String),
    /// Record the group currently at the top of the list.
    ScrollSpy(Group),
    /// Close the menu and resume.
    Close,
    /// Close the menu from its binding.
    MenuKey,
    /// Begin or end peeking at the room.
    Peek(bool),
    /// Toggle the pending ticket.
    Sheet,
    /// Set a registry key from CLI-formatted text.
    Set(&'static str, String),
    /// Applies a setting after its confirmation dialog.
    SetConfirmed(&'static str, String),
    /// Update a slider using CLI-formatted numeric text.
    Drag(&'static str, String),
    /// A slider moved to a different displayed value; `true` means it increased.
    Slide(bool),
    /// Finish a slider interaction.
    DragEnd(&'static str),
    /// Toggle a boolean setting.
    Toggle(&'static str),
    /// Add a signed increment to a numeric setting.
    Step(&'static str, f64),
    /// Reset a setting to its default.
    Reset(&'static str),
    /// Give the wallpaper a value of its own for a shared setting (starting from the shared one), or take it back.
    Override(&'static str, bool),
    /// An edit of the wallpaper's own value: the action as if it edited the shared one.
    OnWallpaper(Box<Action>),
    /// Set a dependency switch to true.
    Fix(&'static str),
    /// Start or stop capturing a key binding.
    Capture(&'static str),
    /// Cancel key capture.
    CaptureCancel,
    /// Submit the captured binding in registry text form.
    Bind(String),
    /// Changes one dimension of a window size.
    SizeSet(&'static str, u64),
    /// Assign a binding and turn the conflicting binding off.
    SwapBinding(&'static str, &'static str, String),
    /// Remove an indexed speed from a list.
    ListDelete(&'static str, usize),
    /// Add a speed to a list.
    ListAdd(&'static str, f64),
    /// Edit a text field without committing it.
    Draft(&'static str, String),
    /// Commit a text field.
    TextCommit(&'static str, String),
    /// Pick a directory for a path setting.
    Browse(&'static str),
    /// Restore a setting's running value.
    UndoSetting(&'static str),
    /// Restores the values saved before applying a preset.
    UndoSnapshot(usize),
    /// Apply a named preset, after a confirmation when one of its changes needs it.
    PresetApply(String),
    /// Apply a named preset whose confirmation the player gave.
    PresetApplyConfirmed(String),
    /// Open the new-preset dialog.
    PresetNew,
    /// Save a preset with this name.
    PresetSave(String),
    /// Confirm deletion of a preset.
    PresetDelete(String),
    /// Delete the named preset.
    PresetDeleteConfirm(String),
    /// Select a save for the next start.
    PlaySave(SaveName),
    /// Restore the currently playing save as the next save.
    UnplaySave,
    /// Cancels the queued backup recovery.
    UndoRecover,
    /// Confirm starting the playing save over.
    StartOver,
    /// Queue initialization through the settings file.
    StartOverConfirm,
    /// Cancel initialization.
    UndoStartOver,
    /// Open the copy-save dialog.
    CopySave(SaveName),
    /// Copy a save to the supplied name.
    CopySaveConfirm(SaveName, String),
    /// Open the rename-save dialog.
    RenameSave(SaveName),
    /// Rename a save, or queue the playing save's rename.
    RenameSaveConfirm(SaveName, String),
    /// Confirm deletion of a save.
    DeleteSave(SaveName),
    /// Delete a save that is not playing.
    DeleteSaveConfirm(SaveName),
    /// Pick an export destination.
    ExportSave(SaveName),
    /// Open the new-save dialog.
    NewSave,
    /// Create a save; the boolean selects it after success.
    NewSaveConfirm(String, bool),
    /// Pick a save file to import.
    ImportSave,
    /// Import a picked file under the supplied name.
    ImportSaveConfirm(PathBuf, String),
    /// Explain an unavailable action in a toast.
    Why(String),
    /// Restores one mod's enabled state at menu opening.
    UndoModToggle(String),
    /// Restores the initial mod load order.
    UndoModOrder,
    /// Toggle a mod in the saved load order.
    ToggleMod(String),
    /// Choose the word of a mod's option.
    SetModOption(String, String),
    /// Move a mod by a signed list offset.
    MoveMod(String, i32),
    /// Move a mod before or after another mod.
    ReorderMod(String, String, bool),
    /// Queue a mod rebuild.
    RebuildMod(String),
    /// Confirm removal of a mod.
    RemoveMod(String),
    /// Queue the mod's removal.
    RemoveModConfirm(String),
    /// Pick an archive to update a mod.
    UpdateMod(String),
    /// Pick an archive to add.
    AddMod,
    /// Queues the chosen mod archive after confirmation.
    AddModConfirm(PathBuf),
    /// Queues the chosen update archive after confirmation.
    UpdateModConfirm(String, PathBuf),
    /// Undo the indexed pending ticket item.
    UndoPending(usize),
    /// Remove the indexed queued exit operation.
    Unqueue(usize),
    /// Cover the menu with the progress screen and ask the host to restart.
    Restart,
    /// Ask for confirmation before quitting.
    Quit,
    /// Cover the menu with the progress screen and ask the host to quit.
    QuitConfirm,
    /// Update the open dialog's text field.
    DialogInput(String),
    /// Update the open dialog's checkbox.
    DialogCheck(bool),
    /// Close the dialog.
    DialogClose,
    /// Activate an indexed dialog button.
    DialogPress(usize),
}
#[derive(Debug)]
enum PendingOperation {
    /// A save was created, copied, renamed or imported; a created save that is to play next is named.
    Save(Option<SaveName>),
    /// A save or preset was deleted.
    Delete,
    /// A save was written to a file.
    Export,
    Mod,
    ModToggle(bool),
    Preset,
}

/// State read by the page layer. Lists are absent until their first reply.
#[derive(Debug)]
pub(crate) struct State {
    /// Environment and settings at menu opening.
    pub(crate) snapshot: Option<Snapshot>,
    /// Selected tab.
    pub(crate) tab: Tab,
    /// Settings list mode.
    pub(crate) view: SettingsView,
    /// Selected setting key.
    pub(crate) selected_setting: &'static str,
    /// Selected preset name.
    pub(crate) selected_preset: String,
    /// Selected save.
    pub(crate) selected_save: Option<SaveName>,
    /// Selected mod identifier.
    pub(crate) selected_mod: Option<String>,
    /// Settings search text.
    pub(crate) settings_search: String,
    /// Saves search text.
    pub(crate) saves_search: String,
    /// Mods search text.
    pub(crate) mods_search: String,
    /// Group at the top of the settings list.
    pub(crate) group: Option<Group>,
    /// Saves ordering.
    pub(crate) save_sort: SaveSort,
    /// Mod list filter.
    pub(crate) mod_filter: ModFilter,
    /// The items of each save in the order the menu shows them, the first being its icon in the list; empty until the
    /// items of every save that reads are known.
    pub(crate) save_items: HashMap<SaveName, Vec<String>>,
    /// Saves whose items could not be read: the icons do not wait for them.
    owned_failed: std::collections::HashSet<SaveName>,
    /// The items whose pictures were asked for: each is asked for once, also one that has none.
    pub(crate) stickers_asked: std::collections::HashSet<String>,
    /// The pictures that arrived and wait for the next frame, which uploads them and drops the pixels.
    pub(crate) sticker_images: Vec<StickerImage>,
    /// The graphics cards of this machine: `None` until the host answers.
    pub(crate) gpus: Option<Vec<crate::host::GpuCard>>,
    /// The cards were asked for.
    gpus_asked: bool,
    /// The sound output devices of this machine: `None` until the host answers.
    pub(crate) sound_devices: Option<Vec<crate::host::SoundDevice>>,
    /// The devices were asked for.
    sound_devices_asked: bool,
    /// The screens of this machine: `None` until the host answers.
    pub(crate) screens: Option<Vec<crate::host::Screen>>,
    /// The screens were asked for.
    screens_asked: bool,
    /// Values shown in the menu, including outstanding writes.
    pub(crate) values: HashMap<&'static str, Option<toml::Value>>,
    /// Values applied to the running game.
    pub(crate) running: HashMap<&'static str, Option<toml::Value>>,
    /// The wallpaper's own value of the shared settings that have one (`[wallpaper.controls]` and the like).
    pub(crate) wp: HashMap<&'static str, Option<toml::Value>>,
    /// Whether the binding being captured is the wallpaper's own.
    pub(crate) capture_wp: bool,
    /// Uncommitted text field values.
    pub(crate) drafts: HashMap<&'static str, String>,
    /// Saves returned by the host.
    pub(crate) saves: Option<Vec<SaveRow>>,
    /// Current mod list returned by the host.
    pub(crate) mods: Option<ModsView>,
    /// Load order when the mod list was first loaded.
    pub(crate) mods_running: Option<ModsView>,
    /// Presets returned by the host.
    pub(crate) presets: Option<Vec<PresetRow>>,
    /// Item lists fetched for individual saves.
    pub(crate) owned: HashMap<SaveName, Owned>,
    /// Paused save state, once available.
    pub(crate) playing: Option<Playing>,
    /// Operations queued for process exit, in host order.
    pub(crate) ops: Vec<ExitOp>,
    /// Open confirmation bubble.
    pub(crate) dialog: Option<Dialog>,
    /// Whether the pending ticket is open.
    pub(crate) sheet: bool,
    /// Open item shelf.
    pub(crate) shelf: Option<Shelf>,
    /// Whether the mod pages show their warnings, files and rules.
    pub(crate) mod_details: bool,
    /// Progress screen, if one is active.
    pub(crate) busy: Option<Busy>,
    /// Whether the player is peeking at the room.
    pub(crate) peek: bool,
    /// Setting currently capturing a binding.
    pub(crate) capture: Option<&'static str>,
    /// Error shown while capturing a binding.
    pub(crate) capture_error: Option<String>,
    /// Snapshots saved for preset undo.
    snapshots: Vec<HashMap<&'static str, Option<toml::Value>>>,
    create_and_play: Option<SaveName>,
    operations: VecDeque<PendingOperation>,
    reducing: usize,
    /// Effects for the view to drain.
    pub(crate) events: Vec<Event>,
    /// Whether the host has answered the mod list request. `mods` stays `None` after an answer when the build has no mods.
    pub(crate) mods_answered: bool,
    requested_saves: bool,
    requested_mods: bool,
    requested_presets: bool,
    writes: VecDeque<Vec<(&'static str, Option<toml::Value>)>>,
    /// What each outstanding wallpaper write replaced: `None` when the wallpaper had no value of its own.
    wp_writes: VecDeque<WallpaperBefore>,
}
impl State {
    /// Constructs an allocation-light closed menu.
    pub(crate) fn new() -> Self {
        Self {
            snapshot: None,
            tab: Tab::Settings,
            view: SettingsView::Basics,
            selected_setting: "display.resolution",
            selected_preset: String::new(),
            selected_save: None,
            selected_mod: None,
            settings_search: String::new(),
            saves_search: String::new(),
            mods_search: String::new(),
            group: None,
            save_sort: SaveSort::Recent,
            mod_filter: ModFilter::All,
            save_items: HashMap::new(),
            owned_failed: std::collections::HashSet::new(),
            stickers_asked: std::collections::HashSet::new(),
            sticker_images: Vec::new(),
            gpus: None,
            gpus_asked: false,
            sound_devices: None,
            sound_devices_asked: false,
            screens: None,
            screens_asked: false,
            values: HashMap::new(),
            running: HashMap::new(),
            drafts: HashMap::new(),
            saves: None,
            mods: None,
            mods_running: None,
            presets: None,
            owned: HashMap::new(),
            playing: None,
            ops: Vec::new(),
            dialog: None,
            sheet: false,
            shelf: None,
            mod_details: false,
            busy: None,
            peek: false,
            capture: None,
            events: Vec::new(),
            capture_error: None,
            snapshots: Vec::new(),
            create_and_play: None,
            operations: VecDeque::new(),
            reducing: 0,
            mods_answered: false,
            requested_saves: false,
            requested_mods: false,
            requested_presets: false,
            writes: VecDeque::new(),
            wp_writes: VecDeque::new(),
            wp: HashMap::new(),
            capture_wp: false,
        }
    }
    /// Whether the list says the save `name` reads.
    fn save_is_ready(&self, name: &SaveName) -> bool {
        self.saves.as_ref().is_some_and(|rows| {
            rows.iter()
                .any(|row| row.name == *name && matches!(row.condition, crate::host::SaveCondition::Ready { .. }))
        })
    }

    /// Whether the items of the save `name` are worth asking for: not known yet, and the file reads.
    /// What a save owns, as far as it is known: what the game holds at the pause for the save that plays, else what the
    /// host read from the file.
    pub(crate) fn owned_of(&self, name: &SaveName) -> Option<&Owned> {
        let playing = self.snapshot.as_ref().is_some_and(|snapshot| snapshot.save == *name);
        if playing && let Some(playing) = &self.playing {
            return Some(&playing.owned);
        }
        self.owned.get(name)
    }

    /// Chooses the item that stands for each save once the items of every save that reads are known; until then no save
    /// has one, so that the choices do not change as the answers arrive.
    fn refresh_icons(&mut self) {
        self.save_items.clear();
        let Some(rows) = &self.saves else { return };
        let ready: Vec<&SaveName> = rows
            .iter()
            .filter(|row| matches!(row.condition, crate::host::SaveCondition::Ready { .. }))
            .map(|row| &row.name)
            .collect();
        let priced: std::collections::HashSet<&str> =
            self.snapshot.iter().flat_map(|snapshot| snapshot.catalogue.iter().map(|item| item.key.as_str())).collect();
        let mut items: Vec<(&SaveName, Vec<String>)> = Vec::with_capacity(ready.len());
        for name in ready {
            match self.owned_of(name) {
                Some(owned) => items
                    .push((name, owned.items.iter().filter(|key| priced.contains(key.as_str())).cloned().collect())),
                None if self.owned_failed.contains(name) => {}
                None => return,
            }
        }
        let input: Vec<icons::SaveItems<'_>> =
            items.iter().map(|(name, items)| icons::SaveItems { name, items }).collect();
        self.save_items = icons::assign(&input);
    }

    /// `interface.item_stickers`: whether an item without a picture of a mod shows the one OpenOsaka ships.
    pub(crate) fn shipped_stickers(&self) -> bool {
        self.values
            .get("interface.item_stickers")
            .and_then(Option::as_ref)
            .and_then(toml::Value::as_bool)
            .unwrap_or(true)
    }

    /// Whether the screens of this machine are still to be asked for.
    pub(crate) fn screens_wanted(&self) -> bool {
        !self.screens_asked
    }

    /// Whether the sound devices of this machine are still to be asked for.
    pub(crate) fn sound_devices_wanted(&self) -> bool {
        !self.sound_devices_asked
    }

    /// Whether the graphics cards of this machine are still to be asked for.
    pub(crate) fn gpus_wanted(&self) -> bool {
        !self.gpus_asked
    }

    pub(crate) fn owned_wanted(&self, name: &SaveName) -> bool {
        self.owned_of(name).is_none() && self.save_is_ready(name)
    }
    /// Starts a menu session from the pause boundary.
    pub(crate) fn open(&mut self, snapshot: Snapshot) {
        *self = Self::new();
        self.selected_save = Some(snapshot.save.clone());
        self.playing = snapshot.playing.clone();
        for key in openosaka_config::keys::keys() {
            self.values.insert(key.name, key.get(&snapshot.settings).or_else(|| default_of(key).cloned()));
            self.running.insert(key.name, key.get(&snapshot.running).or_else(|| default_of(key).cloned()));
        }
        for key in openosaka_config::keys::keys() {
            if snapshot.wallpaper_own.iter().any(|name| name == key.name) {
                self.wp.insert(key.name, key.get(&snapshot.wallpaper).or_else(|| default_of(key).cloned()));
            }
        }
        self.ops = snapshot.ops.clone();
        self.mods_running = snapshot.mods_at_start.clone();
        self.snapshot = Some(snapshot);
        // The settings page shows the nearest preset from the start: `Menu::open` asks for the list.
        self.requested_presets = true;
        self.events.push(Event::Spin);
    }
    /// Applies an answer from the application.
    pub(crate) fn reply(&mut self, reply: Reply, out: &mut Vec<Request>) {
        let feedback = sound::Feedback::observe(self, out);
        let mut completed = None;
        match reply {
            Reply::Written(result) => {
                if let Some(before) = self.writes.pop_front()
                    && let Err(error) = result
                {
                    for (key, value) in before {
                        if let Some((_, previous)) = self.writes.iter_mut().flatten().find(|(name, _)| *name == key) {
                            *previous = value;
                        } else {
                            self.values.insert(key, value);
                        }
                    }
                    self.toast(error, Tone::Danger);
                }
            }
            Reply::WrittenWallpaper(result) => {
                if let Some(before) = self.wp_writes.pop_front()
                    && let Err(error) = result
                {
                    for (key, value) in before {
                        match value {
                            Some(value) => {
                                self.wp.insert(key, value);
                            }
                            None => {
                                self.wp.remove(key);
                            }
                        }
                    }
                    self.toast(error, Tone::Danger);
                }
            }
            Reply::Saves(rows) => {
                self.saves = Some(rows);
                self.owned_failed.clear();
                // A save chosen before the list arrived waits for it to say whether the file reads. The list also
                // reads every other save: the icons of the list are chosen among all of them.
                let rows = self.saves.iter().flatten().map(|row| row.name.clone());
                let shelved = self.shelf.as_ref().and_then(|shelf| match &shelf.source {
                    ShelfSource::Save(name) => Some(name.clone()),
                    ShelfSource::Mod(_) => None,
                });
                let wanted: Vec<SaveName> = [self.selected_save.clone(), shelved]
                    .into_iter()
                    .flatten()
                    .chain(rows)
                    .filter(|name| self.owned_wanted(name))
                    .collect();
                for name in wanted {
                    if !out.iter().any(|request| *request == Request::Saves(SavesRequest::Owned(name.clone()))) {
                        out.push(Request::Saves(SavesRequest::Owned(name)));
                    }
                }
                self.refresh_icons();
            }
            Reply::Mods(view) => {
                self.mods_answered = true;
                if self.mods_running.is_none() {
                    self.mods_running = view.clone();
                }
                self.mods = view;
            }
            Reply::Presets(rows) => self.presets = Some(rows),
            Reply::Gpus(cards) => self.gpus = Some(cards),
            Reply::SoundDevices(devices) => self.sound_devices = Some(devices),
            Reply::Screens(screens) => self.screens = Some(screens),
            Reply::Stickers(images) => self.sticker_images.extend(images),
            Reply::Owned(name, Ok(owned)) => {
                // What the game holds at the pause is newer than what the file holds for the save that plays.
                let playing_known = self.playing.is_some() && self.snapshot.as_ref().is_some_and(|s| s.save == name);
                if !playing_known {
                    self.owned.insert(name, owned);
                }
                self.refresh_icons();
            }
            Reply::Owned(name, Err(error)) => {
                // A save that does not read has no items to show: its condition already says why.
                if self.save_is_ready(&name) {
                    self.toast(error, Tone::Danger);
                }
                self.owned_failed.insert(name);
                self.refresh_icons();
            }
            Reply::Done(result) => {
                let operation = self.operations.pop_front();
                match result {
                    Ok(text) => {
                        completed = Some(match operation {
                            Some(PendingOperation::Delete) => Cue::Delete,
                            Some(PendingOperation::ModToggle(true)) => Cue::ToggleOn,
                            Some(PendingOperation::ModToggle(false)) => Cue::ToggleOff,
                            _ => Cue::Success,
                        });
                        // The application follows every operation with the new list of what it changed, except an
                        // export, which changes no save.
                        match operation {
                            Some(PendingOperation::Save(Some(name))) => reduce(self, Action::PlaySave(name), out),
                            Some(PendingOperation::Export) => out.push(Request::Saves(SavesRequest::List)),
                            Some(
                                PendingOperation::Save(None)
                                | PendingOperation::Delete
                                | PendingOperation::Mod
                                | PendingOperation::ModToggle(_)
                                | PendingOperation::Preset,
                            )
                            | None => {}
                        }
                        self.toast(text, Tone::Info);
                    }
                    Err(text) => self.toast(text, Tone::Danger),
                }
            }
            Reply::Notice(text) => self.toast(text, Tone::Danger),
            Reply::Playing(playing) => {
                if let Some(snapshot) = &self.snapshot {
                    self.owned.insert(snapshot.save.clone(), playing.owned.clone());
                }
                self.playing = Some(playing);
                self.refresh_icons();
            }
            Reply::Applied(settings) => {
                for key in openosaka_config::keys::keys() {
                    let value = key.get(&settings).or_else(|| default_of(key).cloned());
                    if !self.writes.iter().flatten().any(|(name, _)| *name == key.name) {
                        if self.values.get(key.name) != Some(&value) {
                            self.drafts.remove(key.name);
                        }
                        self.values.insert(key.name, value.clone());
                    }
                    if key.live().is_some() {
                        self.running.insert(key.name, value);
                    }
                }
            }
            Reply::Folder(key, Some(path)) => reduce(self, Action::Set(key, path.to_string_lossy().into_owned()), out),
            Reply::Folder(_, None) => {}
            Reply::Picked(purpose, Some(path)) => match purpose {
                FilePurpose::AddMod => {
                    self.dialog = Some(dialog::confirm(
                        "Add this mod?".into(),
                        format!("{} will be installed when the game ends.", path.display()),
                        Tone::Info,
                        "Add",
                        dialog::ButtonKind::Primary,
                        Action::AddModConfirm(path),
                    ))
                }
                FilePurpose::UpdateMod(id) => {
                    self.dialog = Some(dialog::confirm(
                        format!("Update {id}?"),
                        format!("{} will replace the installed files when the game ends.", path.display()),
                        Tone::Info,
                        "Update",
                        dialog::ButtonKind::Primary,
                        Action::UpdateModConfirm(id.clone(), path),
                    ))
                }
                FilePurpose::ExportSave(name) => {
                    // Made outside `reduce`, so it is not seen by `track_operations`.
                    self.operations.push_back(PendingOperation::Export);
                    out.push(Request::Saves(SavesRequest::Export(name, path)));
                }
                FilePurpose::ImportSave => saves::import_dialog(self, path),
                FilePurpose::Picture(key) => reduce(self, Action::Set(key, path.to_string_lossy().into_owned()), out),
            },
            Reply::Picked(_, None) => {}
        }
        feedback.finish(self, out, completed, None);
    }
    fn toast(&mut self, text: String, tone: Tone) {
        self.events.push(Event::Toast { text, tone, undo: None });
    }
    fn track_operations(&mut self, requests: &[Request]) {
        for request in requests {
            match request {
                Request::Saves(crate::host::SavesRequest::Create(_)) => {
                    self.operations.push_back(PendingOperation::Save(self.create_and_play.take()))
                }
                Request::Saves(
                    crate::host::SavesRequest::Copy(..)
                    | crate::host::SavesRequest::Rename(..)
                    | crate::host::SavesRequest::Import(..),
                ) => self.operations.push_back(PendingOperation::Save(None)),
                Request::Mods(crate::host::ModsRequest::SetEnabled(_, enabled)) => {
                    self.operations.push_back(PendingOperation::ModToggle(*enabled))
                }
                Request::Mods(crate::host::ModsRequest::Move(..) | crate::host::ModsRequest::SetOption(..)) => {
                    self.operations.push_back(PendingOperation::Mod)
                }
                Request::Presets(crate::host::PresetsRequest::Create { .. }) => {
                    self.operations.push_back(PendingOperation::Preset)
                }
                Request::Presets(crate::host::PresetsRequest::Delete(..))
                | Request::Saves(crate::host::SavesRequest::Delete(..)) => {
                    self.operations.push_back(PendingOperation::Delete)
                }
                _ => {}
            }
        }
    }
    fn queue(&mut self, op: ExitOp, out: &mut Vec<Request>) {
        self.ops.push(op.clone());
        out.push(Request::Queue(op));
        self.events.push(Event::Queued { from: None });
    }
}
/// Reduces one interaction and emits application requests.
pub(crate) fn reduce(state: &mut State, action: Action, out: &mut Vec<Request>) {
    let start = out.len();
    let feedback = (state.reducing == 0).then(|| {
        (sound::Feedback::observe(state, out), sound::interaction(state, &action), sound::write_cue(state, &action))
    });
    state.reducing += 1;
    reduce_inner(state, action, out);
    state.reducing -= 1;
    if let Some((feedback, input, write)) = feedback {
        state.track_operations(&out[start..]);
        feedback.finish(state, out, input, write);
    }
}

fn reduce_inner(state: &mut State, action: Action, out: &mut Vec<Request>) {
    if dialog::reduce(state, &action, out)
        || settings::reduce(state, &action, out)
        || saves::reduce(state, &action, out)
        || mods::reduce(state, &action, out)
        || pending::reduce(state, &action, out)
    {
        return;
    }
    match action {
        Action::Cue(cue) => out.push(Request::Cue(cue)),
        Action::NeedStickers(keys) => {
            let wanted: Vec<String> = keys
                .into_iter()
                .filter(|key| !state.stickers_asked.contains(key))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            if !wanted.is_empty() {
                state.stickers_asked.extend(wanted.iter().cloned());
                out.push(Request::Stickers { keys: wanted, shipped: state.shipped_stickers() });
            }
        }
        Action::NeedScreens => {
            if !state.screens_asked {
                state.screens_asked = true;
                out.push(Request::Screens);
            }
        }
        Action::NeedSoundDevices => {
            if !state.sound_devices_asked {
                state.sound_devices_asked = true;
                out.push(Request::SoundDevices);
            }
        }
        Action::NeedGpus => {
            if !state.gpus_asked {
                state.gpus_asked = true;
                out.push(Request::Gpus);
            }
        }
        Action::ChoosePicture(name) => out.push(Request::PickFile(FilePurpose::Picture(name))),
        Action::Tab(tab) => {
            if state.tab != tab {
                state.tab = tab;
                state.sheet = false;
                state.shelf = None;
                state.events.extend([Event::Spin, Event::Reveal]);
            }
            match tab {
                Tab::Saves if !state.requested_saves => {
                    state.requested_saves = true;
                    out.push(Request::Saves(crate::host::SavesRequest::List));
                }
                Tab::Mods if !state.requested_mods => {
                    state.requested_mods = true;
                    out.push(Request::Mods(crate::host::ModsRequest::List));
                }
                _ => {}
            }
        }
        Action::View(view) => {
            state.view = view;
            state.settings_search.clear();
            if view == SettingsView::Presets && !state.requested_presets {
                state.requested_presets = true;
                out.push(Request::Presets(crate::host::PresetsRequest::List));
            }
            if let SettingsView::Group(group) = view {
                state.group = Some(group);
                state.view = SettingsView::All;
                if let Some(entry) = crate::catalog::entries().find(|entry| entry.group == group) {
                    state.selected_setting = entry.key;
                }
                state.events.push(Event::ScrollToGroup(group));
            }
            if view != SettingsView::Presets {
                let visible = visible_settings(state);
                if !visible.iter().any(|entry| entry.key == state.selected_setting)
                    && let Some(first) = visible.first()
                {
                    state.selected_setting = first.key;
                }
            }
        }
        Action::Search(tab, text) => match tab {
            Tab::Settings => {
                state.settings_search = text;
                if state.view == SettingsView::Presets {
                    state.view = SettingsView::All;
                }
                let visible = visible_settings(state);
                if !visible.iter().any(|entry| entry.key == state.selected_setting)
                    && let Some(first) = visible.first()
                {
                    state.selected_setting = first.key;
                }
            }
            Tab::Saves => state.saves_search = text,
            Tab::Mods => state.mods_search = text,
        },
        Action::SelectSetting(key) => state.selected_setting = key,
        Action::SelectPreset(name) => state.selected_preset = name,
        Action::SelectSave(name) => {
            if state.owned_wanted(&name) {
                out.push(Request::Saves(SavesRequest::Owned(name.clone())));
            }
            state.selected_save = Some(name);
            state.shelf = None;
        }
        Action::SelectMod(id) => state.selected_mod = Some(id),
        Action::ScrollSpy(group) => state.group = Some(group),
        Action::SaveSort(sort) => state.save_sort = sort,
        Action::ModFilter(filter) => state.mod_filter = filter,
        Action::GotoSetting(key) => {
            state.tab = Tab::Settings;
            state.selected_setting = key;
            state.view = SettingsView::All;
            state.settings_search.clear();
            state.events.push(Event::Reveal);
        }
        Action::GotoSave => {
            reduce(state, Action::Tab(Tab::Saves), out);
            if let Some(snapshot) = &state.snapshot {
                state.selected_save = Some(snapshot.save.clone());
            }
            state.events.push(Event::Reveal);
        }
        Action::GotoMod(id) => {
            reduce(state, Action::Tab(Tab::Mods), out);
            state.selected_mod = Some(id);
            state.events.push(Event::Reveal);
        }
        Action::Close | Action::MenuKey => {
            state.dialog = None;
            state.sheet = false;
            state.shelf = None;
            state.capture = None;
            out.push(Request::Resume);
        }
        Action::Peek(on) => state.peek = on,
        Action::Sheet => state.sheet = !state.sheet,
        Action::Why(text) => state.toast(text, Tone::Info),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{
        Build, ModRow, ModStatus, ModsRequest, ModsView, Platform, PresetsRequest, Relative, Requirement,
    };
    use openosaka_config::Settings;

    fn state() -> State {
        let mut state = State::new();
        state.open(Snapshot {
            wallpaper: openosaka_config::Settings::default(),
            wallpaper_own: Vec::new(),
            ops: Vec::new(),
            mods_at_start: None,
            settings: Settings::default(),
            running: Settings::default(),
            forced: Vec::new(),
            platform: Platform::X11,
            build: Build { sound: true, mods: true, wallpaper: true },
            save: SaveName::default(),
            playing: None,
            catalogue: Vec::new(),
        });
        state
    }

    /// The shipped `audio.volume`, which the tests restore to.
    const DEFAULT_VOLUME: i64 = 50;

    fn model_pending(state: &State) -> Vec<String> {
        pending_items(state).into_iter().map(|item| item.text).collect()
    }

    #[test]
    fn choosing_the_clipped_window_or_borderless_turns_the_other_off() {
        let written = |requests: &[Request]| {
            requests
                .iter()
                .find_map(|request| match request {
                    Request::Write(pairs) => Some(pairs.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let mut state = state();
        let mut requests = Vec::new();
        reduce(&mut state, Action::Set("window.fullscreen", "borderless".into()), &mut requests);
        assert_eq!(written(&requests), [("window.fullscreen", Some("borderless".into()))]);
        requests.clear();
        reduce(&mut state, Action::Toggle("window.clip"), &mut requests);
        assert_eq!(
            written(&requests),
            [("window.clip", Some("true".into())), ("window.fullscreen", Some("windowed".into()))]
        );
        requests.clear();
        reduce(&mut state, Action::Set("window.fullscreen", "borderless".into()), &mut requests);
        assert_eq!(
            written(&requests),
            [("window.fullscreen", Some("borderless".into())), ("window.clip", Some("false".into()))]
        );
    }

    #[test]
    fn mod_completions_report_toggle_move_and_failure_independently() {
        use crate::host::{ModsRequest, Relative};

        let mut state = state();
        let mut out = Vec::new();
        state.track_operations(&[
            Request::Mods(ModsRequest::SetEnabled("a".into(), true)),
            Request::Mods(ModsRequest::Move("a".into(), Relative::After("b".into()))),
            Request::Mods(ModsRequest::SetEnabled("a".into(), false)),
            Request::Mods(ModsRequest::SetEnabled("b".into(), true)),
        ]);
        state.reply(Reply::Done(Ok("enabled".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::ToggleOn)]);
        out.clear();
        state.reply(Reply::Done(Ok("moved".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::Success)]);
        out.clear();
        state.reply(Reply::Done(Ok("disabled".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::ToggleOff)]);
        out.clear();
        state.reply(Reply::Done(Err("failed".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::Error)]);
    }

    #[test]
    fn settings_write_undo_and_refusal() {
        let mut state = state();
        let mut requests = Vec::new();
        reduce(&mut state, Action::Set("audio.volume", "35".into()), &mut requests);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(35)));
        state.reply(Reply::Written(Err("cannot write".into())), &mut requests);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(DEFAULT_VOLUME)));
        reduce(&mut state, Action::Set("graphics.antialiasing", "msaa4".into()), &mut requests);
        assert!(pending_setting(&state, crate::catalog::entry("graphics.antialiasing").expect("catalogue entry")));
        state.reply(Reply::Written(Ok(())), &mut requests);
        reduce(&mut state, Action::UndoSetting("graphics.antialiasing"), &mut requests);
        assert!(!pending_setting(&state, crate::catalog::entry("graphics.antialiasing").expect("catalogue entry")));
    }

    #[test]
    fn failed_earlier_write_does_not_erase_a_later_write() {
        let mut state = state();
        let mut requests = Vec::new();
        reduce(&mut state, Action::Set("audio.volume", "40".into()), &mut requests);
        reduce(&mut state, Action::Set("audio.volume", "30".into()), &mut requests);
        state.reply(Reply::Written(Err("first failed".into())), &mut requests);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(30)));
        state.reply(Reply::Written(Err("second failed".into())), &mut requests);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(DEFAULT_VOLUME)));
    }

    #[test]
    fn summaries_and_name_rules() {
        let path = openosaka_config::keys::key("paths.content").expect("path key");
        let list = openosaka_config::keys::key("game.speed_presets").expect("list key");
        assert_eq!(summary(path, Some(&toml::Value::String("/home/a/b/c".into()))), "…/c");
        assert_eq!(summary(list, Some(&toml::Value::Array(vec![toml::Value::Integer(1); 3]))), "3 steps");
        assert_eq!(crate::model::saves::name_rule("con").as_deref(), Some("con is a Windows device name."));
        assert_eq!(crate::model::saves::name_rule("try_2"), None);
    }

    #[test]
    fn playing_save_is_not_deleted_and_rename_waits() {
        let mut state = state();
        let mut requests = Vec::new();
        let name = SaveName::default();
        reduce(&mut state, Action::DeleteSaveConfirm(name.clone()), &mut requests);
        assert_eq!(requests, [Request::Cue(Cue::Error)]);
        requests.clear();
        reduce(&mut state, Action::RenameSaveConfirm(name, "new-name".into()), &mut requests);
        assert!(
            matches!(requests.as_slice(), [Request::Queue(ExitOp::RenamePlaying(to))] if to.as_str() == "new-name")
        );
    }

    #[test]
    fn a_new_visit_starts_from_the_operations_still_queued() {
        let mut state = State::new();
        state.open(Snapshot {
            wallpaper: openosaka_config::Settings::default(),
            wallpaper_own: Vec::new(),
            ops: vec![ExitOp::RenamePlaying(SaveName::new("kept").expect("a valid name"))],
            mods_at_start: None,
            settings: Settings::default(),
            running: Settings::default(),
            forced: Vec::new(),
            platform: Platform::X11,
            build: Build { sound: true, mods: true, wallpaper: true },
            save: SaveName::default(),
            playing: None,
            catalogue: Vec::new(),
        });
        assert_eq!(state.ops, [ExitOp::RenamePlaying(SaveName::new("kept").expect("a valid name"))]);
        let mut requests = Vec::new();
        reduce(&mut state, Action::RenameSaveConfirm(SaveName::default(), "later".into()), &mut requests);
        // The second rename replaces the first one instead of queueing next to it.
        assert!(matches!(requests.as_slice(), [Request::Unqueue(0), Request::Queue(ExitOp::RenamePlaying(_))]));
        assert_eq!(state.ops.len(), 1);
    }

    #[test]
    fn start_over_belongs_to_the_save_that_plays_and_not_to_the_next_one() {
        let mut state = state();
        let mut requests = Vec::new();
        let value = |state: &State, key: &str| state.values.get(key).cloned().flatten();
        reduce(&mut state, Action::PlaySave(SaveName::new("other").expect("a valid name")), &mut requests);
        reduce(&mut state, Action::StartOverConfirm, &mut requests);
        assert_eq!(value(&state, "game.save"), Some(toml::Value::String("default".into())));
        assert_eq!(value(&state, "game.initialize"), Some(toml::Value::Boolean(true)));
        reduce(&mut state, Action::PlaySave(SaveName::new("other").expect("a valid name")), &mut requests);
        assert_eq!(value(&state, "game.save"), Some(toml::Value::String("other".into())));
        assert_eq!(value(&state, "game.initialize"), Some(toml::Value::Boolean(false)));
    }

    #[test]
    fn the_save_chosen_for_the_next_start_is_not_deleted() {
        let mut state = state();
        let mut requests = Vec::new();
        let next = SaveName::new("next").expect("a valid name");
        reduce(&mut state, Action::PlaySave(next.clone()), &mut requests);
        requests.clear();
        reduce(&mut state, Action::DeleteSaveConfirm(next), &mut requests);
        assert_eq!(requests, [Request::Cue(Cue::Error)]);
    }

    #[test]
    fn the_wallpaper_can_have_a_value_of_its_own_that_the_game_never_reads() {
        let mut state = state();
        let mut requests = Vec::new();
        assert!(wallpaper_overridable("audio.volume"));
        assert!(wallpaper_overridable("audio.device"), "the wallpaper may play through another device");
        assert!(wallpaper_overridable("graphics.gpu"));
        assert!(!wallpaper_overridable("window.menu"), "a window-only setting has no wallpaper value");
        reduce(&mut state, Action::Override("audio.volume", true), &mut requests);
        assert_eq!(
            requests,
            [
                Request::WriteWallpaper(vec![("audio.volume", Some(DEFAULT_VOLUME.to_string()))]),
                Request::Cue(Cue::ToggleOn),
            ]
        );
        requests.clear();
        reduce(&mut state, Action::OnWallpaper(Box::new(Action::Set("audio.volume", "40".into()))), &mut requests);
        // The edit lands in the wallpaper's value and is written to the wallpaper's table; the shared value and the
        // running game stay as they were, and nothing waits for a restart.
        assert_eq!(
            requests,
            [Request::WriteWallpaper(vec![("audio.volume", Some("40".into()))]), Request::Cue(Cue::Apply),]
        );
        assert_eq!(state.wp["audio.volume"], Some(toml::Value::Integer(40)));
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(DEFAULT_VOLUME)));
        assert!(model_pending(&state).is_empty());
        // A refused write puts the wallpaper's previous value back.
        state.reply(Reply::WrittenWallpaper(Ok(())), &mut requests);
        state.reply(Reply::WrittenWallpaper(Err("cannot write".into())), &mut requests);
        assert_eq!(state.wp["audio.volume"], Some(toml::Value::Integer(DEFAULT_VOLUME)));
        requests.clear();
        reduce(&mut state, Action::Override("audio.volume", false), &mut requests);
        assert_eq!(requests, [Request::WriteWallpaper(vec![("audio.volume", None)]), Request::Cue(Cue::ToggleOff),]);
        assert!(!state.wp.contains_key("audio.volume"));
    }

    #[test]
    fn missing_mod_requirement_is_explained() {
        let row = ModRow {
            id: "child".into(),
            name: None,
            version: None,
            description: None,
            warnings: Vec::new(),
            position: Some(1),
            state: ModStatus::Ok,
            provides: Vec::new(),
            rule_changes: Vec::new(),
            requires: vec![Requirement { id: "parent".into(), version: None }],
            options: Vec::new(),
        };
        assert!(
            mod_problem(std::slice::from_ref(&row), &row)
                .is_some_and(|text| text.contains("parent") && text.contains("not installed"))
        );
    }
    #[test]
    fn disruptive_setting_waits_for_confirmation() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Set("window.menu", "original".into()), &mut out);
        assert_eq!(out, [Request::Cue(Cue::PanelOpen)]);
        out.clear();
        reduce(&mut state, Action::DialogPress(1), &mut out);
        assert!(
            matches!(out.as_slice(), [Request::Cue(Cue::Apply), Request::Write(pairs)] if pairs[0].0 == "window.menu")
        );
    }

    #[test]
    fn binding_conflict_and_forbidden_navigation() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Capture("controls.exit_key"), &mut out);
        reduce(&mut state, Action::Bind("Enter".into()), &mut out);
        assert!(state.capture_error.is_some());
        assert_eq!(out, [Request::Cue(Cue::Error)]);
        out.clear();
        reduce(&mut state, Action::Bind("F9".into()), &mut out);
        assert!(state.dialog.is_some());
        assert_eq!(out, [Request::Cue(Cue::PanelOpen)]);
        out.clear();
        reduce(&mut state, Action::DialogPress(1), &mut out);
        assert!(
            matches!(out.as_slice(), [Request::Cue(Cue::Apply), Request::Write(pairs)] if pairs.iter().any(|(key, value)| *key == "controls.speed_key" && value.as_deref() == Some("off")))
        );
    }

    #[test]
    fn recovery_is_queued_and_can_be_undone() {
        let mut state = state();
        let mut out = Vec::new();
        let name = SaveName::new("rescue").expect("valid name");
        state.saves = Some(vec![SaveRow {
            name: name.clone(),
            condition: crate::host::SaveCondition::NeedsRecovery,
            backup: true,
            in_use: false,
            modified: None,
        }]);
        reduce(&mut state, Action::PlaySave(name.clone()), &mut out);
        assert!(state.ops.contains(&ExitOp::RecoverSave(name)));
        reduce(&mut state, Action::UndoRecover, &mut out);
        assert!(state.ops.is_empty());
        assert!(out.iter().any(|r| matches!(r, Request::Unqueue(0))));
    }

    #[test]
    fn the_icons_of_the_list_wait_for_every_save_and_then_differ() {
        let mut state = state();
        let catalogue: Vec<_> = ["a", "b", "c"]
            .map(|key| crate::host::CatalogueItem {
                label: None,
                key: key.into(),
                class: crate::host::ItemClass::Room,
                price: 1,
            })
            .to_vec();
        state.snapshot.as_mut().expect("opened").catalogue = catalogue;
        let names = ["one", "two"].map(|text| SaveName::new(text).expect("valid name"));
        let rows = names
            .iter()
            .map(|name| SaveRow {
                name: name.clone(),
                condition: crate::host::SaveCondition::Ready { balance: 0, owned: 3, items: 3, cleared: false },
                backup: false,
                in_use: false,
                modified: None,
            })
            .collect();
        let mut out = Vec::new();
        state.reply(Reply::Saves(rows), &mut out);
        let asked = |out: &[Request], name: &SaveName| out.contains(&Request::Saves(SavesRequest::Owned(name.clone())));
        assert!(names.iter().all(|name| asked(&out, name)), "the list reads every save, not only the chosen one");
        assert!(state.save_items.is_empty());

        let all = || crate::host::Owned { items: vec!["a".into(), "b".into(), "c".into()], kept: Vec::new() };
        state.reply(Reply::Owned(names[0].clone(), Ok(all())), &mut out);
        assert!(state.save_items.is_empty(), "no choice is made while a save is still unread");
        state.reply(Reply::Owned(names[1].clone(), Ok(all())), &mut out);
        assert_eq!(state.save_items.len(), 2);
        assert_ne!(state.save_items[&names[0]][0], state.save_items[&names[1]][0]);
    }

    #[test]
    fn a_window_side_is_saved_together_with_the_other() {
        let mut state = state();
        state.values.insert("window.height", Some(toml::Value::Integer(600)));
        let mut out = Vec::new();
        reduce(&mut state, Action::SizeSet("window.width", 1024), &mut out);
        assert!(
            matches!(out.as_slice(), [Request::Write(pairs), Request::Cue(Cue::Apply)]
                if pairs.as_slice() == [("window.width", Some("1024".to_owned())), ("window.height", Some("600".to_owned()))]),
            "{out:?}"
        );
    }

    #[test]
    fn the_graphics_cards_are_asked_for_once_and_a_picked_picture_sets_the_setting() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::NeedGpus, &mut out);
        reduce(&mut state, Action::NeedGpus, &mut out);
        assert_eq!(out, [Request::Gpus]);
        assert!(!state.gpus_wanted());
        let card = crate::host::GpuCard { name: "Card".into(), kind: crate::host::GpuKind::Discrete };
        state.reply(Reply::Gpus(vec![card.clone()]), &mut out);
        assert_eq!(state.gpus, Some(vec![card]));

        out.clear();
        reduce(&mut state, Action::NeedSoundDevices, &mut out);
        reduce(&mut state, Action::NeedSoundDevices, &mut out);
        assert_eq!(out, [Request::SoundDevices], "the devices are asked for once");
        let speakers = crate::host::SoundDevice { name: "Speakers".into(), default: true };
        state.reply(Reply::SoundDevices(vec![speakers.clone()]), &mut out);
        assert_eq!(state.sound_devices, Some(vec![speakers]));

        out.clear();
        reduce(&mut state, Action::ChoosePicture("window.splash"), &mut out);
        assert_eq!(out, [Request::PickFile(FilePurpose::Picture("window.splash"))]);
        out.clear();
        state.reply(Reply::Picked(FilePurpose::Picture("window.splash"), Some("/a/b.png".into())), &mut out);
        assert!(matches!(out.as_slice(), [Request::Write(pairs), Request::Cue(Cue::Apply)]
                if pairs[0] == ("window.splash", Some("/a/b.png".to_owned()))));
    }

    #[test]
    fn the_wallpaper_screens_are_all_one_or_several() {
        let screen = |name: &str| crate::host::Screen { name: name.into(), size: (1920, 1080) };
        let known = [screen("DP-1"), screen("HDMI-A-1"), screen("eDP-1")];
        let check = |current: &str, toggled: &str, expected: &str| {
            assert_eq!(screen_value(current, toggled, &known), expected, "{current} then {toggled}");
        };
        check("all", "HDMI-A-1", "HDMI-A-1");
        check("HDMI-A-1", "DP-1", "DP-1,HDMI-A-1");
        check("HDMI-A-1", "HDMI-A-1", "all");
        check("DP-1,HDMI-A-1", "DP-1", "HDMI-A-1");
        check("DP-1,HDMI-A-1", "eDP-1", "all");
        check("HDMI-A-1,DP-1", "eDP-1", "all");
        check("DP-9", "DP-1", "DP-1,DP-9");
        check("DP-9", "DP-9", "all");
        assert_eq!(screen_value("all", "DP-1", &[]), "DP-1", "with no screen known, a name is taken as it is");
        assert_eq!(screen_value("DP-1", "Dell, 27", &[]), "DP-1,Dell\\, 27", "a comma of a name is written escaped");
        assert_eq!(screen_value("DP-1,Dell\\, 27", "DP-1", &[]), "Dell\\, 27", "and read back as one name");
    }

    #[test]
    fn the_screens_are_asked_for_once() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::NeedScreens, &mut out);
        reduce(&mut state, Action::NeedScreens, &mut out);
        assert_eq!(out, [Request::Screens]);
        state.reply(Reply::Screens(vec![crate::host::Screen { name: "DP-1".into(), size: (1, 1) }]), &mut out);
        assert_eq!(state.screens.as_deref().map(<[_]>::len), Some(1));
    }

    #[test]
    fn nearest_preset_counts_target_differences() {
        let mut state = state();
        let preset = PresetRow { name: "original".into(), built_in: true, values: vec![("audio.volume", "50".into())] };
        state.values.insert("audio.volume", Some(toml::Value::Integer(49)));
        let presets = [preset];
        let (nearest, changes) = nearest_preset(&state, &presets).expect("preset");
        assert_eq!((&*nearest.name, changes), ("original", 1));
    }

    #[test]
    fn slider_clamps_and_restart_covers_the_menu_with_the_busy_screen() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Drag("interface.menu_dim", "1000".into()), &mut out);
        assert_eq!(state.values["interface.menu_dim"], Some(toml::Value::Integer(60)));
        out.clear();
        reduce(&mut state, Action::Restart, &mut out);
        assert!(state.busy.is_some(), "the busy screen covers the menu while the game saves");
        assert_eq!(out, [Request::Restart], "nothing waits before the game restarts");
    }

    #[test]
    fn quit_asks_the_game_to_quit_at_once() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Quit, &mut out);
        assert_eq!(out, [Request::Cue(Cue::PanelOpen)], "the first press only opens a dialog");
        assert!(state.dialog.is_some());
        out.clear();
        reduce(&mut state, Action::QuitConfirm, &mut out);
        assert_eq!(out, [Request::Quit]);
    }
    #[test]
    fn a_refused_name_keeps_the_dialog_open_and_asks_for_nothing() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::NewSave, &mut out);
        out.clear();
        reduce(&mut state, Action::DialogInput("con".into()), &mut out);
        reduce(&mut state, Action::DialogPress(1), &mut out);
        assert_eq!(
            state.dialog.as_ref().map(|dialog| dialog.input.as_ref().map(|input| input.value.as_str())),
            Some(Some("con"))
        );
        assert!(out.is_empty());
    }

    #[test]
    fn mod_version_and_resource_conflicts_are_reported() {
        let base = ModRow {
            id: "base".into(),
            name: None,
            version: Some("1".into()),
            description: None,
            warnings: Vec::new(),
            position: Some(0),
            state: ModStatus::Ok,
            provides: vec![crate::host::Provided { path: "room".into(), replaces_base: false }],
            rule_changes: Vec::new(),
            requires: vec![],
            options: Vec::new(),
        };
        let mut child = ModRow {
            id: "child".into(),
            name: None,
            version: Some("1".into()),
            description: None,
            warnings: Vec::new(),
            position: Some(1),
            state: ModStatus::Ok,
            provides: base.provides.clone(),
            rule_changes: Vec::new(),
            requires: vec![Requirement { id: "base".into(), version: Some("2".into()) }],
            options: Vec::new(),
        };
        let rows = [base.clone(), child.clone()];
        assert!(!req_status(&rows, &child, &child.requires[0]).ok);
        assert!(mod_problem(&rows, &child).expect("version mismatch").contains("version"));
        child.requires[0].version = Some("1".into());
        let rows = [base, child.clone()];
        assert_eq!(overlaps(&rows, &child, &[])[0].1, ["base", "child"]);
    }
    #[test]
    fn preset_application_can_be_undone() {
        let mut state = state();
        let mut out = Vec::new();
        state.presets = Some(vec![PresetRow {
            name: "quiet".into(),
            built_in: false,
            values: vec![("audio.volume", "20".into())],
        }]);
        reduce(&mut state, Action::PresetApply("quiet".into()), &mut out);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(20)));
        reduce(&mut state, Action::UndoSnapshot(0), &mut out);
        assert_eq!(state.values["audio.volume"], Some(toml::Value::Integer(DEFAULT_VOLUME)));
    }

    #[test]
    fn removing_a_mod_requires_confirmation_and_can_be_unqueued() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::RemoveMod("hat".into()), &mut out);
        assert_eq!(out, [Request::Cue(Cue::PanelOpen)]);
        reduce(&mut state, Action::DialogPress(1), &mut out);
        assert_eq!(state.ops, [ExitOp::ModRemove("hat".into())]);
        reduce(&mut state, Action::Unqueue(0), &mut out);
        assert!(state.ops.is_empty());
        assert!(out.contains(&Request::Unqueue(0)));
    }
    #[test]
    fn done_replies_follow_the_operation_fifo() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::PresetSave("quiet".into()), &mut out);
        reduce(&mut state, Action::NewSaveConfirm("new".into(), true), &mut out);
        state.reply(Reply::Done(Ok("saved preset".into())), &mut out);
        assert!(!out.iter().any(|r| matches!(r, Request::Write(_))));
        state.reply(Reply::Done(Ok("created save".into())), &mut out);
        assert!(out.iter().any(|r| matches!(r, Request::Write(pairs) if pairs.iter().any(|(key, value)| *key == "game.save" && value.as_deref() == Some("new")))));
    }

    fn mod_row(id: &str, name: Option<&str>, status: ModStatus) -> ModRow {
        ModRow {
            id: id.into(),
            name: name.map(Into::into),
            version: None,
            description: None,
            warnings: Vec::new(),
            position: None,
            state: status,
            provides: Vec::new(),
            rule_changes: Vec::new(),
            requires: Vec::new(),
            options: Vec::new(),
        }
    }

    fn mods_view(rows: &[(&str, ModStatus)]) -> ModsView {
        ModsView {
            mods: rows.iter().map(|(id, status)| mod_row(id, None, status.clone())).collect(),
            conflicts: Vec::new(),
        }
    }

    fn save_row(name: &str) -> SaveRow {
        SaveRow {
            name: SaveName::new(name).expect("valid name"),
            condition: crate::host::SaveCondition::Ready { balance: 0, owned: 0, items: 0, cleared: false },
            backup: false,
            in_use: false,
            modified: None,
        }
    }

    #[test]
    fn a_waiting_operation_reads_as_one_sentence() {
        let check = |op: ExitOp, expected: &str| {
            let mut state = state();
            state.mods =
                Some(ModsView { mods: vec![mod_row("hat", Some("Fancy hat"), ModStatus::Ok)], conflicts: Vec::new() });
            state.ops = vec![op];
            let items = pending_items(&state);
            assert_eq!(items.len(), 1, "{items:?}");
            assert_eq!((items[0].text.as_str(), items[0].place), (expected, "Runs when the game ends"));
        };
        let name = |text: &str| SaveName::new(text).expect("valid name");
        check(ExitOp::RenamePlaying(name("new-name")), "Rename default to new-name");
        check(ExitOp::ModAdd("/home/a/fancy.zip".into()), "Install fancy.zip");
        check(
            ExitOp::ModUpdate { id: "hat".into(), path: "/home/a/hat-2.zip".into() },
            "Update Fancy hat from hat-2.zip",
        );
        check(ExitOp::RecoverSave(name("rescue")), "Restore rescue from its backup");
        check(ExitOp::ModBuild("hat".into()), "Rebuild Fancy hat");
        check(ExitOp::ModRemove("gone".into()), "Remove gone");
    }

    #[test]
    fn a_waiting_setting_names_the_value_it_leaves_and_the_one_it_takes() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Set("graphics.antialiasing", "msaa4".into()), &mut out);
        let items = pending_items(&state);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, "Edge smoothing: Off to 4\u{d7}");
        assert_eq!(items[0].place, "Saved in the settings file");
    }

    #[test]
    fn a_waiting_mod_switch_says_which_way_it_turns() {
        let mut state = state();
        state.mods_running = Some(mods_view(&[("a", ModStatus::Ok), ("b", ModStatus::Disabled)]));
        state.mods = Some(mods_view(&[("b", ModStatus::Ok), ("a", ModStatus::Disabled)]));
        assert_eq!(model_pending(&state), ["Turn b on", "Turn a off"]);
    }

    #[test]
    fn turning_a_mod_off_is_one_change_and_not_a_change_of_order() {
        let mut state = state();
        state.mods_running = Some(mods_view(&[("a", ModStatus::Ok), ("b", ModStatus::Ok), ("c", ModStatus::Ok)]));
        // The list puts the mods that are off after the load order.
        state.mods = Some(mods_view(&[("a", ModStatus::Ok), ("c", ModStatus::Ok), ("b", ModStatus::Disabled)]));
        assert_eq!(model_pending(&state), ["Turn b off"]);
        let mut out = Vec::new();
        reduce(&mut state, Action::UndoModToggle("b".into()), &mut out);
        assert_eq!(
            out,
            [
                Request::Mods(ModsRequest::SetEnabled("b".into(), true)),
                Request::Mods(ModsRequest::Move("b".into(), Relative::Before("c".into()))),
            ],
            "a mod that comes back goes where it was"
        );
    }

    #[test]
    fn undoing_a_new_order_moves_only_mods_that_are_on_in_both_lists() {
        let mut state = state();
        state.mods_running = Some(mods_view(&[("a", ModStatus::Ok), ("b", ModStatus::Ok), ("c", ModStatus::Ok)]));
        state.mods = Some(mods_view(&[("c", ModStatus::Ok), ("a", ModStatus::Ok), ("b", ModStatus::Disabled)]));
        assert_eq!(model_pending(&state), ["Turn b off", "Mod load order"]);
        let mut out = Vec::new();
        reduce(&mut state, Action::UndoModOrder, &mut out);
        assert_eq!(out, [Request::Mods(ModsRequest::Move("c".into(), Relative::After("a".into())))]);
    }

    #[test]
    fn a_preset_that_leaves_no_way_back_asks_before_it_applies() {
        let mut state = state();
        let mut out = Vec::new();
        state.presets = Some(vec![PresetRow {
            name: "original".into(),
            built_in: true,
            values: vec![("audio.volume", "20".into()), ("window.menu", "original".into())],
        }]);
        reduce(&mut state, Action::PresetApply("original".into()), &mut out);
        assert_eq!(out, [Request::Cue(Cue::PanelOpen)], "nothing is written before the answer");
        assert!(state.dialog.as_ref().is_some_and(|dialog| dialog.text.contains("no way back to this menu")));
        reduce(&mut state, Action::DialogPress(1), &mut out);
        let written = out.iter().find_map(|request| match request {
            Request::Write(pairs) => Some(pairs.iter().map(|(key, _)| *key).collect::<Vec<_>>()),
            _ => None,
        });
        assert_eq!(written, Some(vec!["audio.volume", "window.menu"]));
    }

    #[test]
    fn a_new_preset_holds_no_machine_setting_and_both_sides_of_the_window() {
        let mut state = state();
        let mut out = Vec::new();
        state.values.insert("window.width", Some(toml::Value::Integer(1024)));
        state.values.insert("paths.content", Some(toml::Value::String("/somewhere".into())));
        let mut keys = settings::preset_keys(&state);
        keys.sort_unstable();
        assert_eq!(keys, ["window.height", "window.width"]);
        reduce(&mut state, Action::PresetSave("wide".into()), &mut out);
        assert!(
            matches!(out.as_slice(), [Request::Presets(PresetsRequest::Create { name, keys })] if name == "wide" && keys.len() == 2)
        );
        // With only a machine setting changed there is nothing to save, and the button says so.
        state.values.insert(
            "window.width",
            settings::default_of(openosaka_config::keys::key("window.width").expect("key")).cloned(),
        );
        reduce(&mut state, Action::PresetNew, &mut out);
        let dialog = state.dialog.as_ref().expect("dialog");
        assert!(dialog.buttons[1].disabled);
    }

    #[test]
    fn the_cached_defaults_are_the_registry_defaults() {
        for key in openosaka_config::keys::keys() {
            assert_eq!(settings::default_of(key).cloned(), key.default_value(), "{}", key.name);
        }
    }

    #[test]
    fn a_save_name_is_judged_by_its_characters_before_its_length() {
        let check = |name: &str, expected: Option<&str>| {
            assert_eq!(saves::name_rule(name).as_deref(), expected, "{name}");
        };
        let characters = Some("Lowercase letters, digits, - and _, starting with a letter or a digit.");
        check(&"\u{3042}".repeat(22), characters);
        check(&"a".repeat(64), None);
        check(&"a".repeat(65), Some("At most 64 characters."));
    }

    #[test]
    fn a_name_made_from_another_always_fits() {
        let mut state = state();
        let long = "a".repeat(64);
        let copy = saves::unique_name(&state, &long, "-copy");
        assert!(SaveName::new(&copy).is_ok() && copy.ends_with("-copy"), "{copy}");
        state.saves = Some(vec![save_row(&copy)]);
        let second = saves::unique_name(&state, &long, "-copy");
        assert!(SaveName::new(&second).is_ok() && second.ends_with("-copy-2"), "{second}");
    }

    #[test]
    fn the_rename_dialog_speaks_of_the_game_ending_only_for_the_save_that_plays() {
        let mut state = state();
        let mut out = Vec::new();
        let text = |state: &State| state.dialog.as_ref().map(|dialog| dialog.text.clone()).unwrap_or_default();
        reduce(&mut state, Action::RenameSave(SaveName::default()), &mut out);
        assert!(text(&state).contains("when the game ends"));
        reduce(&mut state, Action::RenameSave(SaveName::new("other").expect("valid name")), &mut out);
        assert!(!text(&state).contains("game ends"), "{}", text(&state));
    }

    #[test]
    fn quit_counts_its_waiting_changes_in_the_singular_too() {
        let check = |waiting: usize, expected: &str| {
            let mut state = state();
            let mut out = Vec::new();
            state.ops = (0..waiting).map(|n| ExitOp::ModBuild(format!("mod{n}"))).collect();
            reduce(&mut state, Action::Quit, &mut out);
            assert_eq!(state.dialog.as_ref().map(|dialog| dialog.text.as_str()), Some(expected));
        };
        check(1, "1 change waits for the next start.");
        check(2, "2 changes wait for the next start.");
    }

    #[test]
    fn zoom_takes_the_wheel_and_nothing_else() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::Capture("controls.zoom_key"), &mut out);
        reduce(&mut state, Action::Bind("F9".into()), &mut out);
        assert!(state.capture_error.is_some() && state.capture.is_some(), "a refusal is shown beside the key cap");
        assert_eq!(out, [Request::Cue(Cue::Error)]);
        out.clear();
        reduce(&mut state, Action::Bind("ctrl+wheel".into()), &mut out);
        assert!(
            matches!(out.as_slice(), [Request::Write(pairs), Request::Cue(Cue::Apply)] if pairs[0].0 == "controls.zoom_key")
        );
    }

    #[test]
    fn the_application_relists_after_an_operation_and_the_menu_does_not_ask_again() {
        let mut state = state();
        let mut out = Vec::new();
        reduce(&mut state, Action::NewSaveConfirm("new".into(), false), &mut out);
        out.clear();
        state.reply(Reply::Done(Ok("made".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::Success)]);

        state.mods = Some(mods_view(&[("a", ModStatus::Ok)]));
        reduce(&mut state, Action::ToggleMod("a".into()), &mut out);
        out.clear();
        state.reply(Reply::Done(Err("refused".into())), &mut out);
        assert_eq!(out, [Request::Cue(Cue::Error)]);

        // An export changes no save: the one list the menu still asks for.
        let name = SaveName::default();
        state.reply(Reply::Picked(FilePurpose::ExportSave(name), Some("/a/b.save".into())), &mut out);
        out.clear();
        state.reply(Reply::Done(Ok("written".into())), &mut out);
        assert_eq!(out, [Request::Saves(SavesRequest::List), Request::Cue(Cue::Success)]);
    }

    #[test]
    fn feedback_follows_the_change_instead_of_every_action() {
        let mut state = state();
        let mut out = Vec::new();
        let mut check = |action, expected| {
            out.clear();
            reduce(&mut state, action, &mut out);
            let cues = out.iter().filter_map(|request| match request {
                Request::Cue(cue) => Some(*cue),
                _ => None,
            });
            assert!(cues.eq(expected), "{out:?}");
        };
        check(Action::Tab(Tab::Settings), None);
        check(Action::Tab(Tab::Saves), Some(Cue::Tab));
        check(Action::Tab(Tab::Saves), None);
        check(Action::SaveSort(SaveSort::Name), Some(Cue::Section));
        check(Action::SaveSort(SaveSort::Name), None);
        check(Action::GotoMod("other".into()), Some(Cue::Tab));
        check(Action::GotoMod("another".into()), Some(Cue::Row));
        check(Action::SelectMod("another".into()), None);
        check(Action::SelectMod("other".into()), Some(Cue::Row));
        check(Action::Tab(Tab::Settings), Some(Cue::Tab));
        check(Action::Search(Tab::Saves, "old".into()), None);
        check(Action::Toggle("audio.mute_when_hidden"), Some(Cue::ToggleOff));
        check(Action::Toggle("audio.mute_when_hidden"), Some(Cue::ToggleOn));
        check(Action::Set("audio.volume", "100".into()), Some(Cue::Apply));
        check(Action::Step("audio.volume", 1.0), None);
        check(Action::Step("audio.volume", -1.0), Some(Cue::StepDown));
        check(Action::Step("audio.volume", 1.0), Some(Cue::StepUp));
        check(Action::Sheet, Some(Cue::PanelOpen));
        check(Action::Sheet, Some(Cue::PanelClose));
        check(Action::Why("Unavailable here".into()), Some(Cue::Notice));
    }

    #[test]
    fn deleting_a_save_sounds_done_only_after_the_file_is_removed() {
        let mut state = state();
        let mut out = Vec::new();
        let name = SaveName::new("spare").expect("a valid name");
        for (result, expected) in [(Err("refused".into()), Cue::Error), (Ok("removed".into()), Cue::Delete)] {
            reduce(&mut state, Action::DeleteSave(name.clone()), &mut out);
            assert_eq!(out, [Request::Cue(Cue::PanelOpen)]);
            out.clear();
            reduce(&mut state, Action::DialogPress(1), &mut out);
            assert!(out.contains(&Request::Saves(SavesRequest::Delete(name.clone()))));
            assert!(!out.contains(&Request::Cue(Cue::Delete)));
            out.clear();
            state.reply(Reply::Done(result), &mut out);
            assert_eq!(out, [Request::Cue(expected)]);
            out.clear();
        }
    }
}
