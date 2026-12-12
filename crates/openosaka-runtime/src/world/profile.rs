//! Startup profile selection and the composed save validator.
//!
//! Under the writer-session lock the validated native primary wins; with no primary and no backup the run starts
//! from the original's verified fresh state and writes only on a source save request or graceful end.
//! `openosaka import` converts `tsu_han.dat` and installs the native image ([`install_profile_image`]).
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use openosaka_config::{Persistence, SaveName};
use openosaka_content::{
    native_save::{NativeSave, NativeSaveError, parse_native_save},
    save::{ItemKey, ProgressView, SavedItem},
};
use openosaka_scene::{
    SceneError,
    scene::{CONSTRUCTOR_CAMERA_WORDS, SceneSetup},
};
use openosaka_sim::{Tables, items::validate_native};

use super::console::Console;
use crate::persistence::{ProfileStore, StoreError, ValidationError};
use crate::saves::Saves;

/// Why the profile could not be opened, read or installed.
#[derive(Debug)]
pub enum ProfileError {
    /// The profile store refused: another session holds it, a path is unsafe, a file failed validation or an I/O
    /// operation failed.
    Store(StoreError),
    /// The profile's native save does not decode.
    Native(NativeSaveError),
    /// The original's fresh start does not encode.
    Encode(NativeSaveError),
    /// The original's fresh start does not pass the native validation.
    FreshStart(ValidationError),
    /// The saved camera words do not load.
    SavedCamera(SceneError),
    /// The profile already has a native save, which is never overwritten.
    AlreadySaved(PathBuf),
    /// The save this run was asked to play does not exist; only the `default` save is made by the game itself.
    UnknownSave(SaveName),
    /// A profile that sat directly in the state directory could not become the `default` save.
    Adopt {
        /// The earlier profile directory.
        from: PathBuf,
        /// Why it could not be moved.
        source: StoreError,
    },
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(error) => error.fmt(f),
            Self::Native(error) => write!(f, "native save: {error}"),
            Self::Encode(error) => write!(f, "encoding the fresh start: {error}"),
            Self::FreshStart(error) => write!(f, "fresh start image: {error}"),
            Self::SavedCamera(error) => write!(f, "saved camera: {error}"),
            Self::AlreadySaved(dir) => {
                write!(f, "profile {} already has a native save; it is never overwritten", dir.display())
            }
            Self::UnknownSave(name) => write!(
                f,
                "no save named `{name}`; `openosaka save create {name}` makes it and `openosaka save list` shows the saves that exist"
            ),
            Self::Adopt { from, source } => {
                write!(f, "moving the profile in {} to the `default` save: {source}", from.display())?;
                if matches!(source, StoreError::Occupied { .. }) {
                    f.write_str("; keep one of the two profiles and move the other away")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ProfileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            Self::Native(error) | Self::Encode(error) => Some(error),
            Self::FreshStart(error) => Some(error),
            Self::SavedCamera(error) => Some(error),
            Self::Adopt { source, .. } => Some(source),
            Self::AlreadySaved(_) | Self::UnknownSave(_) => None,
        }
    }
}

impl From<StoreError> for ProfileError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Complete native validation: codec envelope, every current receiver once with a class-valid status, and
/// the committed camera words through the setup's setter math. A future schema is reported as such, never
/// as corruption.
pub(crate) fn validate_image(tables: &Tables<'_>, bytes: &[u8], setup: &SceneSetup) -> Result<(), ValidationError> {
    let save = parse_native_save(bytes).map_err(|error| match error {
        NativeSaveError::UnsupportedVersion(version) => ValidationError::UnsupportedVersion(version),
        invalid @ (NativeSaveError::Invalid { .. } | NativeSaveError::Rejected { .. }) => {
            ValidationError::Invalid(invalid.to_string())
        }
    })?;
    validate_native(tables, &save.items).map_err(|error| ValidationError::Invalid(error.to_string()))?;
    setup.validate_committed_camera(save.camera_words).map_err(|error| ValidationError::Invalid(error.to_string()))
}

/// Where this run's initial progression comes from; owns the bytes the progress view borrows.
pub(super) enum Source {
    /// The store's validated primary image, shared with the store's last-good cache and never copied.
    Saved(Arc<Vec<u8>>),
    /// The original's fresh start ([`fresh_image`]): no profile was read, or a pending Initialize replaced it.
    Fresh(Arc<Vec<u8>>),
}

