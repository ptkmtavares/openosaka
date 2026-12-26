//! A request for a module this build was compiled without prints a `warning:` line on stderr and then continues or,
//! when nothing is left to run, ends with `nothing to run`. Each test exists only in the build that leaves its
//! feature out (`cargo test -p openosaka-app --no-default-features --test it compiled_out::` runs them all); in a build with
//! every feature the file is empty.
#![cfg(not(all(
    feature = "import",
    feature = "mods",
    feature = "debug",
    feature = "window",
    feature = "wallpaper",
    feature = "wizard"
)))]
use std::{error::Error, process::Output};

use crate::support::Scratch;

type TestResult = Result<(), Box<dyn Error>>;

/// `openosaka args..` in the isolated environment.
fn run(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    Ok(scratch.run(args)?)
}

/// Asserts that `output` failed with `nothing to run` after the compiled-out warning for `request`.
#[cfg(not(all(feature = "import", feature = "mods", feature = "debug", feature = "window", feature = "wizard")))]
fn refused(output: &Output, feature: &str, request: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let warning = format!("warning: {request} is unavailable: this build has no `{feature}` feature");
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(&warning), "{stderr}");
    assert!(stderr.contains("openosaka: nothing to run"), "{stderr}");
}

#[test]
#[cfg(not(feature = "import"))]
fn the_import_subcommand_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("import")?;
    refused(&run(&scratch, &["import", "--game", "original"])?, "import", "the `import` subcommand");
    Ok(())
}

#[test]
#[cfg(not(feature = "wizard"))]
fn the_setup_command_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("wizard")?;
    refused(&run(&scratch, &["setup"])?, "wizard", "the `setup` command");
    Ok(())
}

#[test]
#[cfg(not(feature = "mods"))]
fn the_mod_subcommand_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("mods")?;
    refused(&run(&scratch, &["mod", "list"])?, "mods", "the `mod` subcommand");
    Ok(())
}
#[test]
#[cfg(not(feature = "mods"))]
fn mod_management_compiled_out() -> TestResult {
    let scratch = Scratch::new("mods-management-compiled-out")?;
    for args in [
        &["mod", "enable", "a"][..],
        &["mod", "disable", "a"],
        &["mod", "move", "a", "--before", "b"],
        &["mod", "move", "a", "--after", "b"],
        &["mod", "update", "source.zip"],
        &["mod", "remove", "a"],
        &["mod", "targets"],
        &["mod", "targets", "models/"],
        &["mod", "targets", "--model", "OSAKA"],
        &["mod", "init", "a", "source", "--template", "material"],
        &["mod", "init", "a", "source", "--template", "sound-event"],
        &["mod", "init", "a", "source", "--template", "rules"],
        &["mod", "profile", "export", "profile.toml"],
        &["mod", "profile", "apply", "profile.toml"],
        &["mod", "build", "--check", "source", "--pack", "out.zip"],
    ] {
        refused(&run(&scratch, args)?, "mods", "the `mod` subcommand");
    }
    for args in [
        &["mod", "move", "a"][..],
        &["mod", "move", "a", "--before", "b", "--after", "c"],
        &["mod", "targets", "models/", "--model", "OSAKA"],
        &["mod", "build", "a", "--check", "source"],
        &["mod", "build", "--pack", "out.zip"],
    ] {
        let output = run(&scratch, args)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    Ok(())
}

#[test]
#[cfg(not(feature = "debug"))]
fn the_debug_subcommands_warn_and_have_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("debug")?;
    refused(&run(&scratch, &["debug", "mcp"])?, "debug", "the `debug mcp` subcommand");
    let audit = run(&scratch, &["debug", "audit", "transitions", "--out", "audit"])?;
    refused(&audit, "debug", "the `debug audit` subcommand");
    let reference = run(&scratch, &["debug", "reference", "--sample", "queue-v34", "--capture-dir", "captures"])?;
    refused(&reference, "debug", "the `debug reference` subcommand");
    refused(&run(&scratch, &["debug", "rules", "types"])?, "debug", "the `debug rules` subcommand");
    let record = run(&scratch, &["debug", "record", "--action", "yawn", "--out", "film.mp4"])?;
    refused(&record, "debug", "the `debug record` subcommand");
    Ok(())
}

#[test]
#[cfg(all(feature = "debug", not(feature = "window")))]
fn the_reference_tool_needs_the_window() -> TestResult {
    let scratch = Scratch::new("reference")?;
    let output = run(&scratch, &["debug", "reference", "--sample", "queue-v34", "--capture-dir", "captures"])?;
    refused(&output, "window", "the reference-capture tool");
    let record = run(&scratch, &["debug", "record", "--action", "yawn", "--out", "film.mp4"])?;
    refused(&record, "window", "the `debug record` subcommand");
    Ok(())
}

#[test]
#[cfg(not(feature = "window"))]
fn a_window_run_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("window")?;
    let content = scratch.empty_content()?.to_string_lossy().into_owned();
    let output = run(&scratch, &["play", "--content", &content])?;
    refused(&output, "window", "a window run (only `play --headless` runs here)");
    Ok(())
}

/// `app.mode = "wallpaper"` without the `wallpaper` feature warns and runs as an ordinary run: it goes on to build the world
/// (which fails on the empty content here), so it ends with that error and not with `nothing to run`.
#[test]
#[cfg(not(feature = "wallpaper"))]
fn wallpaper_mode_warns_and_continues_as_an_ordinary_run() -> TestResult {
    let scratch = Scratch::new("wallpaper")?;
    let config = scratch.path().join("settings.toml");
    std::fs::write(&config, "[app]\nmode = \"wallpaper\"\n")?;
    let content = scratch.empty_content()?.to_string_lossy().into_owned();
    let output = run(
        &scratch,
        &[
            "play",
            "--config",
            &config.to_string_lossy(),
            "--content",
            &content,
            "--persistence",
            "off",
            "--headless",
            "1",
        ],
    )?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let warning = "warning: app.mode = \"wallpaper\" (running as an ordinary window instead) is unavailable: this build has no `wallpaper` feature";
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(warning), "{stderr}");
    assert!(!stderr.contains("nothing to run"), "the run went on past the warning: {stderr}");
    Ok(())
}

#[test]
#[cfg(not(feature = "import"))]
fn opening_a_path_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("open")?;
    // A path that exists: a word that is no path is a mistyped command, refused before anything is opened.
    let existing = scratch.path().to_string_lossy().into_owned();
    refused(&run(&scratch, &[&existing])?, "import", "opening a path");
    Ok(())
}
