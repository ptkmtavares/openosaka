//! The saves of a player: one profile directory per named save inside the saves directory, listed, created, copied,
//! renamed, deleted, exported and imported without starting the game.
//!
//! A save exists when its folder holds a primary or a backup file. The `default` save is the one the game creates on its
//! own at the end of the first run; every other save is made here, so that a mistyped name never starts a new game.
//! Renaming and deleting take the profile lock first ([`crate::persistence::lease`]): a save that a session has open is
//! never touched. What a save holds is read without the lock, which is safe because the primary is only ever replaced
//! atomically.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use openosaka_config::SaveName;
use openosaka_content::native_save::{MAX_FILE_SIZE, encode_native_save, parse_native_save};
use openosaka_content::save::ProgressView;
use openosaka_scene::scene::SceneSetup;
use openosaka_sim::Tables;
use openosaka_sim::counters::{CounterRecord, Counters};
use openosaka_sim::items::from_save;
use openosaka_sim::simulation::Items;

use crate::persistence::{
    BACKUP, Inspection, PRIMARY, ProfileStore, Slot, StoreError, ValidationError, inspect, lease, rename_new,
};
use crate::world::{ProfileError, fresh_image, install_profile_image, validate_image};

/// The status word of an item the player owns. Source: `openosaka_sim::items::from_save` (`status == 1`).
const OWNED_STATUS: u32 = 1;

/// How far a save has got, as the first screen of the game would show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The balance.
    pub balance: u32,
    /// How many items the player owns.
    pub owned: usize,
    /// How many items the save keeps a state for.
    pub items: usize,
    /// How many of the items the game sells (with a price) it owns: what the game's completion percent counts.
    pub priced_owned: usize,
    /// How many items the game sells.
    pub priced: usize,
    /// The game was finished: see [`OwnedItems::cleared`].
    pub cleared: bool,
}

/// What a save's primary file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// A valid save.
    Ready(Progress),
    /// There is no primary but there is a backup: a recovery restores it.
    NeedsRecovery,
    /// The primary does not pass validation; the reason.
    Damaged(String),
    /// The primary was written by a newer version of the game; the version.
    NewerVersion(u32),
    /// The folder could not be read; the reason.
    Unreadable(String),
}

/// The items a save holds that its player can see: those it owns and the ones of mods that are not installed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnedItems {
    /// The keys of the owned items that have a price, in registry order. Items the game gives every save for nothing
    /// (the door, the chair, the television and the first clothes) have none and are left out.
    pub items: Vec<String>,
    /// The keys of the owned items a mod gives and the shop does not sell (`offered = false`), in registry order. A garment
    /// made for another body than the one in force is not among them.
    pub gifts: Vec<String>,
    /// The keys of owned items that no installed ruleset declares: a mod's items the save keeps until the mod is back.
    pub kept: Vec<String>,
    /// Osaka has the new television: she took the shop's last offer, which plays the ending. The completion percent
    /// cannot tell, because it is already full before that offer and falls again when she eats a snack.
    pub cleared: bool,
}

/// The item of the shop's last offer. The television of the room is the new one while she owns it. Source: receiver
/// `ending`, vtable `004e5550`; the gates of `Tv` and `tv2003lcdvc`, `004452a0`.
const ENDING: &str = "ending";

impl OwnedItems {
    /// What `items` holds, as the registry of `tables` names it. Source: `Items::active` (the supplier activation
    /// `P(k)`, status 1 in the save) and `Items::unknown_saved`.
    pub fn of(tables: &Tables<'_>, items: &Items<'_>) -> Self {
        Self {
            items: tables
                .receivers()
                .iter()
                .filter(|&&(key, _, price)| tables.is_collectible(key, price) && items.active(key))
                .map(|&(key, ..)| key.to_owned())
                .collect(),
            gifts: tables
                .receivers()
                .iter()
                .filter(|&&(key, ..)| !tables.is_offered(key) && tables.fits(key) && items.active(key))
                .map(|&(key, ..)| key.to_owned())
                .collect(),
            kept: items
                .unknown_saved
                .iter()
                .filter(|(_, status)| *status == OWNED_STATUS)
                .map(|(key, _)| key.clone())
                .collect(),
            cleared: items.active(ENDING),
        }
    }
}

/// A counter a save holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCount {
    /// `<mod>:<slug>`.
    pub name: String,
    /// Its value.
    pub value: u32,
    /// Whether a rule in force declares it; one that none declares is of a mod that is off.
    pub applied: bool,
}

/// What [`Saves::grant`] left out of the new file for lack of room, of the mods that are off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dropped {
    /// Owned or bought items.
    pub items: usize,
    /// Counters.
    pub counters: usize,
}