impl Source {
    /// The native image of this source, shared.
    pub(super) fn image(&self) -> Arc<Vec<u8>> {
        match self {
            Self::Saved(image) | Self::Fresh(image) => Arc::clone(image),
        }
    }

    /// What the start reports: the saved profile, a fresh start, or a fresh start a pending Initialize asked for.
    pub(super) fn start_kind(&self, initialize: bool) -> &'static str {
        match self {
            Self::Saved(_) => "saved",
            Self::Fresh(_) if initialize => "initialize",
            Self::Fresh(_) => "fresh",
        }
    }

    /// The native image's bytes.
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Saved(image) | Self::Fresh(image) => image.as_slice(),
        }
    }

    /// The native image a session journal keeps so that a replay starts from the same progression; `None` for the
    /// fresh start, which a replay rebuilds on its own.
    pub(super) fn start_image(&self) -> Option<&[u8]> {
        match self {
            Self::Saved(image) => Some(image.as_slice()),
            Self::Fresh(_) => None,
        }
    }

    /// Decodes the image and checks its committed camera words against `setup`.
    pub(super) fn parse(&self, setup: &SceneSetup) -> Result<NativeSave<'_>, ProfileError> {
        let save = parse_native_save(self.bytes()).map_err(ProfileError::Native)?;
        setup.validate_committed_camera(save.camera_words).map_err(ProfileError::SavedCamera)?;
        Ok(save)
    }
}

/// Balance of the constructor's fresh progression, actor `+60`. With `ClearMode = 1` the original never loads
/// `tsu_han.dat` and starts with this balance, the constructor's committed camera words ([`CONSTRUCTOR_CAMERA_WORDS`])
/// and only the receivers of [`FRESH_OWNED`] owned (status 1); every other status is 0. A game folder with no
/// `tsu_han.dat` (a clean install) starts the same: `0045a1e0` returns success without reading when the file does not
/// open. CONFIRMED by two real startups.
const FRESH_BALANCE: u32 = 50_000;
/// The receivers the fresh start owns (see [`FRESH_BALANCE`]).
const FRESH_OWNED: [&str; 6] = ["chair", "door", "tv", "clothDefault", "clothPink", "nenekoCap"];

/// The native image of the original fresh start that a pending Initialize applies at the next startup,
/// validated like any native save.
pub(crate) fn fresh_image(tables: &Tables<'_>, setup: &SceneSetup) -> Result<Vec<u8>, ProfileError> {
    let items: Vec<SavedItem<'_>> = tables
        .receivers()
        .iter()
        .map(|&(key, _, _)| SavedItem {
            key: ItemKey::Ansi(key.as_bytes()),
            status: u32::from(FRESH_OWNED.contains(&key)),
        })
        .collect();
    let view = ProgressView { camera_words: CONSTRUCTOR_CAMERA_WORDS, balance: FRESH_BALANCE, items: &items };
    let image = openosaka_content::native_save::encode_native_save(&view).map_err(ProfileError::Encode)?;
    validate_image(tables, &image, setup).map_err(ProfileError::FreshStart)?;
    Ok(image)
}

/// Publish the fresh progression before a pending Initialize request can be consumed.
pub(super) fn initialize(
    tables: &Tables<'_>,
    store: &mut ProfileStore,
    image: Arc<Vec<u8>>,
    setup: &SceneSetup,
) -> Result<(), ProfileError> {
    if store.current_image().is_none_or(|current| current.as_slice() != image.as_slice()) {
        store.commit_shared(image, |bytes| validate_image(tables, bytes, setup))?;
    }
    store.preserve_backup_on_next_commit()?;
    Ok(())
}

