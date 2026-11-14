//! `openosaka play` command-line contract: defaults, missing content, persistence flags and the profile
//! round-trip across two runs. The ending, shop and determinism behavior these runs used to pin through printed
//! frame digests is tested through the runtime `Session` (`openosaka-runtime/tests/it/session.rs`). The runs that
//! start a world read the imported content named by `OPENOSAKA_CONTENT` (tier 2); the rest never reach it (tier 1).
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Root of a local fixture tree (tier 2): the directory named by `var`.
fn fixture_root(var: &str) -> PathBuf {
    let dir = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
    assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
    dir
}

/// The imported content directory (tier 2): `OPENOSAKA_CONTENT`.
fn content() -> PathBuf {
    let dir = std::env::var_os("OPENOSAKA_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
    assert!(
        dir.join("base/content.toml").is_file(),
        "OPENOSAKA_CONTENT={} holds no imported base content",
        dir.display()
    );
    dir
}

/// Disposable per-test area under cargo's `CARGO_TARGET_TMPDIR` (inside the caller-owned target dir), unique per
/// call, removed on drop. Its `home`, `config` and `state` directories replace the user's environment so no
/// default config or user profile is ever read.
struct Scratch(PathBuf);

impl Scratch {
    /// `resolution` is the run's `WindowConfig` setting (the qualified runs' `tsu_han.cfg` value).
    fn new(name: &str, resolution: Option<&str>) -> Self {
        static SEQUENCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique =
            format!("{name}-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ending-click").join(unique);
        std::fs::create_dir_all(path.join("home")).unwrap();
        let config = path.join("config/openosaka");
        std::fs::create_dir_all(&config).unwrap();
        let resolution = resolution.map_or(String::new(), |value| format!("resolution = \"{value}\"\n"));
        std::fs::write(
            config.join("settings.toml"),
            format!(
                "[modern]\nsmooth_transitions = false\nsmooth_lighting = false\nsecondary_physics = false\n[display]\nui_scale = \"original\"\n{resolution}"
            ),
        )
        .unwrap();
        Self(path.canonicalize().unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `openosaka play --content <fixture>` with the isolated environment; callers add the run arguments.
fn simulate(scratch: &Scratch) -> Command {
    simulate_in(scratch, &content())
}

/// [`simulate`] with an explicit content directory, for runs that never reach the content.
fn simulate_in(scratch: &Scratch, content: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_openosaka"));
    command
        .env("HOME", scratch.0.join("home"))
        .env("XDG_CONFIG_HOME", scratch.0.join("config"))
        .env("XDG_STATE_HOME", scratch.0.join("state"))
        .env("APPDATA", scratch.0.join("config"))
        .env("LOCALAPPDATA", scratch.0.join("state"))
        .env_remove("OPENOSAKA_ORIGINAL")
        .arg("play")
        .arg("--content")
        .arg(content);
    command
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn default_settings_start_headlessly_with_the_shipped_window_config() {
    let scratch = Scratch::new("defaults", None);
    let output = simulate(&scratch).args(["--persistence", "off", "--headless", "1"]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.lines().any(|line| line == "window 1280x1024 (WindowConfig 2)"), "{text}");
    assert!(
        text.lines()
            .any(|line| line.starts_with("camera restored [44960000, 00000000, 00000000, 00000000] balance 50000")),
        "{text}"
    );
    assert!(text.lines().any(|line| line.starts_with("pass 1 updates 1 ")), "{text}");
}

#[test]
fn missing_content_names_the_import_command() {
    let scratch = Scratch::new("no-content", None);
    let missing = scratch.0.join("nothing-here");
    let output = Command::new(env!("CARGO_BIN_EXE_openosaka"))
        .env("HOME", scratch.0.join("home"))
        .env("XDG_CONFIG_HOME", scratch.0.join("config"))
        .env("XDG_STATE_HOME", scratch.0.join("state"))
        .env("APPDATA", scratch.0.join("config"))
        .env("LOCALAPPDATA", scratch.0.join("state"))
        .args(["play", "--persistence", "off", "--headless", "1", "--content"])
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "missing content is `not set up`");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = format!(
        "content not found at {}; run: openosaka import --game <original-dir> --content {}",
        missing.display(),
        missing.display()
    );
    assert!(stderr.contains(&expected), "{stderr}");
    assert!(stderr.contains("Run: openosaka import --game <original-game-dir>"), "{stderr}");
}

/// The reported words after `label` up to the closing bracket, e.g. `camera [447c7bc8, ...]`.
fn camera_words<'a>(text: &'a str, label: &str) -> &'a str {
    let line = text
        .lines()
        .find(|line| line.starts_with(label) || line.contains(label))
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    let start = line.find('[').expect("camera words");
    &line[start..=line.find(']').expect("camera words end")]
}

/// The qualified controlled-ending run's legacy save (`WindowConfig` 0 in its `tsu_han.cfg`).
fn ending_dat() -> PathBuf {
    fixture_root("OPENOSAKA_RUNTIME").join("ending-native-20261010-01/assets/tsu_han.dat")
}

/// The native image `openosaka import` installs for a legacy `tsu_han.dat`.
fn native_image(dat: &Path) -> Vec<u8> {
    openosaka_import::legacy_save::to_native_image(&std::fs::read(dat).unwrap()).expect("convert the legacy save")
}

/// Seeds the (empty) profile `dir` from the legacy `dat` the way `openosaka import` does.
fn seed_profile(dir: &Path, dat: &Path) {
    openosaka_runtime::install_profile_image(dir, &native_image(dat)).expect("install the profile image");
}

/// Explicit write-enabled route: headless needs CLI `--persistence on` and `--save-dir`.
fn profile_run(scratch: &Scratch, extra: &[&str], passes: &str) -> std::process::Output {
    let mut command = simulate(scratch);
    command.args(["--seed", "1791478514", "--world-seconds", "75540"]).args(extra).args(["--headless", passes]);
    command.output().unwrap()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn explicit_profile_persists_the_purchase_and_restores_the_camera_across_runs() {
    let profile = Scratch::new("profile-roundtrip", Some("small"));
    let save_dir = profile.0.join("saves");
    let save_dir = save_dir.to_str().unwrap();
    let dat = ending_dat();
    let dat_before = std::fs::read(&dat).unwrap();
    let on = ["--persistence", "on", "--save-dir", save_dir];

    // Run one starts from the profile seeded with the legacy save, buys the ending (a source shop close) and ends
    // gracefully: the profile now holds the run's own state.
    seed_profile(&profile.0.join("saves"), &dat);
    let first = profile_run(&profile, &[&["--click", "1064", "68", "172"][..], &on].concat(), "1300");
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    let first = String::from_utf8_lossy(&first.stdout).into_owned();
    assert!(first.contains("ending owned true scene true"), "{first}");
    assert_ne!(
        camera_words(&first, "final balance"),
        "[44d6fb8d, 419ac724, 423474b1, 4202e474]",
        "the camera moved from the stock words"
    );
    let primary = std::fs::read(profile.0.join("saves/save.openosaka")).expect("a native primary was published");
    assert!(primary.starts_with(b"OPENOSV\0"));
    assert!(
        profile.0.join("saves/save.openosaka.bak").exists(),
        "the shop-close save became the backup of the shutdown save"
    );

    // Run two starts from the native primary: the purchase persists and the camera is exactly the saved one.
    let second = profile_run(&profile, &on, "1");
    assert!(second.status.success(), "{}", String::from_utf8_lossy(&second.stderr));
    let second = String::from_utf8_lossy(&second.stdout).into_owned();
    assert!(second.contains("profile: loaded the native save"), "{second}");
    assert!(second.lines().any(|line| line == "ending owned true scene false"), "{second}");
    assert!(second.lines().any(|line| line == "tv draws crt 0 lcd 5"), "{second}");
    assert_eq!(camera_words(&second, "camera restored"), camera_words(&first, "final balance"));

    // Run two ended gracefully too, so the primary now holds its own final state.
    let published = std::fs::read(profile.0.join("saves/save.openosaka")).unwrap();
    // Installing a legacy save into a profile that already has one, or recovery over a valid primary, is an error.
    assert!(openosaka_runtime::install_profile_image(&profile.0.join("saves"), &native_image(&dat)).is_err());
    let refused = profile_run(&profile, &[&on[..], &["--recover-backup"][..]].concat(), "1");
    assert!(!refused.status.success());
    assert_eq!(std::fs::read(profile.0.join("saves/save.openosaka")).unwrap(), published, "refused runs write nothing");

    // The legacy input was only read.
    assert_eq!(std::fs::read(&dat).unwrap(), dat_before);
}

#[test]
fn headless_persistence_without_explicit_cli_on_and_save_dir_errors_before_any_profile_access() {
    let scratch = Scratch::new("implicit-on", None);
    // An implicitly loaded default settings file asking for persistence, then an explicit --config doing so.
    let default_config = scratch.0.join("config/openosaka");
    std::fs::create_dir_all(&default_config).unwrap();
    std::fs::write(default_config.join("settings.toml"), "[game]\npersistence = true\n").unwrap();
    let explicit = scratch.0.join("explicit.toml");
    std::fs::write(
        &explicit,
        // A literal string: a Windows path's backslashes are not escapes.
        format!("[game]\npersistence = true\n[paths]\nsave_dir = '{}'\n", scratch.0.join("file-save").display()),
    )
    .unwrap();
    for config in [None, Some(explicit)] {
        let mut command = simulate_in(&scratch, &scratch.0.join("no-content"));
        command.args(["--headless", "1"]);
        if let Some(config) = &config {
            command.arg("--config").arg(config);
        }
        let output = command.output().unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("--persistence on"), "{stderr}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("window "), "no world is created");
    }
    for path in ["state/openosaka", "file-save"] {
        assert!(!scratch.0.join(path).exists(), "{path} was created");
    }
    // Only the CLI pair enables it; `--persistence on` alone does not.
    let mut command = simulate_in(&scratch, &scratch.0.join("no-content"));
    command.args(["--headless", "1", "--persistence", "on"]);
    assert!(!command.output().unwrap().status.success());
}
