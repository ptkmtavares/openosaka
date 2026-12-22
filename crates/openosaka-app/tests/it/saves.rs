//! `openosaka save`: the named saves from the command line, in an isolated environment. A save is made by `save create`,
//! which starts from the original's fresh state, so no imported content and no fixture file is needed.
use std::error::Error;

use serde_json::Value;

use crate::support::{Scratch, stderr, stdout};

type TestResult = Result<(), Box<dyn Error>>;

/// `save list --json`: the saves by name, in order, with the one that plays.
fn listed(scratch: &Scratch) -> Result<(Vec<String>, String, Value), Box<dyn Error>> {
    let output = scratch.run(&["save", "list", "--json"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    let document: Value = serde_json::from_slice(&output.stdout)?;
    let names = document["saves"]
        .as_array()
        .ok_or("no saves array")?
        .iter()
        .map(|save| save["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    let playing = document["playing"].as_str().unwrap_or_default().to_owned();
    Ok((names, playing, document))
}

/// Runs `openosaka save ARGS` and requires it to succeed.
fn save(scratch: &Scratch, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let mut full = vec!["save"];
    full.extend(args);
    let output = scratch.run(&full)?;
    assert!(output.status.success(), "save {args:?}: {}", stderr(&output));
    Ok(stdout(&output))
}

/// Runs `openosaka save ARGS`, requires exit status `code` and a message that has `expected`.
fn refused(scratch: &Scratch, args: &[&str], code: i32, expected: &str) -> TestResult {
    let mut full = vec!["save"];
    full.extend(args);
    let output = scratch.run(&full)?;
    assert_eq!(output.status.code(), Some(code), "save {args:?}: {}", stderr(&output));
    assert!(stderr(&output).contains(expected), "save {args:?}: {}", stderr(&output));
    Ok(())
}

#[test]
fn saves_are_made_copied_renamed_and_deleted_and_the_one_that_plays_is_kept() -> TestResult {
    let scratch = Scratch::new("saves-lifecycle")?;
    assert!(listed(&scratch)?.0.is_empty());
    assert!(stdout(&scratch.run(&["save", "list"])?).contains("no saves yet"));

    save(&scratch, &["create", "alpha"])?;
    save(&scratch, &["copy", "alpha", "beta"])?;
    save(&scratch, &["rename", "beta", "gamma"])?;
    let (names, playing, document) = listed(&scratch)?;
    assert_eq!(names, ["alpha", "gamma"]);
    assert_eq!(playing, "default", "making a save does not switch to it");
    let alpha = &document["saves"][0];
    assert_eq!(
        (alpha["state"].as_str(), alpha["balance"].as_u64(), alpha["owned"].as_u64()),
        (Some("ready"), Some(50_000), Some(6))
    );

    // Without a terminal a deletion needs `--yes`, and it removes only that save.
    refused(&scratch, &["delete", "gamma"], 1, "--yes")?;
    assert_eq!(listed(&scratch)?.0, ["alpha", "gamma"]);
    save(&scratch, &["delete", "gamma", "--yes"])?;
    assert_eq!(listed(&scratch)?.0, ["alpha"]);

    // Exit code and the class of every refusal; the library tests own the exact wording.
    for (args, code, expected) in [
        (vec!["create", "alpha"], 1, "already exists"),
        (vec!["copy", "alpha", "alpha"], 1, "already exists"),
        (vec!["copy", "ghost", "other"], 1, "no save named `ghost`"),
        (vec!["rename", "ghost", "other"], 1, "no save named"),
        (vec!["delete", "ghost", "--yes"], 1, "no save named"),
        (vec!["show", "ghost"], 1, "no save named"),
        (vec!["create", "Mine"], 2, "not a save name"),
        (vec!["create", "../x"], 2, "not a save name"),
    ] {
        refused(&scratch, &args, code, expected)?;
    }
    assert_eq!(listed(&scratch)?.0, ["alpha"], "refused commands changed nothing");
    Ok(())
}

#[test]
fn use_picks_the_save_that_plays_and_a_rename_or_delete_never_leaves_it_dangling() -> TestResult {
    let scratch = Scratch::new("saves-use")?;
    save(&scratch, &["create", "alpha"])?;
    save(&scratch, &["create", "beta"])?;
    let plays = || -> Result<String, Box<dyn Error>> {
        Ok(stdout(&scratch.run(&["config", "get", "game.save"])?).trim().to_owned())
    };

    refused(&scratch, &["use", "ghost"], 1, "no save named `ghost`")?;
    assert_eq!(plays()?, "\"default\"", "a refused `use` writes nothing");
    save(&scratch, &["use", "alpha"])?;
    assert_eq!(plays()?, "\"alpha\"");
    assert_eq!(listed(&scratch)?.1, "alpha");
    assert!(stdout(&scratch.run(&["save", "list"])?).lines().any(|line| line.starts_with("* alpha")));

    // The save that plays is not deleted; the file follows a rename.
    refused(&scratch, &["delete", "alpha", "--yes"], 1, "is the save that plays")?;
    save(&scratch, &["rename", "alpha", "main"])?;
    assert_eq!(plays()?, "\"main\"");
    save(&scratch, &["delete", "beta", "--yes"])?;

    // `default` is the unset state of the key, and it need not exist yet.
    save(&scratch, &["use", "default"])?;
    assert_eq!(plays()?, "\"default\"");
    assert!(
        !std::fs::read_to_string(scratch.settings())?.lines().any(|line| line.starts_with("save =")),
        "back to unset"
    );

    // Renaming the save that plays while the key is unset points the key at the new name.
    save(&scratch, &["create", "default"])?;
    save(&scratch, &["rename", "default", "first"])?;
    assert_eq!(plays()?, "\"first\"");
    Ok(())
}

#[test]
fn delete_protects_both_persistent_and_overridden_selections() -> TestResult {
    let scratch = Scratch::new("saves-delete-selections")?;
    for name in ["alpha", "beta", "gamma"] {
        save(&scratch, &["create", name])?;
    }
    save(&scratch, &["use", "alpha"])?;
    for name in ["alpha", "beta"] {
        let output = scratch.run(&["--set", "game.save=beta", "save", "delete", name, "--yes"])?;
        assert!(!output.status.success(), "{name} was deleted");
        assert!(stderr(&output).contains("is the save that plays"), "{}", stderr(&output));
    }
    let output = scratch.run(&["--set", "game.save=beta", "save", "delete", "gamma", "--yes"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(listed(&scratch)?.0, ["alpha", "beta"]);
    assert_eq!(listed(&scratch)?.1, "alpha");
    Ok(())
}

#[test]
fn rename_reports_recovery_when_settings_cannot_be_written() -> TestResult {
    let scratch = Scratch::new("saves-rename-settings-error")?;
    save(&scratch, &["create", "alpha"])?;
    save(&scratch, &["use", "alpha"])?;
    let path = scratch.settings();
    let original = std::fs::read(&path)?;
    let mut permissions = std::fs::metadata(&path)?.permissions();
    let writable = permissions.clone();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions)?;
    let output = scratch.run(&["save", "rename", "alpha", "beta"])?;
    std::fs::set_permissions(&path, writable)?;
    assert!(!output.status.success());
    assert!(stderr(&output).contains("was renamed to `beta`"), "{}", stderr(&output));
    assert!(stderr(&output).contains("save use beta"), "{}", stderr(&output));
    assert_eq!(std::fs::read(&path)?, original);
    assert_eq!(listed(&scratch)?.0, ["beta"]);
    assert_eq!(listed(&scratch)?.1, "alpha");
    save(&scratch, &["use", "beta"])?;
    assert_eq!(listed(&scratch)?.1, "beta");
    Ok(())
}

#[test]
fn a_save_leaves_as_a_file_and_comes_back_only_when_it_is_one() -> TestResult {
    let scratch = Scratch::new("saves-files")?;
    save(&scratch, &["create", "alpha"])?;
    let file = scratch.path().join("alpha.openosaka");
    save(&scratch, &["export", "alpha", &file.to_string_lossy()])?;
    assert!(std::fs::read(&file)?.starts_with(b"OPENOSV\0"), "the file is the native save");
    refused(&scratch, &["export", "alpha", &file.to_string_lossy()], 1, "never replaced")?;

    save(&scratch, &["import", &file.to_string_lossy(), "back"])?;
    assert_eq!(listed(&scratch)?.0, ["alpha", "back"]);
    refused(&scratch, &["import", &file.to_string_lossy(), "back"], 1, "already exists")?;

    let mut damaged = std::fs::read(&file)?;
    *damaged.last_mut().ok_or("empty file")? ^= 1;
    let broken = scratch.path().join("broken.openosaka");
    std::fs::write(&broken, damaged)?;
    refused(&scratch, &["import", &broken.to_string_lossy(), "junk"], 1, "not a save this version can read")?;
    refused(&scratch, &["import", &scratch.path().join("missing").to_string_lossy(), "junk"], 1, "missing")?;
    assert_eq!(listed(&scratch)?.0, ["alpha", "back"], "a refused import makes no save");
    Ok(())
}

/// Saves stay reachable when the imported content cannot be read; only `grant` needs the rules it holds.
#[test]
fn a_content_folder_that_cannot_be_read_does_not_lock_the_saves() -> TestResult {
    let scratch = Scratch::new("saves-broken-content")?;
    save(&scratch, &["create", "alpha"])?;
    let base = scratch.settings().with_file_name("content").join("base");
    std::fs::create_dir_all(&base)?;
    std::fs::write(base.join("content.toml"), "not a manifest")?;

    let output = scratch.run(&["save", "list"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("alpha"), "{}", stdout(&output));
    assert!(stderr(&output).contains("built-in rules"), "{}", stderr(&output));
    let file = scratch.path().join("alpha.openosaka");
    save(&scratch, &["export", "alpha", &file.to_string_lossy()])?;
    save(&scratch, &["copy", "alpha", "beta"])?;
    save(&scratch, &["delete", "beta", "--yes"])?;
    refused(&scratch, &["grant", "alpha", "--money", "1"], 1, "content at")?;
    Ok(())
}

#[test]
fn named_saves_leave_direct_state_files_untouched() -> TestResult {
    let scratch = Scratch::new("saves-direct-files")?;
    save(&scratch, &["create", "source"])?;
    let state = scratch.state();
    let image = std::fs::read(state.join("saves/source/save.openosaka"))?;
    for name in ["save.openosaka", "save.openosaka.bak", "save.lock"] {
        std::fs::write(state.join(name), &image)?;
    }

    assert_eq!(listed(&scratch)?.0, ["source"]);
    save(&scratch, &["create", "default"])?;
    assert_eq!(listed(&scratch)?.0, ["default", "source"]);
    for name in ["save.openosaka", "save.openosaka.bak", "save.lock"] {
        assert_eq!(std::fs::read(state.join(name))?, image, "{name}");
    }
    Ok(())
}

/// A save that a running game has open can be read, copied and exported, but not renamed or deleted.
#[test]
fn a_save_in_use_is_read_but_never_renamed_or_deleted() -> TestResult {
    let scratch = Scratch::exclusive("saves-in-use")?;
    save(&scratch, &["create", "alpha"])?;
    let lock = std::fs::OpenOptions::new().write(true).open(scratch.state().join("saves/alpha/save.lock"))?;
    // The lock the game holds while it plays: the file of the save, locked for the whole session.
    lock.lock()?;

    let (_, _, document) = listed(&scratch)?;
    assert_eq!(document["saves"][0]["in_use"].as_bool(), Some(true));
    assert!(stdout(&scratch.run(&["save", "list"])?).contains("in use"));
    save(&scratch, &["copy", "alpha", "beta"])?;
    refused(&scratch, &["rename", "alpha", "gamma"], 1, "in use")?;
    refused(&scratch, &["delete", "alpha", "--yes"], 1, "in use")?;
    assert_eq!(listed(&scratch)?.0, ["alpha", "beta"], "refused commands changed nothing");

    drop(lock);
    save(&scratch, &["delete", "alpha", "--yes"])?;
    Ok(())
}

#[test]
fn the_saves_directory_is_a_setting_and_a_damaged_save_is_told() -> TestResult {
    let scratch = Scratch::new("saves-dir")?;
    let elsewhere = scratch.path().join("elsewhere");
    let set = format!("paths.saves={}", elsewhere.display());
    let output = scratch.run(&["--set", &set, "save", "create", "alpha"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(elsewhere.join("alpha/save.openosaka").exists());
    assert!(!scratch.state().join("saves").exists(), "nothing went to the default directory");

    let primary = elsewhere.join("alpha/save.openosaka");
    let mut bytes = std::fs::read(&primary)?;
    *bytes.last_mut().ok_or("empty file")? ^= 1;
    std::fs::write(&primary, bytes)?;
    let output = scratch.run(&["--set", &set, "save", "list", "--json"])?;
    let document: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(document["saves"][0]["state"].as_str(), Some("damaged"));
    let human = scratch.run(&["--set", &set, "save", "list"])?;
    assert!(stdout(&human).contains("damaged") && stdout(&human).contains("--recover-backup"), "{}", stdout(&human));
    // Nothing is made from what does not validate.
    let copy = scratch.run(&["--set", &set, "save", "copy", "alpha", "beta"])?;
    assert_eq!(copy.status.code(), Some(1), "{}", stderr(&copy));
    assert!(!elsewhere.join("beta").exists());
    Ok(())
}