/// One save, as it is on disk now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveInfo {
    /// The save's name.
    pub name: SaveName,
    /// Its folder.
    pub dir: PathBuf,
    /// What the primary file is.
    pub condition: Condition,
    /// A backup file exists.
    pub backup: bool,
    /// When the primary was last written, where the platform says.
    pub modified: Option<SystemTime>,
    /// A session has the save open.
    pub in_use: bool,
}

/// Why a save operation was refused or failed.
#[derive(Debug)]
pub enum SavesError {
    /// No save has this name.
    Unknown {
        /// The name asked for.
        name: SaveName,
        /// The saves that exist.
        available: Vec<SaveName>,
    },
    /// A save of this name exists and is never replaced.
    Exists {
        /// The name that is taken.
        name: SaveName,
    },
    /// No item of this key is declared by the rules in force.
    UnknownItem {
        /// The key asked for.
        key: String,
    },
    /// No counter of this name is declared by the rules in force.
    UnknownCounter {
        /// The name asked for.
        name: String,
    },
    /// The file to import is not a save this version reads.
    Image {
        /// The file.
        path: PathBuf,
        /// Why it was rejected.
        error: ValidationError,
    },
    /// The file to export to exists and is never replaced.
    FileExists {
        /// The file in the way.
        path: PathBuf,
    },
    /// The profile store refused: the save is in use, a path is unsafe or a file failed validation.
    Store(StoreError),
    /// A save could not be built or installed.
    Profile(ProfileError),
    /// A file operation failed.
    Io {
        /// The file or folder.
        path: PathBuf,
        /// What was being done.
        operation: &'static str,
        /// The underlying error.
        source: io::Error,
    },
}

impl fmt::Display for SavesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { name, available } if available.is_empty() => {
                write!(f, "no save named `{name}`; there are no saves yet")
            }
            Self::Unknown { name, available } => {
                let names: Vec<&str> = available.iter().map(SaveName::as_str).collect();
                write!(f, "no save named `{name}`; saves: {}", names.join(", "))
            }
            Self::Exists { name } => write!(f, "a save named `{name}` already exists"),
            Self::UnknownItem { key } => {
                write!(f, "no item `{key}` in the rules in force; `openosaka mod targets items` lists them")
            }
            Self::UnknownCounter { name } => {
                write!(f, "no counter `{name}` in the rules in force; the mod that declares it must be applied")
            }
            Self::Image { path, error } => write!(f, "{} is not a save this version can read: {error}", path.display()),
            Self::FileExists { path } => write!(f, "{} already exists; it is never replaced", path.display()),
            Self::Store(error) => write!(f, "{error}"),
            Self::Profile(error) => write!(f, "{error}"),
            Self::Io { path, operation, source } => write!(f, "{operation} {}: {source}", path.display()),
        }
    }
}

impl std::error::Error for SavesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Image { error, .. } => Some(error),
            Self::Store(source) => Some(source),
            Self::Profile(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            Self::Unknown { .. }
            | Self::Exists { .. }
            | Self::UnknownItem { .. }
            | Self::UnknownCounter { .. }
            | Self::FileExists { .. } => None,
        }
    }
}

impl From<StoreError> for SavesError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<ProfileError> for SavesError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}

/// The saves directory, validating images against the item tables of `tables`.
#[derive(Debug, Clone)]
pub struct Saves<'t> {
    root: PathBuf,
    tables: &'t Tables<'t>,
}

impl<'t> Saves<'t> {
    /// The saves in `root`; nothing is read or created.
    pub fn at(root: &Path, tables: &'t Tables<'t>) -> Self {
        Self { root: root.to_owned(), tables }
    }

    /// The folder of the save `name`, which may not exist.
    pub fn dir_of(&self, name: &SaveName) -> PathBuf {
        self.root.join(name.as_str())
    }