/// Opens the profile (when enabled) and selects the initial progression source: the profile's native save, else the
/// original's verified fresh start ([`fresh_image`]), which is also the source whenever `initialize` asks for it (the
/// profile is opened and locked all the same). A profile sitting directly in the state directory is adopted as the
/// `default` save first, and any other save must exist. `protected` paths can never become the profile directory. The
/// `profile:` lines go to `console`.
pub(super) fn open(
    tables: &Tables<'_>,
    persistence: Option<&Persistence>,
    protected: &[PathBuf],
    setup: &SceneSetup,
    initialize: bool,
    console: Console<'_>,
) -> Result<(Option<ProfileStore>, Source), ProfileError> {
    let Some(persistence) = persistence else {
        return Ok((None, Source::Fresh(Arc::new(fresh_image(tables, setup)?))));
    };
    let saves = Saves::at(&persistence.saves.root, tables);
    if let Some(legacy) = &persistence.saves.legacy {
        saves.adopt(legacy)?;
    }
    if persistence.save.as_str() != SaveName::DEFAULT && !saves.exists(&persistence.save) {
        return Err(ProfileError::UnknownSave(persistence.save.clone()));
    }
    let dir = persistence.dir();
    let store = ProfileStore::open(&dir, protected, persistence.recover, |bytes| validate_image(tables, bytes, setup))?;
    if let Some(recovery) = store.recovery() {
        match &recovery.quarantine {
            // The location is for the player; a silent console writes it to stderr, redacted in the capture.
            Some(path) if console.is_silent() => crate::warning!(
                "saves",
                "recovered the profile backup; the malformed primary is preserved at {}",
                path.display()
            ),
            None if console.is_silent() => {
                crate::warning!("saves", "recovered the profile backup over a missing primary")
            }
            Some(path) => {
                tracing::debug!(
                    target: "openosaka::saves", event = "saves.recovered_backup", malformed_primary_preserved = true
                );
                console.say(format_args!(
                    "profile: recovered the backup; the malformed primary is preserved at {}",
                    path.display()
                ))
            }
            None => {
                tracing::debug!(
                    target: "openosaka::saves", event = "saves.recovered_backup", malformed_primary_preserved = false
                );
                console.say(format_args!("profile: recovered the backup over a missing primary"))
            }
        }
    }
    let source = match store.current_image() {
        _ if initialize => {
            console.say(format_args!("profile: Initialize pending; progression starts from the fresh state"));
            Source::Fresh(Arc::new(fresh_image(tables, setup)?))
        }
        Some(image) => {
            console.say(format_args!("profile: loaded the native save from {}", dir.display()));
            Source::Saved(image)
        }
        None => {
            console.say(format_args!(
                "profile: no native save in {}; progression starts from the fresh state",
                dir.display()
            ));
            Source::Fresh(Arc::new(fresh_image(tables, setup)?))
        }
    };
    Ok((Some(store), source))
}

