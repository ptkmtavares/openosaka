//! Startup profile selection and the composed save validator.
//!
//! Under the writer-session lock the validated native primary wins; with no primary and no backup the run starts
//! from the original's verified fresh state and nothing is written until the first source save request or
//! graceful end. The legacy `tsu_han.dat` is never read here: `openosaka import` converts it with `openosaka-import`
//! and installs the native image ([`install_profile_image`]).
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use openosaka_config::Persistence;
use openosaka_content::{
    native_save::{NativeSave, NativeSaveError, parse_native_save},
    save::{ItemKey, ProgressView, SavedItem},
};
use openosaka_scene::{SceneError, scene::SceneSetup};
use openosaka_sim::items::{RECEIVERS, validate_native};

use crate::persistence::{ProfileStore, StoreError, ValidationError};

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
            Self::AlreadySaved(_) => None,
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
pub(super) fn validate_image(bytes: &[u8], setup: &SceneSetup) -> Result<(), ValidationError> {
    let save = parse_native_save(bytes).map_err(|error| match error {
        NativeSaveError::UnsupportedVersion(version) => ValidationError::UnsupportedVersion(version),
        invalid @ NativeSaveError::Invalid { .. } => ValidationError::Invalid(invalid.to_string()),
    })?;
    validate_native(&save.items).map_err(|error| ValidationError::Invalid(error.to_string()))?;
    setup.validate_committed_camera(save.camera_words).map_err(|error| ValidationError::Invalid(error.to_string()))
}

/// Where this run's initial progression comes from; owns the bytes the progress view borrows: the store's
/// validated primary image (shared with the store's last-good cache, never copied) or the fresh start.
pub(super) struct Source {
    image: Arc<Vec<u8>>,
    /// The image is the original's fresh start ([`fresh_image`]), not a saved profile.
    fresh: bool,
}

impl Source {
    /// A saved profile's native image.
    pub(super) fn native(image: Arc<Vec<u8>>) -> Self {
        Self { image, fresh: false }
    }

    /// The original's fresh start.
    pub(super) fn fresh(image: Arc<Vec<u8>>) -> Self {
        Self { image, fresh: true }
    }

    /// The native image a session journal keeps so that a replay starts from the same progression; `None` for the
    /// fresh start, which a replay rebuilds on its own.
    pub(super) fn start_image(&self) -> Option<&[u8]> {
        (!self.fresh).then_some(self.image.as_slice())
    }

    pub(super) fn parse(&self, setup: &SceneSetup) -> Result<NativeSave<'_>, ProfileError> {
        let save = parse_native_save(&self.image).map_err(ProfileError::Native)?;
        setup.validate_committed_camera(save.camera_words).map_err(ProfileError::SavedCamera)?;
        Ok(save)
    }
}

/// Balance of the constructor's fresh progression, actor `+60`. CONFIRMED by two real startups:
/// with `ClearMode = 1` the original never loads `tsu_han.dat` and starts
/// with 50000, committed camera words `[1200.0f, 0, 0, 0]` (scalar then target XYZ) and only these six
/// receivers owned (status 1); every other status is 0.
const FRESH_BALANCE: u32 = 50_000;
const FRESH_CAMERA_WORDS: [u32; 4] = [0x4496_0000, 0, 0, 0];
const FRESH_OWNED: [&str; 6] = ["chair", "door", "tv", "clothDefault", "clothPink", "nenekoCap"];

/// The native image of the original fresh start that a pending Initialize applies at the next startup,
/// validated like any native save.
pub(super) fn fresh_image(setup: &SceneSetup) -> Result<Vec<u8>, ProfileError> {
    let items: Vec<SavedItem<'_>> = RECEIVERS
        .iter()
        .map(|&(key, _, _)| SavedItem {
            key: ItemKey::Ansi(key.as_bytes()),
            status: u32::from(FRESH_OWNED.contains(&key)),
        })
        .collect();
    let view = ProgressView { camera_words: FRESH_CAMERA_WORDS, balance: FRESH_BALANCE, items: &items };
    let image = openosaka_content::native_save::encode_native_save(&view).map_err(ProfileError::Encode)?;
    validate_image(&image, setup).map_err(ProfileError::FreshStart)?;
    Ok(image)
}

/// Opens the profile (when enabled) and selects the initial progression source: the profile's native save, else
/// the original's verified fresh start ([`fresh_image`]). `protected` paths can never become the profile directory.
/// `quiet` suppresses the `profile:` lines on stdout.
#[expect(
    clippy::print_stdout,
    reason = "prints the `profile:` lines; stdout leaves the library in the runtime-split phase"
)]
pub(super) fn open(
    persistence: Option<&Persistence>,
    protected: &[PathBuf],
    setup: &SceneSetup,
    quiet: bool,
) -> Result<(Option<ProfileStore>, Source), ProfileError> {
    let say = |line: String| {
        if !quiet {
            println!("{line}")
        }
    };
    let Some(persistence) = persistence else { return Ok((None, Source::fresh(Arc::new(fresh_image(setup)?)))) };
    let store =
        ProfileStore::open(&persistence.dir, protected, persistence.recover, |bytes| validate_image(bytes, setup))?;
    if let Some(recovery) = store.recovery() {
        match &recovery.quarantine {
            Some(path) => {
                say(format!("profile: recovered the backup; the malformed primary is preserved at {}", path.display()))
            }
            None => say("profile: recovered the backup over a missing primary".to_owned()),
        }
    }
    let source = match store.current_image() {
        Some(image) => {
            say(format!("profile: loaded the native save from {}", persistence.dir.display()));
            Source::native(image)
        }
        None => {
            say(format!(
                "profile: no native save in {}; progression starts from the fresh state",
                persistence.dir.display()
            ));
            Source::fresh(Arc::new(fresh_image(setup)?))
        }
    };
    Ok((Some(store), source))
}