    /// Whether a save of this name exists: its folder (not a link) holds a primary or a backup file.
    pub fn exists(&self, name: &SaveName) -> bool {
        let dir = self.dir_of(name);
        fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) && holds_save(&dir)
    }

    /// The names of the saves that exist, in order.
    pub fn names(&self) -> Result<Vec<SaveName>, SavesError> {
        let listing = match fs::read_dir(&self.root) {
            Ok(listing) => listing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(SavesError::Io { path: self.root.clone(), operation: "list", source }),
        };
        let mut names = Vec::new();
        for entry in listing {
            let entry =
                entry.map_err(|source| SavesError::Io { path: self.root.clone(), operation: "list", source })?;
            if let Some(name) = entry.file_name().to_str().and_then(|text| SaveName::new(text).ok())
                && self.exists(&name)
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// Every save, in the order of [`Saves::names`].
    pub fn list(&self) -> Result<Vec<SaveInfo>, SavesError> {
        Ok(self.names()?.into_iter().map(|name| self.describe(name)).collect())
    }

    /// The save `name`, or [`SavesError::Unknown`].
    pub fn info(&self, name: &SaveName) -> Result<SaveInfo, SavesError> {
        self.require(name)?;
        Ok(self.describe(name.clone()))
    }

    /// The items of the save `name`, from its primary file.
    ///
    /// # Errors
    ///
    /// The save is unknown, or its file is damaged, needs a recovery or was written by a newer version.
    pub fn owned_items(&self, name: &SaveName) -> Result<OwnedItems, SavesError> {
        let image = self.image(name)?;
        let save = parse_native_save(&image).map_err(|error| SavesError::Image {
            path: self.dir_of(name).join(PRIMARY),
            error: ValidationError::Invalid(error.to_string()),
        })?;
        Ok(OwnedItems::of(self.tables, &from_save(self.tables, &save.items)))
    }

    /// The counters of the save `name`, from its primary file, in name order.
    ///
    /// # Errors
    ///
    /// As [`Saves::owned_items`].
    pub fn counters(&self, name: &SaveName) -> Result<Vec<SavedCount>, SavesError> {
        let image = self.image(name)?;
        let save = parse_native_save(&image).map_err(|error| SavesError::Image {
            path: self.dir_of(name).join(PRIMARY),
            error: ValidationError::Invalid(error.to_string()),
        })?;
        let declared = &self.tables.ruleset().tables().counters;
        Ok(save
            .counters
            .iter()
            .map(|counter| SavedCount {
                name: counter.name.to_owned(),
                value: counter.value,
                applied: declared.iter().any(|def| def.name == counter.name),
            })
            .collect())
    }

    /// Gives the save `name` the items `keys`, sets the counters `counts` and, with `money`, its balance, holding the
    /// session lock. The previous file becomes the backup. Returns what of the mods that are off the new file has no
    /// room for.
    ///
    /// # Errors
    ///
    /// The save is unknown, open in a session, or does not read, or the rules in force declare no item of one of `keys`
    /// or no counter of one of `counts`; nothing is written then.
    pub fn grant(
        &self,
        name: &SaveName,
        keys: &[String],
        counts: &[(String, u32)],
        money: Option<u32>,
    ) -> Result<Dropped, SavesError> {
        self.require(name)?;
        let dir = self.dir_of(name);
        let setup = SceneSetup::source();
        let validate = |bytes: &[u8]| validate_image(self.tables, bytes, &setup);
        let mut store = ProfileStore::open(&dir, &[], false, validate)?;
        let image = store.current_image().ok_or_else(|| StoreError::RecoveryRequired { backup: dir.join(BACKUP) })?;
        let invalid =
            |reason: String| SavesError::Image { path: dir.join(PRIMARY), error: ValidationError::Invalid(reason) };
        let save = parse_native_save(&image).map_err(|error| invalid(error.to_string()))?;
        let mut items = from_save(self.tables, &save.items);
        if let Some(key) = keys.iter().find(|key| !items.grant(key)) {
            return Err(SavesError::UnknownItem { key: key.clone() });
        }
        let mut counters = Counters::from_save(&self.tables.ruleset().tables().counters, &save.counters);
        let today = crate::world::today();
        if let Some((name, _)) = counts.iter().find(|(name, value)| !counters.set(name, *value, today)) {
            return Err(SavesError::UnknownCounter { name: name.clone() });
        }
        let records = items.saved_items();
        let counted: Vec<_> = counters.records().map(CounterRecord::saved).collect();
        let view = ProgressView {
            camera_words: save.camera_words,
            balance: money.unwrap_or(save.balance),
            items: &records,
            counters: &counted,
        };
        let granted = encode_native_save(&view).map_err(|error| invalid(error.to_string()))?;
        store.commit(granted, validate)?;
        Ok(Dropped { items: items.dropped_saved, counters: counters.dropped() })
    }

    /// Makes the save `name` from the original's fresh state.
    pub fn create(&self, name: &SaveName) -> Result<(), SavesError> {
        self.vacate(name)?;
        let image = fresh_image(self.tables, &SceneSetup::source())?;
        install_profile_image(self.tables, &self.dir_of(name), &image)?;
        Ok(())
    }

    /// Makes the save `to` from the primary of the save `from`, which may be open in a session. The backup is not copied.
    pub fn copy(&self, from: &SaveName, to: &SaveName) -> Result<(), SavesError> {
        let image = self.image(from)?;
        self.copy_image(&image, to)
    }

    /// Makes the save `to` from `image`, a native save image such as a running game's progression as it stands. It is
    /// validated first.
    pub fn copy_image(&self, image: &[u8], to: &SaveName) -> Result<(), SavesError> {
        self.vacate(to)?;
        install_profile_image(self.tables, &self.dir_of(to), image)?;
        Ok(())
    }

    /// Renames the save `from` to `to`. [`StoreError::Busy`] when a session has it open.
    pub fn rename(&self, from: &SaveName, to: &SaveName) -> Result<(), SavesError> {
        self.require(from)?;
        self.vacate(to)?;
        lease(&self.dir_of(from))?.rename(&self.dir_of(to))?;
        Ok(())
    }

    /// Restores the backup of the save `name` as its primary, when the primary is missing or malformed; a malformed
    /// primary is kept beside it. [`StoreError::Busy`] when a session has it open.
    pub fn recover(&self, name: &SaveName) -> Result<(), SavesError> {
        self.require(name)?;
        let setup = SceneSetup::source();
        ProfileStore::open(&self.dir_of(name), &[], true, |bytes| validate_image(self.tables, bytes, &setup))?;
        Ok(())
    }

    /// Deletes the save `name` with its backup. [`StoreError::Busy`] when a session has it open.
    pub fn delete(&self, name: &SaveName) -> Result<(), SavesError> {
        self.require(name)?;
        lease(&self.dir_of(name))?.erase()?;
        Ok(())
    }

    /// Writes the primary of the save `name` to `file`, which must not exist: the native save file as the game wrote it.
    /// The file appears whole or not at all: a unique file beside the target is atomically renamed without replacement.
    pub fn export(&self, name: &SaveName, file: &Path) -> Result<(), SavesError> {
        let image = self.image(name)?;
        self.export_image(&image, file)
    }

    /// Writes `image`, a native save image such as a running game's progression as it stands, to `file` under the rules
    /// of [`Saves::export`]. It is validated first.
    pub fn export_image(&self, image: &[u8], file: &Path) -> Result<(), SavesError> {
        validate_image(self.tables, image, &SceneSetup::source())
            .map_err(|error| SavesError::Image { path: file.to_owned(), error })?;
        let io_error = |operation, source| SavesError::Io { path: file.to_owned(), operation, source };
        static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);
        let (part, mut out) = loop {
            let sequence = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let part = file.with_file_name(format!(".openosaka-export-{}-{sequence}.part", std::process::id()));
            if part == file {
                continue;
            }
            match OpenOptions::new().write(true).create_new(true).open(&part) {
                Ok(out) => break (part, out),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error("write", error)),
            }
        };
        let written = out.write_all(image).and_then(|()| out.sync_all());
        drop(out);
        if let Err(error) = written {
            let _ = fs::remove_file(&part);
            return Err(io_error("write", error));
        }
        let result = rename_new(&part, file);
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Err(SavesError::FileExists { path: file.to_owned() })
            }
            Err(error) => Err(io_error("create", error)),
        }
    }

    /// Makes the save `name` from the native save file `file`, after the same validation a session applies.
    pub fn import(&self, file: &Path, name: &SaveName) -> Result<(), SavesError> {
        let io_error = |operation, source| SavesError::Io { path: file.to_owned(), operation, source };
        let mut bytes = Vec::new();
        fs::File::open(file)
            .and_then(|source| source.take(MAX_FILE_SIZE as u64 + 1).read_to_end(&mut bytes))
            .map_err(|error| io_error("read", error))?;
        let checked = if bytes.len() > MAX_FILE_SIZE {
            Err(ValidationError::too_large("file", MAX_FILE_SIZE))
        } else {
            validate_image(self.tables, &bytes, &SceneSetup::source())
        };
        checked.map_err(|error| SavesError::Image { path: file.to_owned(), error })?;
        self.vacate(name)?;
        install_profile_image(self.tables, &self.dir_of(name), &bytes)?;
        Ok(())
    }

    fn require(&self, name: &SaveName) -> Result<(), SavesError> {
        if self.exists(name) {
            Ok(())
        } else {
            Err(SavesError::Unknown { name: name.clone(), available: self.names()? })
        }
    }

    /// Clears the way for a new save `name`: [`SavesError::Exists`] when there is one, and a folder a session left behind
    /// without ever saving (it holds only its lock) is removed. A folder holding anything else is refused with
    /// [`StoreError::Occupied`].
    fn vacate(&self, name: &SaveName) -> Result<(), SavesError> {
        if self.exists(name) {
            return Err(SavesError::Exists { name: name.clone() });
        }
        let dir = self.dir_of(name);
        if fs::symlink_metadata(&dir).is_ok() {
            lease(&dir)?.erase_unsaved()?;
        }
        Ok(())
    }

    /// The validated primary image of the save `name`.
    fn image(&self, name: &SaveName) -> Result<Vec<u8>, SavesError> {
        self.require(name)?;
        let dir = self.dir_of(name);
        let setup = SceneSetup::source();
        let Inspection { primary, .. } = inspect(&dir, |bytes| validate_image(self.tables, bytes, &setup))?;
        match primary {
            Slot::Valid { image, .. } => Ok(image),
            Slot::Rejected { error, .. } => Err(StoreError::Validation { path: dir.join(PRIMARY), error }.into()),
            Slot::Missing => Err(StoreError::RecoveryRequired { backup: dir.join(BACKUP) }.into()),
        }
    }

    fn describe(&self, name: SaveName) -> SaveInfo {
        let dir = self.dir_of(&name);
        let setup = SceneSetup::source();
        let inspection = match inspect(&dir, |bytes| validate_image(self.tables, bytes, &setup)) {
            Ok(inspection) => inspection,
            Err(error) => {
                let condition = Condition::Unreadable(error.to_string());
                return SaveInfo { name, dir, condition, backup: false, modified: None, in_use: false };
            }
        };
        let Inspection { primary, backup, in_use } = inspection;
        let (condition, modified) = match primary {
            Slot::Valid { image, modified } => (progress_of(self.tables, &image), modified),
            Slot::Rejected { error: ValidationError::UnsupportedVersion(version), modified } => {
                (Condition::NewerVersion(version), modified)
            }
            Slot::Rejected { error: ValidationError::Invalid(reason), modified } => {
                (Condition::Damaged(reason), modified)
            }
            Slot::Missing => (Condition::NeedsRecovery, None),
        };
        SaveInfo { name, dir, condition, backup, modified, in_use }
    }
}