/// Installs a validated native image as the profile's primary save under `save_dir`, with atomic publication and one
/// backup generation. A profile that already has a native save is refused and left unchanged.
pub fn install_profile_image(tables: &Tables<'_>, save_dir: &Path, image: &[u8]) -> Result<(), ProfileError> {
    let setup = SceneSetup::source();
    let mut store = ProfileStore::open(save_dir, &[], false, |bytes| validate_image(tables, bytes, &setup))?;
    if store.current_image().is_some() {
        return Err(ProfileError::AlreadySaved(save_dir.to_path_buf()));
    }
    store.commit(image.to_vec(), |bytes| validate_image(tables, bytes, &setup))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::native_save::encode_native_save;
    use openosaka_rules::Ruleset;
    use openosaka_sim::items::from_save;
    use std::fs;

    fn tables() -> Tables<'static> {
        Tables::of(Ruleset::builtin())
    }

    /// [`super::open`] for a run that does not ask to initialize.
    fn open(
        persistence: Option<&Persistence>,
        protected: &[PathBuf],
        setup: &SceneSetup,
        console: Console<'_>,
    ) -> Result<(Option<ProfileStore>, Source), ProfileError> {
        super::open(&tables(), persistence, protected, setup, false, console)
    }

    fn setup() -> SceneSetup {
        SceneSetup::source().with_camera_aspect(4.0 / 3.0)
    }

    use openosaka_testkit::Scratch as Tmp;

    fn image(words: [u32; 4], balance: u32) -> Vec<u8> {
        let state = from_save(&tables(), &[]);
        let items = state.saved_items();
        encode_native_save(&ProgressView { camera_words: words, balance, items: &items }).unwrap()
    }

    const STOCK: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];

    fn on(root: PathBuf) -> Persistence {
        Persistence::new(root, SaveName::default())
    }

    /// The folder of the `default` save of the saves directory `root`: where its profile files live.
    fn profile(root: &Path) -> PathBuf {
        root.join(SaveName::DEFAULT)
    }

    fn open_err(persistence: &Persistence, setup: &SceneSetup) -> String {
        match open(Some(persistence), &[], setup, Console::silent()) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("expected the profile to be refused"),
        }
    }

    #[test]
    fn composed_validator_accepts_complete_images_and_classifies_the_rest() {
        let tables = tables();
        let setup = setup();
        let good = image(STOCK, 7940);
        validate_image(&tables, &good, &setup).unwrap();

        let mut future = good.clone();
        future[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(validate_image(&tables, &future, &setup), Err(ValidationError::UnsupportedVersion(2)));
        assert_eq!(
            validate_image(&tables, &future[..20], &setup),
            Err(ValidationError::UnsupportedVersion(2)),
            "oversized files hand over only the header"
        );

        let empty = from_save(&tables, &[]);
        let incomplete =
            encode_native_save(&ProgressView { camera_words: STOCK, balance: 0, items: &empty.saved_items()[1..] })
                .unwrap();
        assert!(
            matches!(validate_image(&tables, &incomplete, &setup), Err(ValidationError::Invalid(message)) if message.contains("missing"))
        );
        // Finite words whose derived setter matrices overflow are refused by the camera math, not the codec.
        let overflow = image([1000f32.to_bits(), f32::MAX.to_bits(), 0, f32::MAX.to_bits()], 0);
        assert!(
            matches!(validate_image(&tables, &overflow, &setup), Err(ValidationError::Invalid(message)) if message.contains("camera"))
        );
        let mut corrupt = good;
        *corrupt.last_mut().unwrap() ^= 1;
        assert!(matches!(validate_image(&tables, &corrupt, &setup), Err(ValidationError::Invalid(_))));
    }

    #[test]
    fn empty_profile_and_stateless_runs_start_fresh_and_create_no_primary() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("empty"), setup());
        let (store, source) = open(Some(&on(tmp.dir())), &[], &setup, Console::silent()).unwrap();
        assert!(store.is_some());
        assert_eq!(
            source.bytes(),
            fresh_image(&tables, &setup).unwrap().as_slice(),
            "an empty profile starts from the fresh state"
        );
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(parsed.progress().camera_words, CONSTRUCTOR_CAMERA_WORDS);
        assert_eq!(parsed.progress().balance, FRESH_BALANCE);
        let mut names: Vec<_> =
            fs::read_dir(profile(&tmp.dir())).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["save.lock"], "nothing is published at startup");
        let (none, stateless) = open(None, &[], &setup, Console::silent()).unwrap();
        assert!(none.is_none());
        assert_eq!(stateless.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
    }

    #[test]
    fn a_pending_initialize_starts_fresh_over_a_saved_profile_and_says_so() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("initialize-source"), setup());
        let persistence = on(tmp.dir());
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        store.unwrap().commit(image(STOCK, 111), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        let lines = std::sync::Mutex::new(Vec::<String>::new());
        let sink = |line: std::fmt::Arguments<'_>| lines.lock().unwrap().push(line.to_string());
        let (_store, source) = super::open(&tables, Some(&persistence), &[], &setup, true, Console::to(&sink)).unwrap();
        assert!(source.start_image().is_none(), "the fresh start is not a saved profile");
        assert_eq!(source.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
        let lines = lines.lock().unwrap();
        assert!(lines.iter().all(|line| !line.contains("loaded the native save")), "{lines:?}");
    }

    #[test]
    fn initialize_publishes_fresh_progress_and_preserves_previous_backup_on_retry() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("initialize"), setup());
        let persistence = on(tmp.dir());
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        let previous = image(STOCK, 111);
        store.commit(previous.clone(), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        let source = Source::Saved(Arc::new(fresh_image(&tables, &setup).unwrap()));
        initialize(&tables, &mut store, source.image(), &setup).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
        drop((source, store));

        let dir = profile(&tmp.dir());
        assert_eq!(fs::read(dir.join(crate::persistence::BACKUP)).unwrap(), previous);
        let (store, source) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
        let mut store = store.unwrap();
        store.commit(image(STOCK, 222), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        assert_eq!(fs::read(dir.join(crate::persistence::BACKUP)).unwrap(), previous);
        store.commit(image(STOCK, 333), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        assert_eq!(fs::read(dir.join(crate::persistence::BACKUP)).unwrap(), image(STOCK, 222));
    }

    #[test]
    fn pending_initialize_still_refuses_a_newer_backup_on_the_next_commit() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("initialize-pending-future"), setup());
        let persistence = on(tmp.dir());
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        store.commit(image(STOCK, 111), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        initialize(&tables, &mut store, Arc::new(fresh_image(&tables, &setup).unwrap()), &setup).unwrap();
        drop(store);
        let dir = profile(&tmp.dir());
        let primary = fs::read(dir.join(crate::persistence::PRIMARY)).unwrap();
        let mut future = image(STOCK, 111);
        future[8..12].copy_from_slice(&9u32.to_le_bytes());
        fs::write(dir.join(crate::persistence::BACKUP), &future).unwrap();
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        assert!(store.commit(image(STOCK, 222), |bytes| validate_image(&tables, bytes, &setup)).is_err());
        assert_eq!(fs::read(dir.join(crate::persistence::PRIMARY)).unwrap(), primary);
        assert_eq!(fs::read(dir.join(crate::persistence::BACKUP)).unwrap(), future);
    }

    #[test]
    fn initialize_refuses_to_replace_a_newer_backup() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("initialize-future-backup"), setup());
        let persistence = on(tmp.dir());
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        let previous = image(STOCK, 111);
        store.commit(previous.clone(), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        let mut future = previous.clone();
        future[8..12].copy_from_slice(&9u32.to_le_bytes());
        let dir = profile(&tmp.dir());
        fs::write(dir.join(crate::persistence::BACKUP), &future).unwrap();
        assert!(initialize(&tables, &mut store, Arc::new(fresh_image(&tables, &setup).unwrap()), &setup).is_err());
        assert_eq!(fs::read(dir.join(crate::persistence::PRIMARY)).unwrap(), previous);
        assert_eq!(fs::read(dir.join(crate::persistence::BACKUP)).unwrap(), future);
    }

    #[test]
    fn initialize_creates_a_primary_for_an_empty_profile() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("initialize-empty"), setup());
        let persistence = on(tmp.dir());
        let (store, _) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        initialize(&tables, &mut store, Arc::new(fresh_image(&tables, &setup).unwrap()), &setup).unwrap();
        drop(store);
        let (store, source) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
        assert!(store.unwrap().current_image().is_some());
        assert!(!profile(&tmp.dir()).join(crate::persistence::BACKUP).exists());
    }

    #[test]
    fn existing_native_primary_wins_and_recover_on_it_is_an_error() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("existing"), setup());
        let (store, _) = open(Some(&on(tmp.dir())), &[], &setup, Console::silent()).unwrap();
        let mut store = store.unwrap();
        store.commit(image(STOCK, 111), |bytes| validate_image(&tables, bytes, &setup)).unwrap();
        drop(store);

        let (_store, source) = open(Some(&on(tmp.dir())), &[], &setup, Console::silent()).unwrap();
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(parsed.progress().balance, 111, "the native primary is preferred over the fresh start");
        drop((_store, parsed));

        let recover = Persistence { recover: true, ..on(tmp.dir()) };
        assert!(open_err(&recover, &setup).contains("primary save is valid"));
        assert_eq!(
            fs::read(profile(&tmp.dir()).join("save.openosaka")).unwrap(),
            image(STOCK, 111),
            "the primary is untouched"
        );
    }

    #[test]
    fn future_schema_and_missing_primary_with_backup_never_fall_back_to_the_fresh_start() {
        let (tmp, setup) = (Tmp::new("fallback"), setup());
        let dir = profile(&tmp.dir());
        fs::create_dir_all(&dir).unwrap();
        let mut future = image(STOCK, 5);
        future[8..12].copy_from_slice(&9u32.to_le_bytes());
        fs::write(dir.join("save.openosaka"), &future).unwrap();
        let error = open_err(&on(tmp.dir()), &setup);
        assert!(error.contains("unsupported native save version 9"), "{error}");
        assert_eq!(fs::read(dir.join("save.openosaka")).unwrap(), future, "never downgraded or rewritten");

        fs::remove_file(dir.join("save.openosaka")).unwrap();
        fs::write(dir.join("save.openosaka.bak"), image(STOCK, 5)).unwrap();
        let error = open_err(&on(tmp.dir()), &setup);
        assert!(error.contains("explicit recovery required"), "{error}");
        let recover = Persistence { recover: true, ..on(tmp.dir()) };
        let (_store, source) = open(Some(&recover), &[], &setup, Console::silent()).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, 5);
    }

    #[test]
    fn the_profile_may_not_live_under_a_protected_path() {
        let (tmp, setup) = (Tmp::new("protected"), setup());
        let inside = on(tmp.join("inside"));
        let error = match open(Some(&inside), &[tmp.to_path_buf()], &setup, Console::silent()) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("expected the profile to be refused"),
        };
        assert!(error.contains("protected"), "{error}");
        assert!(!tmp.join("inside").exists());
    }

    #[test]
    fn install_profile_image_seeds_only_an_empty_profile() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("install"), setup());
        let fixture = image(STOCK, 7940);
        let dir = profile(&tmp.dir());
        install_profile_image(&tables, &dir, &fixture).unwrap();
        let primary = fs::read(dir.join("save.openosaka")).unwrap();
        assert_eq!(primary, fixture, "published as given: it is already the image a first normal commit would write");
        // The run that opens the profile starts from the installed progression.
        let (_store, source) = open(Some(&on(tmp.dir())), &[], &setup, Console::silent()).unwrap();
        let expected = openosaka_content::native_save::parse_native_save(&fixture).unwrap();
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(
            (parsed.progress().camera_words, parsed.progress().balance),
            (expected.camera_words, expected.balance)
        );
        drop((_store, parsed));
        // A second install keeps the profile untouched, even with a different image.
        let error = install_profile_image(&tables, &dir, &image(STOCK, 112)).unwrap_err().to_string();
        assert!(error.contains("already has a native save"), "{error}");
        assert_eq!(fs::read(dir.join("save.openosaka")).unwrap(), primary);
    }

    #[test]
    fn install_profile_image_refuses_invalid_images_without_publishing() {
        let tables = tables();
        let tmp = Tmp::new("install-invalid");
        let empty = from_save(&tables, &[]);
        let incomplete =
            encode_native_save(&ProgressView { camera_words: STOCK, balance: 0, items: &empty.saved_items()[1..] })
                .unwrap();
        for bad in [incomplete, b"not a native save".to_vec()] {
            assert!(install_profile_image(&tables, &tmp.dir(), &bad).is_err());
            assert!(!tmp.dir().join("save.openosaka").exists());
        }
    }

    #[test]
    fn only_the_default_save_is_made_by_a_run_any_other_must_exist() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("unknown-save"), setup());
        let named = Persistence::new(tmp.dir(), SaveName::new("second").unwrap());
        let error = open_err(&named, &setup);
        assert!(error.contains("no save named `second`") && error.contains("save create second"), "{error}");
        assert!(!tmp.dir().join("second").exists(), "a mistyped name leaves nothing behind");

        install_profile_image(&tables, &tmp.dir().join("second"), &image(STOCK, 42)).unwrap();
        let (_store, source) = open(Some(&named), &[], &setup, Console::silent()).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, 42);
    }

    /// The profile that the previous layout kept directly in the state directory becomes the `default` save, so the
    /// player's progress is still there after the update.
    #[test]
    fn a_profile_of_the_earlier_layout_becomes_the_default_save() {
        let tables = tables();
        let (tmp, setup) = (Tmp::new("adopt"), setup());
        let state = tmp.dir();
        install_profile_image(&tables, &state, &image(STOCK, 777)).unwrap();
        let mut persistence = on(state.join("saves"));
        persistence.saves.legacy = Some(state.clone());

        let (_store, source) = open(Some(&persistence), &[], &setup, Console::silent()).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, 777);
        assert!(!state.join("save.openosaka").exists(), "moved, not copied");
        assert!(state.join("saves/default/save.openosaka").exists());
    }
}
