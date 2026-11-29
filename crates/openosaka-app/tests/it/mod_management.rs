//! Installed-mod management through the command line, without imported game content.
#![cfg(feature = "mods")]

use std::{error::Error, fs, path::Path, process::Output};

use crate::support::{Scratch, stderr, stdout};

type TestResult = Result<(), Box<dyn Error>>;

fn run(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    let content = scratch.path().join("content");
    let mut command = scratch.command();
    Ok(command.arg("--content").arg(content).arg("mod").args(args).output()?)
}

fn success(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    let output = run(scratch, args)?;
    assert!(output.status.success(), "{args:?}: {}", stderr(&output));
    Ok(output)
}

fn source(path: &Path, id: &str, version: &str) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(path)?;
    fs::write(path.join("mod.toml"), format!("api = 1\nid = \"{id}\"\nname = \"{id}\"\nversion = \"{version}\"\n"))?;
    Ok(())
}

#[test]
fn order_changes_and_removal_work_without_imported_content() -> TestResult {
    let scratch = Scratch::new("mod-management-order")?;
    let mods = scratch.path().join("mods");
    source(&mods.join("a"), "a", "1")?;
    source(&mods.join("b"), "b", "1")?;
    let order = mods.join("order.txt");
    fs::write(&order, b"\xef\xbb\xbf# comment\r\na\r\nb\r\na\r\n")?;

    success(&scratch, &["move", "b", "--before", "a"])?;
    let moved = fs::read(&order)?;
    assert!(moved.starts_with(b"\xef\xbb\xbf# comment\r\n"));
    success(&scratch, &["disable", "a"])?;
    let disabled = fs::read_to_string(&order)?;
    assert!(!disabled.lines().any(|line| line == "a"));
    let unchanged = fs::read(&order)?;
    let noop = success(&scratch, &["disable", "a"])?;
    assert_eq!(fs::read(&order)?, unchanged);
    assert!(!stdout(&noop).contains("Changes take effect"));
    success(&scratch, &["enable", "a"])?;
    let enabled = fs::read_to_string(&order)?;
    assert!(enabled.find("b\r\n").unwrap() < enabled.rfind("a\r\n").unwrap());

    let removed = success(&scratch, &["remove", "a"])?;
    assert!(stdout(&removed).contains("Previous source:"));
    assert!(stdout(&removed).contains("Changes take effect the next time OpenOsaka starts."));
    assert!(!mods.join("a").exists());
    assert_eq!(
        fs::read(mods.join(".recovery/a-1/a/mod.toml"))?,
        b"api = 1\nid = \"a\"\nname = \"a\"\nversion = \"1\"\n"
    );
    assert!(!fs::read_to_string(order)?.lines().any(|line| line == "a"));
    Ok(())
}

#[test]
fn install_update_and_disabled_listing() -> TestResult {
    let scratch = Scratch::new("mod-management-update")?;
    openosaka_import::ContentWriter::new(&scratch.path().join("content/base"))?.finish(Vec::new(), Vec::new())?;
    let first = scratch.path().join("first");
    let replacement = scratch.path().join("replacement");
    source(&first, "sample", "1")?;
    source(&replacement, "sample", "2")?;
    success(&scratch, &["add", &first.to_string_lossy()])?;
    let mods = scratch.path().join("mods");
    let order = fs::read(mods.join("order.txt"))?;
    let update = success(&scratch, &["update", &replacement.to_string_lossy()])?;
    assert!(stdout(&update).contains("Previous source:"));
    assert_eq!(fs::read(mods.join("order.txt"))?, order);
    assert!(fs::read_to_string(mods.join("sample/mod.toml"))?.contains("version = \"2\""));
    assert!(fs::read_to_string(mods.join(".recovery/sample-1/sample/mod.toml"))?.contains("version = \"1\""));

    fs::write(replacement.join("mod.toml"), b"invalid")?;
    assert!(!run(&scratch, &["update", &replacement.to_string_lossy()])?.status.success());
    assert_eq!(fs::read(mods.join("order.txt"))?, order);
    assert!(fs::read_to_string(mods.join("sample/mod.toml"))?.contains("version = \"2\""));

    success(&scratch, &["disable", "sample"])?;
    let list = success(&scratch, &["list"])?;
    assert!(stdout(&list).contains("[disabled]"), "{}", stdout(&list));
    Ok(())
}

#[test]
fn move_requires_exactly_one_relative_flag() -> TestResult {
    let scratch = Scratch::new("mod-management-arguments")?;
    for args in [&["move", "a"][..], &["move", "a", "--before", "b", "--after", "c"]] {
        let output = run(&scratch, args)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}: {}", stderr(&output));
    }
    Ok(())
}
