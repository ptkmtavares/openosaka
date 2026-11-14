//! A request for a module this build was compiled without prints a `warning:` line on stderr and then continues or,
//! when nothing is left to run, ends with `nothing to run`. Each test exists only in the build that leaves its
//! feature out (`cargo test -p openosaka-app --no-default-features --test compiled_out` runs them all); in a build with
//! every feature the file is empty.
#![cfg(not(all(
    feature = "import",
    feature = "mods",
    feature = "debug",
    feature = "report",
    feature = "window",
    feature = "wallpaper"
)))]
use std::{
    error::Error,
    path::{Path, PathBuf},
    process::{Command, Output},
};

type TestResult = Result<(), Box<dyn Error>>;

/// A disposable directory under cargo's `CARGO_TARGET_TMPDIR`, removed on drop. Its `home`, `config` and `state`
/// directories replace the user's, so no real settings file is read or created.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let path =
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("compiled-out-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("home"))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// A content directory whose base layer has no resources: enough for `play` to accept `--content`.
    #[cfg(not(all(feature = "window", feature = "wallpaper")))]
    fn empty_content(&self) -> Result<String, Box<dyn Error>> {
        let content = self.0.join("content");
        std::fs::create_dir_all(content.join("base"))?;
        std::fs::write(
            content.join("base/content.toml"),
            "format = 1\nimporter = \"compiled-out\"\nsource = []\ncursors = []\n",
        )?;
        Ok(content.to_string_lossy().into_owned())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `openosaka args..` in the isolated environment.
fn run(scratch: &Scratch, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_openosaka"))
        .env("HOME", scratch.path().join("home"))
        .env("XDG_CONFIG_HOME", scratch.path().join("config"))
        .env("XDG_STATE_HOME", scratch.path().join("state"))
        .env("APPDATA", scratch.path().join("config"))
        .env("LOCALAPPDATA", scratch.path().join("state"))
        .args(args)
        .output()?)
}

/// Asserts that `output` failed with `nothing to run` after the compiled-out warning for `request`.
#[cfg(not(all(feature = "import", feature = "mods", feature = "debug", feature = "report", feature = "window")))]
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
#[cfg(not(feature = "mods"))]
fn the_mod_subcommand_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("mods")?;
    refused(&run(&scratch, &["mod", "list"])?, "mods", "the `mod` subcommand");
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
    Ok(())
}

#[test]
#[cfg(not(feature = "report"))]
fn the_report_subcommand_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("report")?;
    refused(&run(&scratch, &["report", "--list"])?, "report", "the `report` subcommand");
    Ok(())
}

#[test]
#[cfg(all(feature = "debug", not(feature = "window")))]
fn the_reference_tool_needs_the_window() -> TestResult {
    let scratch = Scratch::new("reference")?;
    let output = run(&scratch, &["debug", "reference", "--sample", "queue-v34", "--capture-dir", "captures"])?;
    refused(&output, "window", "the reference-capture tool");
    Ok(())
}

#[test]
#[cfg(not(feature = "window"))]
fn a_window_run_warns_and_has_nothing_to_run() -> TestResult {
    let scratch = Scratch::new("window")?;
    let content = scratch.empty_content()?;
    let output = run(&scratch, &["play", "--content", &content])?;
    refused(&output, "window", "a window run (only `play --headless` runs here)");
    Ok(())
}

/// `display.mode = "wallpaper"` without the `wallpaper` feature warns and runs as an ordinary run: it goes on to build the world
/// (which fails on the empty content here), so it ends with that error and not with `nothing to run`.
#[test]
#[cfg(not(feature = "wallpaper"))]
fn wallpaper_mode_warns_and_continues_as_an_ordinary_run() -> TestResult {
    let scratch = Scratch::new("wallpaper")?;
    let config = scratch.path().join("settings.toml");
    std::fs::write(&config, "[display]\nmode = \"wallpaper\"\n")?;
    let content = scratch.empty_content()?;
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
    let warning = "warning: display.mode = \"wallpaper\" (running as an ordinary window instead) is unavailable: this build has no `wallpaper` feature";
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(warning), "{stderr}");
    assert!(!stderr.contains("nothing to run"), "the run went on past the warning: {stderr}");
    Ok(())
}