/// Installs a native image (for example the image `openosaka import --save` writes for a legacy `tsu_han.dat`) as the
/// primary save of the profile under `save_dir`, through the normal validated, atomic publication (one backup
/// generation). The image must pass the complete native validation (`validate_image`); a profile that already
/// has a native save is refused and left unchanged.
pub fn install_profile_image(save_dir: &Path, image: &[u8]) -> Result<(), ProfileError> {
    let setup = SceneSetup::source();
    let mut store = ProfileStore::open(save_dir, &[], false, |bytes| validate_image(bytes, &setup))?;
    if store.current_image().is_some() {
        return Err(ProfileError::AlreadySaved(save_dir.to_path_buf()));
    }
    store.commit(image.to_vec(), |bytes| validate_image(bytes, &setup))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_content::native_save::encode_native_save;
    use openosaka_sim::items::from_save;
    use std::fs;

    /// The native profile image of the ending capture's `tsu_han.dat`, generated once with
    /// `openosaka import --save "$OPENOSAKA_RUNTIME/ending-native-20261010-01/assets/tsu_han.dat" --save-dir "$OPENOSAKA_RUNTIME/native-fixtures/ending-profile"`.
    fn fixture_image() -> Vec<u8> {
        let path = openosaka_testkit::runtime().join("native-fixtures/ending-profile/save.openosaka");
        fs::read(&path).unwrap_or_else(|error| {
            panic!(
                "{} is missing ({error}): generate it with `openosaka import --save \"$OPENOSAKA_RUNTIME/ending-native-20261010-01/assets/tsu_han.dat\" --save-dir \"$OPENOSAKA_RUNTIME/native-fixtures/ending-profile\"`",
                path.display()
            )
        })
    }

    fn setup() -> SceneSetup {
        SceneSetup::source().with_camera_aspect(4.0 / 3.0)
    }

    use openosaka_testkit::Scratch as Tmp;

    fn image(words: [u32; 4], balance: u32) -> Vec<u8> {
        let state = from_save(&[]);
        let items = state.saved_items();
        encode_native_save(&ProgressView { camera_words: words, balance, items: &items }).unwrap()
    }

    const STOCK: [u32; 4] = [0x44d6_fb8d, 0x419a_c724, 0x4234_74b1, 0x4202_e474];

    fn on(dir: PathBuf) -> Persistence {
        Persistence { dir, recover: false }
    }

    fn open_err(persistence: &Persistence, setup: &SceneSetup) -> String {
        match open(Some(persistence), &[], setup, false) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("expected the profile to be refused"),
        }
    }

    #[test]
    fn composed_validator_accepts_complete_images_and_classifies_the_rest() {
        let setup = setup();
        let good = image(STOCK, 7940);
        validate_image(&good, &setup).unwrap();

        let mut future = good.clone();
        future[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(validate_image(&future, &setup), Err(ValidationError::UnsupportedVersion(2)));
        assert_eq!(
            validate_image(&future[..20], &setup),
            Err(ValidationError::UnsupportedVersion(2)),
            "oversized files hand over only the header"
        );

        let empty = from_save(&[]);
        let incomplete =
            encode_native_save(&ProgressView { camera_words: STOCK, balance: 0, items: &empty.saved_items()[1..] })
                .unwrap();
        assert!(
            matches!(validate_image(&incomplete, &setup), Err(ValidationError::Invalid(message)) if message.contains("missing"))
        );
        // Finite words whose derived setter matrices overflow are refused by the camera math, not the codec.
        let overflow = image([1000f32.to_bits(), f32::MAX.to_bits(), 0, f32::MAX.to_bits()], 0);
        assert!(
            matches!(validate_image(&overflow, &setup), Err(ValidationError::Invalid(message)) if message.contains("camera"))
        );
        let mut corrupt = good;
        *corrupt.last_mut().unwrap() ^= 1;
        assert!(matches!(validate_image(&corrupt, &setup), Err(ValidationError::Invalid(_))));
    }

    #[test]
    fn empty_profile_and_stateless_runs_start_fresh_and_create_no_primary() {
        let (tmp, setup) = (Tmp::new("empty"), setup());
        let (store, source) = open(Some(&on(tmp.dir())), &[], &setup, false).unwrap();
        assert!(store.is_some());
        assert_eq!(
            source.image.as_slice(),
            fresh_image(&setup).unwrap().as_slice(),
            "an empty profile starts from the fresh state"
        );
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(parsed.progress().camera_words, FRESH_CAMERA_WORDS);
        assert_eq!(parsed.progress().balance, FRESH_BALANCE);
        let mut names: Vec<_> = fs::read_dir(tmp.dir()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        assert_eq!(names, ["save.lock"], "nothing is published at startup");
        let (none, stateless) = open(None, &[], &setup, false).unwrap();
        assert!(none.is_none());
        assert_eq!(stateless.parse(&setup).unwrap().progress().balance, FRESH_BALANCE);
    }

    #[test]
    fn existing_native_primary_wins_and_recover_on_it_is_an_error() {
        let (tmp, setup) = (Tmp::new("existing"), setup());
        let (store, _) = open(Some(&on(tmp.dir())), &[], &setup, false).unwrap();
        let mut store = store.unwrap();
        store.commit(image(STOCK, 111), |bytes| validate_image(bytes, &setup)).unwrap();
        drop(store);

        let (_store, source) = open(Some(&on(tmp.dir())), &[], &setup, false).unwrap();
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(parsed.progress().balance, 111, "the native primary is preferred over the fresh start");
        drop((_store, parsed));

        let recover = Persistence { recover: true, ..on(tmp.dir()) };
        assert!(open_err(&recover, &setup).contains("primary save is valid"));
        assert_eq!(fs::read(tmp.dir().join("save.openosaka")).unwrap(), image(STOCK, 111), "the primary is untouched");
    }

    #[test]
    fn future_schema_and_missing_primary_with_backup_never_fall_back_to_the_fresh_start() {
        let (tmp, setup) = (Tmp::new("fallback"), setup());
        fs::create_dir_all(tmp.dir()).unwrap();
        let mut future = image(STOCK, 5);
        future[8..12].copy_from_slice(&9u32.to_le_bytes());
        fs::write(tmp.dir().join("save.openosaka"), &future).unwrap();
        let error = open_err(&on(tmp.dir()), &setup);
        assert!(error.contains("unsupported native save version 9"), "{error}");
        assert_eq!(fs::read(tmp.dir().join("save.openosaka")).unwrap(), future, "never downgraded or rewritten");

        fs::remove_file(tmp.dir().join("save.openosaka")).unwrap();
        fs::write(tmp.dir().join("save.openosaka.bak"), image(STOCK, 5)).unwrap();
        let error = open_err(&on(tmp.dir()), &setup);
        assert!(error.contains("explicit recovery required"), "{error}");
        let recover = Persistence { recover: true, ..on(tmp.dir()) };
        let (_store, source) = open(Some(&recover), &[], &setup, false).unwrap();
        assert_eq!(source.parse(&setup).unwrap().progress().balance, 5);
    }

    #[test]
    fn the_profile_may_not_live_under_a_protected_path() {
        let (tmp, setup) = (Tmp::new("protected"), setup());
        let inside = on(tmp.join("inside"));
        let error = match open(Some(&inside), &[tmp.to_path_buf()], &setup, false) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("expected the profile to be refused"),
        };
        assert!(error.contains("protected"), "{error}");
        assert!(!tmp.join("inside").exists());
    }

    #[test]
    #[ignore = "needs local fixtures (OPENOSAKA_RUNTIME)"]
    fn install_profile_image_seeds_only_an_empty_profile() {
        let (tmp, setup) = (Tmp::new("install"), setup());
        let fixture = fixture_image();
        install_profile_image(&tmp.dir(), &fixture).unwrap();
        let primary = fs::read(tmp.dir().join("save.openosaka")).unwrap();
        assert_eq!(primary, fixture, "published as given: it is already the image a first normal commit would write");
        // The run that opens the profile starts from the installed progression.
        let (_store, source) = open(Some(&on(tmp.dir())), &[], &setup, false).unwrap();
        let expected = openosaka_content::native_save::parse_native_save(&fixture).unwrap();
        let parsed = source.parse(&setup).unwrap();
        assert_eq!(
            (parsed.progress().camera_words, parsed.progress().balance),
            (expected.camera_words, expected.balance)
        );
        drop((_store, parsed));
        // A second install keeps the profile untouched, even with a different image.
        let error = install_profile_image(&tmp.dir(), &image(STOCK, 112)).unwrap_err().to_string();
        assert!(error.contains("already has a native save"), "{error}");
        assert_eq!(fs::read(tmp.dir().join("save.openosaka")).unwrap(), primary);
    }

    #[test]
    fn install_profile_image_refuses_invalid_images_without_publishing() {
        let tmp = Tmp::new("install-invalid");
        let empty = from_save(&[]);
        let incomplete =
            encode_native_save(&ProgressView { camera_words: STOCK, balance: 0, items: &empty.saved_items()[1..] })
                .unwrap();
        for bad in [incomplete, b"not a native save".to_vec()] {
            assert!(install_profile_image(&tmp.dir(), &bad).is_err());
            assert!(!tmp.dir().join("save.openosaka").exists());
        }
    }
}