/// Whether the folder `dir` holds a primary or a backup file, not looking at what they hold.
fn holds_save(dir: &Path) -> bool {
    [PRIMARY, BACKUP].iter().any(|file| fs::symlink_metadata(dir.join(file)).is_ok())
}

/// How far a validated image has got.
fn progress_of(tables: &Tables<'_>, image: &[u8]) -> Condition {
    match parse_native_save(image) {
        Ok(save) => {
            let items = OwnedItems::of(tables, &from_save(tables, &save.items));
            Condition::Ready(Progress {
                balance: save.balance,
                owned: save.items.iter().filter(|item| item.status == OWNED_STATUS).count(),
                items: save.items.len(),
                priced_owned: items.items.len(),
                priced: tables.receivers().iter().filter(|&&(key, _, price)| tables.is_collectible(key, price)).count(),
                cleared: items.cleared,
            })
        }
        Err(error) => Condition::Damaged(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{LOCK, ProfileStore};
    use openosaka_content::native_save::encode_native_save;
    use openosaka_content::save::{ItemKey, ProgressView, SavedItem};
    use openosaka_rules::Ruleset;
    use openosaka_testkit::Scratch;

    fn tables() -> &'static Tables<'static> {
        static TABLES: std::sync::LazyLock<Tables<'static>> =
            std::sync::LazyLock::new(|| Tables::of(Ruleset::builtin()));
        &TABLES
    }

    const STOCK: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];

    fn image(balance: u32) -> Vec<u8> {
        let state = from_save(tables(), &[]);
        let items = state.saved_items();
        encode_native_save(&ProgressView { camera_words: STOCK, balance, items: &items, counters: &[] }).unwrap()
    }

    fn name(text: &str) -> SaveName {
        SaveName::new(text).unwrap()
    }

    /// An empty saves directory.
    fn saves(tag: &str) -> (Scratch, Saves<'static>) {
        let scratch = Scratch::new(tag);
        let saves = Saves::at(&scratch.join("saves"), tables());
        (scratch, saves)
    }

    /// A save of `balance`, made the way a session's first write makes it.
    fn seed(saves: &Saves<'_>, save: &str, balance: u32) {
        install_profile_image(tables(), &saves.dir_of(&name(save)), &image(balance)).unwrap();
    }

    fn balance(saves: &Saves<'_>, save: &str) -> u32 {
        match saves.info(&name(save)).unwrap().condition {
            Condition::Ready(progress) => progress.balance,
            other => panic!("`{save}` is not a ready save: {other:?}"),
        }
    }

    fn names(saves: &Saves<'_>) -> Vec<String> {
        saves.names().unwrap().iter().map(|save| save.as_str().to_owned()).collect()
    }

    #[test]
    fn saves_are_made_copied_renamed_and_deleted_without_touching_the_others() {
        let (_scratch, saves) = saves("saves-lifecycle");
        assert!(names(&saves).is_empty(), "a missing saves directory has no saves");
        seed(&saves, "a", 100);
        seed(&saves, "b", 200);
        saves.create(&name("fresh")).unwrap();
        let fresh = saves.info(&name("fresh")).unwrap();
        assert!(
            matches!(fresh.condition, Condition::Ready(Progress { balance: 50_000, owned: 6, .. })),
            "a new save starts from the original's fresh state: {fresh:?}"
        );

        saves.copy(&name("a"), &name("c")).unwrap();
        saves.rename(&name("b"), &name("d")).unwrap();
        assert_eq!((balance(&saves, "a"), balance(&saves, "c"), balance(&saves, "d")), (100, 100, 200));
        assert_eq!(names(&saves), ["a", "c", "d", "fresh"]);

        saves.delete(&name("a")).unwrap();
        assert_eq!(names(&saves), ["c", "d", "fresh"]);
        assert!(!saves.dir_of(&name("a")).exists(), "the folder goes with the save");
        assert_eq!(balance(&saves, "c"), 100, "a copy does not depend on its source");
    }

    /// A save that owns every item but those of `left_out`.
    fn seed_owning_all_but(saves: &Saves<'_>, save: &str, left_out: &[&str]) {
        let state = from_save(tables(), &[]);
        let mut items = state.saved_items();
        for item in &mut items {
            item.status = u32::from(!left_out.iter().any(|key| item.key.matches_ansi_cstr(key.as_bytes())));
        }
        let progress = ProgressView { camera_words: STOCK, balance: 0, items: &items, counters: &[] };
        let image = encode_native_save(&progress).unwrap();
        install_profile_image(tables(), &saves.dir_of(&name(save)), &image).unwrap();
    }

    /// The items sold that are still missing, and whether the save was cleared.
    fn check_cleared(left_out: &[&str], missing: usize, cleared: bool) {
        let (_scratch, saves) = saves("saves-cleared");
        seed_owning_all_but(&saves, "a", left_out);
        match saves.info(&name("a")).unwrap().condition {
            Condition::Ready(progress) => {
                assert_eq!(progress.priced - progress.priced_owned, missing, "without {left_out:?}");
                assert_eq!(progress.cleared, cleared, "without {left_out:?}");
            }
            other => panic!("without {left_out:?}: {other:?}"),
        }
    }

    #[test]
    fn a_save_is_cleared_by_the_ending_and_not_by_the_completion() {
        check_cleared(&["ending"], 0, false);
        check_cleared(&[], 0, true);
        check_cleared(&["milk", "iceCream"], 2, true);
    }

    #[test]
    fn an_image_in_hand_is_copied_and_exported_as_it_is_and_a_bad_one_is_refused() {
        let (scratch, saves) = saves("saves-images");
        seed(&saves, "a", 100);
        saves.copy_image(&image(777), &name("live")).unwrap();
        assert_eq!(
            (balance(&saves, "a"), balance(&saves, "live")),
            (100, 777),
            "the copy holds the image, not the save"
        );

        let file = scratch.join("live.save");
        saves.export_image(&image(888), &file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), image(888));
        assert!(matches!(saves.export_image(&image(1), &file), Err(SavesError::FileExists { .. })), "never replaced");

        let broken = scratch.join("broken.save");
        assert!(matches!(saves.export_image(b"not a save", &broken), Err(SavesError::Image { .. })));
        assert!(!broken.exists(), "a refused image leaves no file");
        assert!(saves.copy_image(b"not a save", &name("bad")).is_err());
        assert!(!saves.exists(&name("bad")), "a refused image leaves no save");
    }

    #[test]
    fn a_save_is_never_replaced_and_only_known_saves_are_acted_on() {
        let (_scratch, saves) = saves("saves-refusals");
        seed(&saves, "a", 100);
        seed(&saves, "b", 200);
        let (a, b, ghost) = (name("a"), name("b"), name("ghost"));
        let exists = |result: Result<(), SavesError>| matches!(result, Err(SavesError::Exists { .. }));
        let unknown = |result: Result<(), SavesError>| matches!(result, Err(SavesError::Unknown { .. }));
        assert!(exists(saves.create(&a)), "create over an existing save");
        assert!(exists(saves.copy(&a, &b)), "copy over an existing save");
        assert!(exists(saves.rename(&a, &b)), "rename onto an existing save");
        assert!(exists(saves.rename(&a, &a)), "rename onto itself");
        assert!(unknown(saves.copy(&ghost, &name("c"))), "copy of a save that does not exist");
        assert!(unknown(saves.rename(&ghost, &name("c"))), "rename of a save that does not exist");
        assert!(unknown(saves.delete(&ghost)), "delete of a save that does not exist");
        assert!(unknown(saves.info(&ghost).map(drop)), "info of a save that does not exist");
        assert_eq!((balance(&saves, "a"), balance(&saves, "b")), (100, 200), "nothing changed");
        assert!(!saves.dir_of(&name("c")).exists(), "a refused copy leaves no folder behind");
    }

    #[test]
    fn a_save_a_session_has_open_is_read_but_never_renamed_or_deleted() {
        let (_scratch, saves) = saves("saves-in-use");
        seed(&saves, "a", 100);
        let setup = SceneSetup::source();
        let held =
            ProfileStore::open(&saves.dir_of(&name("a")), &[], false, |bytes| validate_image(tables(), bytes, &setup))
                .unwrap();

        assert!(saves.info(&name("a")).unwrap().in_use);
        saves.copy(&name("a"), &name("b")).expect("reading the open save is safe: the primary is replaced atomically");
        let busy = |result: Result<(), SavesError>| matches!(result, Err(SavesError::Store(StoreError::Busy { .. })));
        assert!(busy(saves.rename(&name("a"), &name("c"))));
        assert!(busy(saves.delete(&name("a"))));
        assert!(busy(saves.grant(&name("a"), &["milk".to_owned()], &[], None).map(|_| ())));
        assert_eq!(names(&saves), ["a", "b"], "refused operations changed nothing");

        drop(held);
        assert!(!saves.info(&name("a")).unwrap().in_use);
        saves.delete(&name("a")).unwrap();
    }

    #[test]
    fn grant_gives_items_and_money_and_writes_nothing_when_a_key_is_unknown() {
        let (_scratch, saves) = saves("saves-grant");
        seed_items(&saves, "a", &[("milk", 0), ("modHat", 1)]);
        let keys = ["milk".to_owned(), "nothing".to_owned()];
        assert!(matches!(saves.grant(&name("a"), &keys, &[], Some(5)), Err(SavesError::UnknownItem { .. })));
        assert!(saves.owned_items(&name("a")).unwrap().items.is_empty(), "nothing was written");

        saves.grant(&name("a"), &keys[..1], &[], Some(5)).unwrap();
        let owned = saves.owned_items(&name("a")).unwrap();
        assert_eq!((owned.items, owned.kept), (vec!["milk".to_owned()], vec!["modHat".to_owned()]));
        assert_eq!(balance(&saves, "a"), 5);
    }

    #[test]
    fn delete_refuses_a_folder_with_files_that_are_not_the_saves_own_and_deletes_nothing() {
        let (_scratch, saves) = saves("saves-foreign");
        seed(&saves, "a", 100);
        let notes = saves.dir_of(&name("a")).join("notes.txt");
        fs::write(&notes, "mine").unwrap();
        assert!(matches!(saves.delete(&name("a")), Err(SavesError::Store(StoreError::UnsafePath { .. }))));
        assert_eq!(balance(&saves, "a"), 100, "the save is still there");
        assert!(notes.exists());
    }

    #[cfg(unix)]
    #[test]
    fn creating_a_save_never_removes_a_symlink_target_lock() {
        let (scratch, saves) = saves("saves-symlink-target");
        let target = scratch.join("outside");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join(LOCK), b"keep").unwrap();
        fs::create_dir_all(saves.dir_of(&name("link")).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, saves.dir_of(&name("link"))).unwrap();
        assert!(matches!(saves.create(&name("link")), Err(SavesError::Store(StoreError::UnsafePath { .. }))));
        assert_eq!(fs::read(target.join(LOCK)).unwrap(), b"keep");
    }

    #[test]
    fn what_is_not_a_save_is_not_listed_and_a_folder_left_by_a_run_is_cleared_for_a_new_save() {
        let (_scratch, saves) = saves("saves-listing");
        seed(&saves, "a", 100);
        let root = saves.dir_of(&name("a")).parent().unwrap().to_path_buf();
        fs::create_dir_all(root.join("Mine")).unwrap();
        fs::write(root.join("Mine").join(PRIMARY), image(1)).unwrap();
        fs::write(root.join("notes.txt"), "x").unwrap();
        let left = root.join("left");
        fs::create_dir_all(&left).unwrap();
        fs::write(left.join(LOCK), "").unwrap();
        assert_eq!(names(&saves), ["a"], "an invalid name, a plain file and a folder without a save are ignored");

        saves.create(&name("left")).expect("a lock file alone is not a save, so it does not block the name");
        assert_eq!(names(&saves), ["a", "left"]);
    }

    #[test]
    fn a_folder_with_recoverable_files_is_not_cleared_for_a_new_save() {
        let (_scratch, saves) = saves("saves-vacate-kept");
        let dir = saves.dir_of(&name("kept"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(LOCK), "").unwrap();
        for file in
            ["routine.openosaka", "initialize.pending", ".save.openosaka.1.2.4.corrupt", ".save.openosaka.1.2.3.stage"]
        {
            let path = dir.join(file);
            fs::write(&path, "kept").unwrap();
            let refused = saves.create(&name("kept"));
            assert!(matches!(refused, Err(SavesError::Store(StoreError::Occupied { .. }))), "{file}: {refused:?}");
            assert_eq!(fs::read(&path).unwrap(), b"kept", "{file} was modified");
            fs::remove_file(path).unwrap();
        }
        saves.create(&name("kept")).expect("a lock alone is not a save");
        assert_eq!(names(&saves), ["kept"]);
    }

    #[test]
    fn recover_restores_the_backup_of_a_save_with_no_primary_and_refuses_a_valid_one() {
        let (_scratch, saves) = saves("saves-recover");
        seed(&saves, "a", 100);
        let dir = saves.dir_of(&name("a"));
        assert!(matches!(saves.recover(&name("a")), Err(SavesError::Store(StoreError::InvalidRecovery { .. }))));
        fs::copy(dir.join(PRIMARY), dir.join(BACKUP)).unwrap();
        fs::remove_file(dir.join(PRIMARY)).unwrap();
        assert_eq!(saves.info(&name("a")).unwrap().condition, Condition::NeedsRecovery);

        saves.recover(&name("a")).unwrap();
        assert_eq!(balance(&saves, "a"), 100);
        assert!(matches!(saves.recover(&name("ghost")), Err(SavesError::Unknown { .. })));
    }

    #[test]
    fn the_state_of_a_save_is_told_not_hidden() {
        let (_scratch, saves) = saves("saves-conditions");
        seed(&saves, "ok", 100);
        seed(&saves, "damaged", 100);
        seed(&saves, "newer", 100);
        seed(&saves, "lost", 100);
        let primary = |save: &str| saves.dir_of(&name(save)).join(PRIMARY);
        let mut damaged = image(100);
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(primary("damaged"), damaged).unwrap();
        let mut newer = image(100);
        newer[8..12].copy_from_slice(&9u32.to_le_bytes());
        fs::write(primary("newer"), newer).unwrap();
        let backup = saves.dir_of(&name("lost")).join(BACKUP);
        fs::rename(primary("lost"), backup).unwrap();

        let condition = |save: &str| saves.info(&name(save)).unwrap().condition;
        assert!(matches!(condition("ok"), Condition::Ready(_)));
        assert!(matches!(condition("damaged"), Condition::Damaged(_)));
        assert!(matches!(condition("newer"), Condition::NewerVersion(9)));
        assert!(matches!(condition("lost"), Condition::NeedsRecovery));
        assert!(saves.info(&name("lost")).unwrap().backup);
        assert!(matches!(
            saves.copy(&name("damaged"), &name("x")),
            Err(SavesError::Store(StoreError::Validation { .. }))
        ));
        assert!(!saves.exists(&name("x")));
    }

    #[test]
    fn a_save_leaves_as_a_file_and_comes_back_as_a_new_save_only_when_it_is_one() {
        let (scratch, saves) = saves("saves-files");
        seed(&saves, "a", 321);
        let file = scratch.join("a.openosaka");
        saves.export(&name("a"), &file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), image(321), "the file is the native save as the game wrote it");
        assert!(matches!(saves.export(&name("a"), &file), Err(SavesError::FileExists { .. })), "never replaced");

        saves.import(&file, &name("back")).unwrap();
        assert_eq!(balance(&saves, "back"), 321);
        assert!(matches!(saves.import(&file, &name("back")), Err(SavesError::Exists { .. })));

        let not_a_save = scratch.join("notes.txt");
        fs::write(&not_a_save, "not a native save").unwrap();
        assert!(matches!(saves.import(&not_a_save, &name("junk")), Err(SavesError::Image { .. })));
        assert!(matches!(saves.import(&scratch.join("missing"), &name("junk")), Err(SavesError::Io { .. })));
        assert!(!saves.exists(&name("junk")), "a refused import makes no save");
    }

    /// A save whose item records are `records` (key, status), written the way a session writes one.
    fn seed_items(saves: &Saves<'_>, save: &str, records: &[(&str, u32)]) {
        let records: Vec<SavedItem<'_>> =
            records.iter().map(|&(key, status)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status }).collect();
        let state = from_save(tables(), &records);
        let items = state.saved_items();
        let bytes = encode_native_save(&ProgressView { camera_words: STOCK, balance: 1, items: &items, counters: &[] })
            .unwrap();
        install_profile_image(tables(), &saves.dir_of(&name(save)), &bytes).unwrap();
    }

    #[test]
    fn owned_items_lists_what_a_save_owns_and_keeps_what_no_ruleset_declares() {
        let (_scratch, saves) = saves("saves-owned-items");
        seed_items(&saves, "mine", &[("bodyBlade", 1), ("clothBlue", 0), ("modHat", 1), ("modScarf", 2)]);
        let owned = saves.owned_items(&name("mine")).unwrap();
        assert_eq!(owned.items, ["bodyBlade"], "owned and priced: the free starting items and status 0 are left out");
        assert_eq!(owned.kept, ["modHat"], "a mod's item the save owns; status 2 is not owned");
        assert!(matches!(saves.owned_items(&name("ghost")), Err(SavesError::Unknown { .. })));
    }

    #[test]
    fn exports_ignore_abandoned_stages_and_competing_exports_never_replace() {
        let (scratch, saves) = saves("saves-export-race");
        seed(&saves, "a", 321);
        let file = scratch.join("a.openosaka");
        let old_part = scratch.join(".a.openosaka.part");
        fs::write(&old_part, b"abandoned").unwrap();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| saves.export(&name("a"), &file));
            let second = scope.spawn(|| saves.export(&name("a"), &file));
            let results = [first.join().unwrap(), second.join().unwrap()];
            assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
            assert_eq!(results.iter().filter(|result| matches!(result, Err(SavesError::FileExists { .. }))).count(), 1);
        });
        assert_eq!(fs::read(file).unwrap(), image(321));
        assert_eq!(fs::read(old_part).unwrap(), b"abandoned");
    }
}
