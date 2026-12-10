//! `openosaka play` command-line contract that never reaches the imported content: missing content and the persistence
//! flags. The runs that start a world are in `content::play`.
use crate::support::play::{Scratch, simulate_in};

#[test]
fn missing_content_names_the_import_command() {
    let scratch = Scratch::new("no-content", None);
    let missing = scratch.0.join("nothing-here");
    let output = scratch
        .0
        .command()
        .args(["play", "--persistence", "off", "--headless", "1", "--content"])
        .arg(&missing)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "missing content is `not set up`");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("content not found at {}", missing.display())), "{stderr}");
    assert!(stderr.contains("openosaka import --game"), "{stderr}");
}

#[test]
fn headless_persistence_without_explicit_cli_on_and_saves_dir_errors_before_any_profile_access() {
    let scratch = Scratch::new("implicit-on", None);
    // An implicitly loaded default settings file asking for persistence, then an explicit --config doing so.
    let default_config = scratch.0.join("config/openosaka");
    std::fs::create_dir_all(&default_config).unwrap();
    std::fs::write(default_config.join("settings.toml"), "[game]\npersistence = true\n").unwrap();
    let explicit = scratch.0.join("explicit.toml");
    std::fs::write(
        &explicit,
        // A literal string: a Windows path's backslashes are not escapes.
        format!("[game]\npersistence = true\n[paths]\nsaves = '{}'\n", scratch.0.join("file-save").display()),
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

/// Every simulation item gate has a corresponding scene model.
#[test]
fn item_table_covers_the_scene_element_receivers() {
    let progression = crate::support::sim::Progression::reference();
    let items = openosaka_sim::items::from_save(crate::support::sim::tables(), progression.items());
    let mut keys: Vec<&str> = items.scene_element_gates().map(|(key, _)| key).collect();
    let mut table: Vec<&str> = crate::support::sim::catalog().item_models().iter().map(|&(key, _, _)| key).collect();
    keys.sort();
    table.sort();
    assert_eq!(keys, table);
}
