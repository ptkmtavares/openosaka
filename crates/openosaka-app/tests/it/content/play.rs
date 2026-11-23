//! `openosaka play` on the imported content: the shipped defaults, and the profile round trip across two runs.
use std::path::Path;

use openosaka_content::native_save::encode_native_save;

use crate::support::play::{Scratch, simulate_in};
use crate::support::sim::Progression;

/// `openosaka play --content <imported content>` with the isolated environment; callers add the run arguments.
fn simulate(scratch: &Scratch) -> std::process::Command {
    simulate_in(scratch, &openosaka_testkit::content())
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

/// The reported words after `label` up to the closing bracket, e.g. `camera [447c7bc8, ...]`.
fn camera_words<'a>(text: &'a str, label: &str) -> &'a str {
    let line = text
        .lines()
        .find(|line| line.starts_with(label) || line.contains(label))
        .unwrap_or_else(|| panic!("no {label:?} in:\n{text}"));
    let start = line.find('[').expect("camera words");
    &line[start..=line.find(']').expect("camera words end")]
}

/// The native image of the controlled ending profile (every receiver owned but `ending`), the profile `openosaka import`
/// would install for the original's distributed save.
fn ending_profile_image() -> Vec<u8> {
    encode_native_save(&Progression::controlled(&[]).view()).expect("encode the profile")
}

/// Seeds the (empty) save folder `dir` with the ending profile.
fn seed_profile(dir: &Path) {
    openosaka_runtime::install_profile_image(dir, &ending_profile_image()).expect("install the profile image");
}

/// Explicit write-enabled route: headless needs CLI `--persistence on` and `--saves-dir`.
fn profile_run(scratch: &Scratch, extra: &[&str], passes: &str) -> std::process::Output {
    let mut command = simulate(scratch);
    command.args(["--seed", "1791478514", "--world-seconds", "75540"]).args(extra).args(["--headless", passes]);
    command.output().unwrap()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn explicit_profile_persists_the_purchase_and_restores_the_camera_across_runs() {
    let profile = Scratch::new("profile-roundtrip", Some("small"));
    let saves_dir = profile.0.join("saves");
    let saves_dir = saves_dir.to_str().unwrap();
    let on = ["--persistence", "on", "--saves-dir", saves_dir];

    // Run one starts from the seeded profile, buys the ending (a source shop close) and ends gracefully: the profile
    // now holds the run's own state.
    seed_profile(&profile.0.join("saves/default"));
    let first = profile_run(&profile, &[&["--click", "1064", "68", "172"][..], &on].concat(), "1300");
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    let first = String::from_utf8_lossy(&first.stdout).into_owned();
    assert!(first.contains("ending owned true scene true"), "{first}");
    assert_ne!(
        camera_words(&first, "final balance"),
        "[44d6fb8d, 419ac724, 423474b1, 4202e474]",
        "the camera moved from the stock words"
    );
    let primary =
        std::fs::read(profile.0.join("saves/default/save.openosaka")).expect("a native primary was published");
    assert!(primary.starts_with(b"OPENOSV\0"));
    assert!(
        profile.0.join("saves/default/save.openosaka.bak").exists(),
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
    let published = std::fs::read(profile.0.join("saves/default/save.openosaka")).unwrap();
    // Installing an image into a profile that already has one, or recovery over a valid primary, is an error.
    assert!(
        openosaka_runtime::install_profile_image(&profile.0.join("saves/default"), &ending_profile_image()).is_err()
    );
    let refused = profile_run(&profile, &[&on[..], &["--recover-backup"][..]].concat(), "1");
    assert!(!refused.status.success());
    assert_eq!(
        std::fs::read(profile.0.join("saves/default/save.openosaka")).unwrap(),
        published,
        "refused runs write nothing"
    );
}
