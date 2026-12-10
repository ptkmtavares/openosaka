//! The command line of the installed binary, in an isolated environment: `config` edits the settings file and `doctor`
//! reports on it. No imported game content is needed.
use std::{error::Error, path::Path, process::Output};

use serde_json::Value;

#[cfg(feature = "debug")]
use crate::support::answered;
use crate::support::{Scratch, stderr, stdout};

type TestResult = Result<(), Box<dyn Error>>;

/// The entry of `key` in `config show --json`.
fn shown(output: &Output, key: &str) -> Result<Value, Box<dyn Error>> {
    let document: Value = serde_json::from_slice(&output.stdout)?;
    document["keys"]
        .as_array()
        .and_then(|keys| keys.iter().find(|entry| entry["key"] == key))
        .cloned()
        .ok_or_else(|| format!("no `{key}` in {document}").into())
}

#[test]
fn completions_exit_quietly_when_the_pipe_is_closed() -> TestResult {
    use std::process::Stdio;

    let scratch = Scratch::new("completions-pipe")?;
    for shell in ["bash", "elvish", "fish", "powershell", "zsh"] {
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        let output = scratch.command().args(["completions", shell]).stdout(Stdio::from(writer)).output()?;
        assert!(output.status.success(), "{shell}: {}", stderr(&output));
        assert!(output.stderr.is_empty(), "{shell}: {}", stderr(&output));
    }
    Ok(())
}

#[test]
fn report_list_rejects_packaging_options() -> TestResult {
    let scratch = Scratch::new("report-list-options")?;
    for args in [&["report", "--list", "--session", "latest"][..], &["report", "--list", "--out", "report.zip"][..]] {
        let output = scratch.run(args)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}: {}", stderr(&output));
        assert!(!scratch.path().join("report.zip").exists());
    }
    Ok(())
}

#[test]
fn config_set_get_show_and_reset_round_trip() -> TestResult {
    let scratch = Scratch::new("round-trip")?;
    let set = scratch.run(&["config", "set", "graphics.backend", "vulkan"])?;
    assert!(set.status.success(), "{}", stderr(&set));
    assert!(stdout(&set).contains("graphics.backend = \"vulkan\" written to"), "{}", stdout(&set));
    assert!(std::fs::read_to_string(scratch.settings())?.contains("backend = \"vulkan\""));

    let get = scratch.run(&["config", "get", "graphics.backend"])?;
    assert_eq!(stdout(&get).trim(), "\"vulkan\"");
    let unset = scratch.run(&["config", "get", "game.seed"])?;
    assert_eq!(stdout(&unset).trim(), "unset");

    let show = scratch.run(&["config", "show", "--json"])?;
    let entry = shown(&show, "graphics.backend")?;
    assert_eq!((entry["source"].as_str(), entry["value"].as_str()), (Some("file"), Some("vulkan")));
    assert_eq!(entry["default"].as_str(), Some("auto"));
    let untouched = shown(&show, "frame.present_mode")?;
    assert_eq!(untouched["source"].as_str(), Some("default"));

    let human = scratch.run(&["config", "show"])?;
    assert!(stdout(&human).contains("backend = \"vulkan\"   (file)"), "{}", stdout(&human));
    assert!(!stdout(&human).contains("present_mode"), "{}", stdout(&human));

    let reset = scratch.run(&["config", "reset", "graphics.backend"])?;
    assert!(reset.status.success(), "{}", stderr(&reset));
    let after = scratch.run(&["config", "show", "--json"])?;
    assert_eq!(shown(&after, "graphics.backend")?["source"].as_str(), Some("default"));
    Ok(())
}

#[test]
fn a_set_on_the_command_line_shows_as_set_and_is_not_written() -> TestResult {
    let scratch = Scratch::new("set-flag")?;
    let show = scratch.run(&["--set", "audio.volume=10", "config", "show", "--json"])?;
    let entry = shown(&show, "audio.volume")?;
    assert_eq!((entry["source"].as_str(), entry["value"].as_u64()), (Some("set"), Some(10)));
    assert!(!scratch.settings().exists(), "`config show` never creates the file");
    Ok(())
}

#[test]
fn set_help_lists_settings_and_their_values() -> TestResult {
    let scratch = Scratch::new("set-help")?;
    let help = scratch.run(&["--help"])?;
    assert!(help.status.success());
    let text = stdout(&help);
    assert!(text.contains("audio.enabled = "), "{text}");
    assert!(text.contains("frame.present_mode = "), "{text}");
    for (key, hint) in [
        ("audio.enabled", "true | false"),
        ("frame.present_mode", "\"fifo\""),
        ("wallpaper.audio.enabled", "true | false"),
        ("display.nope", "keys of [display]"),
    ] {
        let missing = scratch.run(&["--set", key, "config", "show"])?;
        assert_eq!(missing.status.code(), Some(2), "{key}");
        assert!(stderr(&missing).contains(hint), "{key}: {}", stderr(&missing));
        assert!(!scratch.settings().exists(), "{key} must not change settings");
    }
    Ok(())
}

#[test]
fn config_set_refuses_a_bad_value_and_an_unknown_key() -> TestResult {
    let scratch = Scratch::new("refuse")?;
    let bad = scratch.run(&["config", "set", "frame.present_mode", "maybe"])?;
    assert_eq!(bad.status.code(), Some(1));
    assert!(stderr(&bad).contains("`frame.present_mode` must be \"fifo\""), "{}", stderr(&bad));
    let unknown = scratch.run(&["config", "set", "display.nope", "1"])?;
    assert_eq!(unknown.status.code(), Some(1));
    let message = stderr(&unknown);
    assert!(message.contains("unknown key `display.nope`") && message.contains("keys of [display]"), "{message}");
    let get = scratch.run(&["config", "get", "nope"])?;
    assert_eq!(get.status.code(), Some(1));
    assert!(stderr(&get).contains("sections:"), "{}", stderr(&get));
    Ok(())
}

#[test]
fn config_reset_all_needs_a_confirmation_without_a_terminal() -> TestResult {
    let scratch = Scratch::new("reset-all")?;
    assert!(scratch.run(&["config", "set", "audio.volume", "5"])?.status.success());
    let refused = scratch.run(&["config", "reset", "--all"])?;
    assert_eq!(refused.status.code(), Some(1));
    assert!(stderr(&refused).contains("pass --yes to confirm"), "{}", stderr(&refused));
    assert!(std::fs::read_to_string(scratch.settings())?.contains("\nvolume = 5"));
    // A file that no longer parses is replaced too.
    std::fs::write(scratch.settings(), "[frame]\npresent_mode = \"on\"\n")?;
    let reset = scratch.run(&["config", "reset", "--all", "--yes"])?;
    assert!(reset.status.success(), "{}", stderr(&reset));
    assert!(!std::fs::read_to_string(scratch.settings())?.contains("\npresent_mode = "));
    assert!(scratch.run(&["config", "show"])?.status.success());
    Ok(())
}

#[test]
fn config_preset_lists_shows_and_writes_built_in_and_user_presets() -> TestResult {
    let scratch = Scratch::new("presets")?;
    let presets = scratch.settings().with_file_name("presets");
    std::fs::create_dir_all(&presets)?;
    std::fs::write(presets.join("quiet.toml"), "[audio]\nvolume = 30\n")?;
    std::fs::write(presets.join("original.toml"), "[audio]\nvolume = 1\n")?;

    let listed = scratch.run(&["config", "preset", "list"])?;
    let list = stdout(&listed);
    let names: Vec<&str> = list.lines().filter_map(|line| line.split_whitespace().next()).collect();
    assert_eq!(names, ["default", "original", "quiet"], "{list}");
    let warning = format!("warning: {} is ignored", presets.join("original.toml").display());
    assert!(
        stderr(&listed).contains(&warning),
        "a file that shadows a built-in preset is reported: {}",
        stderr(&listed)
    );
    let show = stdout(&scratch.run(&["config", "preset", "show", "original"])?);
    assert!(show.contains("game.pacing = \"original\"") && show.contains("window.splash = \"original\""), "{show}");
    assert!(!scratch.settings().exists(), "`list` and `show` never create the file");

    let apply = scratch.run(&["config", "preset", "apply", "original"])?;
    assert!(apply.status.success(), "{}", stderr(&apply));
    assert_eq!(stdout(&scratch.run(&["config", "get", "game.pacing"])?).trim(), "\"original\"");
    assert_eq!(stdout(&scratch.run(&["config", "get", "modern.interpolation"])?).trim(), "false");
    scratch.run(&["config", "set", "audio.volume", "5"])?;

    let back = scratch.run(&["config", "preset", "apply", "default"])?;
    assert!(back.status.success(), "{}", stderr(&back));
    assert_eq!(stdout(&scratch.run(&["config", "get", "game.pacing"])?).trim(), "\"modern\"");
    let text = std::fs::read_to_string(scratch.settings())?;
    assert!(text.contains("\nvolume = 5\n") && !text.contains("\npacing = "), "{text}");

    let user = scratch.run(&["config", "preset", "apply", "quiet"])?;
    assert!(user.status.success(), "{}", stderr(&user));
    assert_eq!(stdout(&scratch.run(&["config", "get", "audio.volume"])?).trim(), "30");
    Ok(())
}

#[test]
fn a_preset_on_the_command_line_shows_as_preset_loses_to_set_and_is_not_written() -> TestResult {
    let scratch = Scratch::new("preset-flag")?;
    let show = scratch.run(&["--preset", "original", "--set", "game.pacing=modern", "config", "show", "--json"])?;
    assert!(show.status.success(), "{}", stderr(&show));
    let pacing = shown(&show, "game.pacing")?;
    assert_eq!((pacing["source"].as_str(), pacing["value"].as_str()), (Some("set"), Some("modern")));
    let scale = shown(&show, "display.ui_scale")?;
    assert_eq!((scale["source"].as_str(), scale["value"].as_str()), (Some("preset"), Some("original")));
    assert_eq!(shown(&show, "window.fullscreen")?["source"].as_str(), Some("default"));
    assert!(!scratch.settings().exists(), "`--preset` is never written");
    Ok(())
}

#[test]
fn an_unknown_or_malformed_preset_is_refused_naming_what_exists() -> TestResult {
    let scratch = Scratch::new("preset-refuse")?;
    for args in [["config", "preset", "show", "nope"], ["config", "preset", "apply", "nope"]] {
        let refused = scratch.run(&args)?;
        assert_eq!(refused.status.code(), Some(1), "{args:?}");
        assert!(stderr(&refused).contains("unknown preset `nope`; presets: default, original"), "{}", stderr(&refused));
    }
    assert!(!scratch.settings().exists(), "a refused `apply` leaves no settings file behind");
    let run = scratch.run(&["--preset", "nope", "config", "show"])?;
    assert_eq!(run.status.code(), Some(1));
    assert!(stderr(&run).contains("unknown preset `nope`"), "{}", stderr(&run));
    let bad = scratch.run(&["--preset", "../x", "config", "show"])?;
    assert_eq!(bad.status.code(), Some(2), "a malformed name is a usage error");
    assert!(stderr(&bad).contains("is not a preset name"), "{}", stderr(&bad));
    Ok(())
}

#[test]
fn config_preset_create_snapshots_what_changed_without_the_machines_settings() -> TestResult {
    let scratch = Scratch::new("preset-create")?;
    let file = scratch.settings().with_file_name("presets").join("low.toml");
    let saves = scratch.path().join("saves");
    assert!(scratch.run(&["config", "set", "audio.volume", "30"])?.status.success());
    assert!(scratch.run(&["config", "set", "paths.saves", &saves.to_string_lossy()])?.status.success());

    // What `config show` lists as changed: the file, `--set` and `--preset` of the command.
    let created =
        scratch.run(&["--preset", "original", "--set", "frame.max_fps=30", "config", "preset", "create", "low"])?;
    assert!(created.status.success(), "{}", stderr(&created));
    assert!(stdout(&created).contains("paths.saves"), "the settings left out are named: {}", stdout(&created));
    let text = std::fs::read_to_string(&file)?;
    for wanted in ["volume = 30", "pacing = \"original\"", "max_fps = 30"] {
        assert!(text.contains(wanted), "{wanted} is not in:\n{text}");
    }
    assert!(!text.contains("saves"), "{text}");

    // The new preset is a preset like any other.
    let used = scratch.run(&["--preset", "low", "config", "show", "--json"])?;
    let (volume, fps) = (shown(&used, "audio.volume")?, shown(&used, "frame.max_fps")?);
    assert_eq!((volume["source"].as_str(), volume["value"].as_u64()), (Some("preset"), Some(30)));
    assert_eq!(fps["value"].as_u64(), Some(30));

    // A name that exists is kept unless `--force`.
    let again = scratch.run(&["config", "preset", "create", "low"])?;
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("already exists; --force replaces it"), "{}", stderr(&again));
    assert!(std::fs::read_to_string(&file)?.contains("max_fps = 30"));
    let forced = scratch.run(&["config", "preset", "create", "low", "--force"])?;
    assert!(forced.status.success(), "{}", stderr(&forced));
    assert!(
        !std::fs::read_to_string(&file)?.contains("max_fps"),
        "the file now holds only what the settings file does"
    );
    Ok(())
}

#[test]
fn config_preset_create_takes_named_settings_or_a_copy_and_refuses_what_it_cannot_make() -> TestResult {
    let scratch = Scratch::new("preset-create-forms")?;
    let presets = scratch.settings().with_file_name("presets");
    let saves = scratch.path().join("saves");
    assert!(scratch.run(&["config", "set", "paths.saves", &saves.to_string_lossy()])?.status.success());

    let named = scratch.run(&["config", "preset", "create", "named", "paths.saves", "audio.volume"])?;
    assert!(named.status.success(), "{}", stderr(&named));
    let text = std::fs::read_to_string(presets.join("named.toml"))?;
    assert!(text.contains("saves") && text.contains("volume = 100"), "named settings go in as they are: {text}");

    for source in ["original", "default"] {
        let copy = scratch.run(&["config", "preset", "create", &format!("from-{source}"), "--from", source])?;
        assert!(copy.status.success(), "{source}: {}", stderr(&copy));
    }
    assert!(
        stdout(&scratch.run(&["config", "preset", "show", "from-original"])?).contains("game.pacing = \"original\"")
    );

    // Exit code and the class of the refusal; the library tests own the exact messages.
    for (args, code, expected) in [
        (vec!["create", "original", "audio.volume"], 1, "built-in preset"),
        (vec!["create", "Mine", "audio.volume"], 1, "not a preset name"),
        (vec!["create", "none", "game.seed"], 1, "no value"),
        (vec!["create", "none", "audio.nope"], 1, "unknown key"),
        (vec!["create", "none", "--from", "nope"], 1, "unknown preset"),
        (vec!["create", "none", "--from", "original", "audio.volume"], 2, ""),
        (vec!["create", "empty"], 1, "at least one setting"),
    ] {
        let mut full = vec!["config", "preset"];
        full.extend(args.iter());
        let refused = scratch.run(&full)?;
        assert_eq!(refused.status.code(), Some(code), "{args:?}: {}", stderr(&refused));
        assert!(stderr(&refused).contains(expected), "{args:?}: {}", stderr(&refused));
    }
    assert!(!presets.join("none.toml").exists() && !presets.join("empty.toml").exists());
    Ok(())
}

#[test]
fn config_preset_delete_removes_only_your_preset_and_asks_first() -> TestResult {
    let scratch = Scratch::new("preset-delete")?;
    let file = scratch.settings().with_file_name("presets").join("mine.toml");
    assert!(scratch.run(&["config", "preset", "create", "mine", "--from", "original"])?.status.success());
    assert!(scratch.run(&["config", "preset", "apply", "mine"])?.status.success());

    let asked = scratch.run(&["config", "preset", "delete", "mine"])?;
    assert_eq!(asked.status.code(), Some(1), "no terminal, no --yes");
    assert!(stderr(&asked).contains("pass --yes to confirm"), "{}", stderr(&asked));
    assert!(file.exists());

    // The settings file is not needed to remove a file, or to copy one preset into another.
    std::fs::write(scratch.settings(), "[frame]\npresent_mode = \"not a mode\"\n")?;
    let copy = scratch.run(&["config", "preset", "create", "kept", "--from", "mine"])?;
    assert!(copy.status.success(), "{}", stderr(&copy));
    let deleted = scratch.run(&["config", "preset", "delete", "mine", "--yes"])?;
    assert!(deleted.status.success(), "{}", stderr(&deleted));
    assert!(!file.exists());
    std::fs::write(scratch.settings(), "[game]\npacing = \"original\"\n")?;
    assert_eq!(stdout(&scratch.run(&["config", "get", "game.pacing"])?).trim(), "\"original\"");
    assert!(stdout(&scratch.run(&["config", "preset", "list"])?).lines().all(|line| !line.starts_with("mine")));

    for (name, expected) in
        [("mine", "unknown preset `mine`"), ("original", "built-in preset"), ("A b", "is not a preset name")]
    {
        let refused = scratch.run(&["config", "preset", "delete", name, "--yes"])?;
        assert_eq!(refused.status.code(), Some(1), "{name}");
        assert!(stderr(&refused).contains(expected), "{name}: {}", stderr(&refused));
    }
    Ok(())
}

#[test]
fn config_preset_edit_needs_an_editor_and_one_of_your_presets() -> TestResult {
    let scratch = Scratch::new("preset-edit")?;
    assert!(scratch.run(&["config", "preset", "create", "mine", "--from", "original"])?.status.success());
    let no_editor = scratch.run(&["config", "preset", "edit", "mine"])?;
    assert_eq!(no_editor.status.code(), Some(1));
    assert!(stderr(&no_editor).contains("no editor: set VISUAL or EDITOR, or edit "), "{}", stderr(&no_editor));
    let built_in = scratch.run(&["config", "preset", "edit", "original"])?;
    assert_eq!(built_in.status.code(), Some(1));
    assert!(stderr(&built_in).contains("built-in preset"), "{}", stderr(&built_in));
    Ok(())
}

/// A script that stands for an editor: it writes `content` over the file it is given.
#[cfg(unix)]
fn editor_writing(scratch: &Scratch, content: &str) -> Result<std::path::PathBuf, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let script = scratch.path().join("editor with spaces.sh");
    std::fs::write(&script, format!("#!/bin/sh\nprintf '%s' '{content}' > \"$1\"\n"))?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    Ok(script)
}

#[cfg(unix)]
#[test]
fn config_preset_edit_opens_the_editor_and_checks_the_result() -> TestResult {
    let scratch = Scratch::new("preset-edit-run")?;
    let file = scratch.settings().with_file_name("presets").join("mine.toml");
    assert!(scratch.run(&["config", "preset", "create", "mine", "--from", "original"])?.status.success());
    let edit =
        |editor: &Path| scratch.command().args(["config", "preset", "edit", "mine"]).env("VISUAL", editor).output();

    let good = edit(&editor_writing(&scratch, "[audio]\nvolume = 5\n")?)?;
    assert!(good.status.success(), "{}", stderr(&good));
    assert_eq!(stdout(&scratch.run(&["config", "preset", "show", "mine"])?).trim(), "mine\n  audio.volume = 5");

    let bad = edit(&editor_writing(&scratch, "[audio]\nvolume = 500\n")?)?;
    assert_eq!(bad.status.code(), Some(1));
    assert!(stderr(&bad).contains("preset file") && stderr(&bad).contains("audio.volume"), "{}", stderr(&bad));
    assert!(
        std::fs::read_to_string(&file)?.contains("volume = 500"),
        "the file stays as edited, as `config edit` does"
    );

    let failed = edit(Path::new("false"))?;
    assert_eq!(failed.status.code(), Some(1));
    assert!(stderr(&failed).contains("ended with"), "{}", stderr(&failed));
    Ok(())
}

#[cfg(unix)]
#[test]
fn config_edit_accepts_editor_paths_and_arguments() -> TestResult {
    use std::os::unix::{ffi::OsStringExt, fs::PermissionsExt};

    let scratch = Scratch::new("config-editor")?;
    let mut name = b"editor ".to_vec();
    name.push(0xff);
    let editor = scratch.path().join(std::ffi::OsString::from_vec(name));
    std::fs::write(&editor, "#!/bin/sh\nprintf '[audio]\\nvolume = 5\\n' > \"$1\"\n")?;
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755))?;
    let output = scratch.command().args(["config", "edit"]).env("EDITOR", &editor).output()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&scratch.run(&["config", "get", "audio.volume"])?).trim(), "5");

    assert!(scratch.run(&["config", "set", "audio.volume", "4"])?.status.success());
    let output = scratch
        .command()
        .current_dir(scratch.path())
        .args(["config", "edit"])
        .env("EDITOR", editor.file_name().expect("editor has a file name"))
        .output()?;
    assert!(output.status.success(), "relative editor: {}", stderr(&output));
    assert_eq!(stdout(&scratch.run(&["config", "get", "audio.volume"])?).trim(), "5");

    let editor = scratch.path().join("editor.sh");
    std::fs::write(&editor, "#!/bin/sh\n[ \"$1\" = --wait ] || exit 1\nprintf '[audio]\\nvolume = 6\\n' > \"$2\"\n")?;
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755))?;
    let command = format!("{} --wait", editor.display());
    let output = scratch.command().args(["config", "edit"]).env("VISUAL", command).output()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&scratch.run(&["config", "get", "audio.volume"])?).trim(), "6");
    Ok(())
}

#[cfg(feature = "import")]
#[test]
fn import_refuses_a_preset_it_would_ignore() -> TestResult {
    let scratch = Scratch::new("import-preset")?;
    let refused = scratch.run(&["--preset", "original", "import", "--game", "original"])?;
    assert_eq!(refused.status.code(), Some(1));
    assert!(stderr(&refused).contains("import does not take --set or --preset"), "{}", stderr(&refused));
    Ok(())
}

#[test]
fn config_path_and_explain_work_without_a_file() -> TestResult {
    let scratch = Scratch::new("path-explain")?;
    let path = scratch.run(&["config", "path"])?;
    assert_eq!(Path::new(stdout(&path).trim()), scratch.settings());
    let one = scratch.run(&["config", "explain", "graphics.backend"])?;
    assert!(stdout(&one).contains("values:  \"auto\" | \"vulkan\" | \"dx12\" | \"opengl\""), "{}", stdout(&one));
    let all = scratch.run(&["config", "explain"])?;
    assert!(stdout(&all).contains("[modern]") && stdout(&all).contains("controls.report_key"), "{}", stdout(&all));
    assert!(!scratch.settings().exists());
    Ok(())
}

#[test]
fn config_edit_without_an_editor_names_the_file() -> TestResult {
    let scratch = Scratch::new("edit")?;
    let edit = scratch.run(&["config", "edit"])?;
    assert_eq!(edit.status.code(), Some(1));
    assert!(stderr(&edit).contains("no editor: set VISUAL or EDITOR, or edit "), "{}", stderr(&edit));
    Ok(())
}

/// The entry of the `name` check in a `doctor --json` report.
fn check<'a>(report: &'a Value, name: &str) -> Option<&'a Value> {
    report["checks"].as_array()?.iter().find(|check| check["name"] == name)
}

/// The content fingerprint a `doctor --json` report states, as printed (`blake3:<hex>`).
fn fingerprint(report: &Value) -> Option<String> {
    let detail = check(report, "content")?["detail"].as_str()?;
    let (_, after) = detail.split_once("fingerprint ")?;
    Some(after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect())
}

#[test]
fn doctor_json_reports_the_content_fingerprint_and_every_check() -> TestResult {
    let scratch = Scratch::new("doctor")?;
    let content = scratch.empty_content()?;
    let doctor = || -> Result<Value, Box<dyn Error>> {
        let output = scratch.run(&["--content", &content.to_string_lossy(), "doctor", "--json", "--no-gpu"])?;
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let report = doctor()?;
    assert!(report["build"]["features"].is_array() && report["build"]["commit"].is_string(), "{report}");
    let content_check = check(&report, "content").ok_or("no content check")?;
    assert_eq!(content_check["status"].as_str(), Some("ok"), "{report}");
    for name in ["build", "settings", "profile", "journal"] {
        assert!(check(&report, name).is_some(), "missing the {name} check: {report}");
    }
    assert!(check(&report, "gpu").is_none(), "--no-gpu skips the graphics check");

    // The fingerprint names the imported content: it is stable for the same content and changes with it.
    let before = fingerprint(&report).ok_or("no fingerprint")?;
    assert!(before.starts_with("blake3:") && before.len() > "blake3:".len(), "{report}");
    assert_eq!(fingerprint(&doctor()?).as_deref(), Some(before.as_str()), "the same content, the same fingerprint");
    let mut manifest = std::fs::read_to_string(content.join("base/content.toml"))?;
    manifest.push_str("# another import\n");
    std::fs::write(content.join("base/content.toml"), manifest)?;
    let after = fingerprint(&doctor()?).ok_or("no fingerprint after the change")?;
    assert_ne!(after, before, "other content, another fingerprint");
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "wallpaper"))]
#[test]
fn doctor_reports_a_wallpaper_plugin_without_execute_permissions() -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new("doctor-wallpaper")?;
    let content = scratch.empty_content()?;
    let binary = scratch.path().join("openosaka");
    let plugin = scratch.path().join("openosaka-wallpaper");
    std::fs::copy(env!("CARGO_BIN_EXE_openosaka"), &binary)?;
    let status = || -> Result<String, Box<dyn Error>> {
        let output = std::process::Command::new(&binary)
            .env("HOME", scratch.path().join("home"))
            .env("XDG_CONFIG_HOME", scratch.path().join("config"))
            .env("XDG_STATE_HOME", scratch.path().join("state"))
            .env_remove("OPENOSAKA_ORIGINAL")
            .args([
                "--content",
                &content.to_string_lossy(),
                "--set",
                "app.mode=wallpaper",
                "doctor",
                "--json",
                "--no-gpu",
            ])
            .output()?;
        let report: Value = serde_json::from_slice(&output.stdout)?;
        Ok(check(&report, "wallpaper")
            .and_then(|entry| entry["status"].as_str())
            .ok_or("no wallpaper status")?
            .to_owned())
    };
    assert_eq!(status()?, "fail");
    std::fs::write(&plugin, b"not executed")?;
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o644))?;
    assert_eq!(status()?, "fail");
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755))?;
    assert_eq!(status()?, "ok");
    Ok(())
}

#[test]
fn doctor_fails_without_content_and_names_the_fix() -> TestResult {
    let scratch = Scratch::new("doctor-no-content")?;
    let missing = scratch.path().join("no-content");
    let output = scratch.run(&["--content", &missing.to_string_lossy(), "doctor", "--no-gpu"])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("[FAIL] content:"), "{}", stdout(&output));
    assert!(stdout(&output).contains("  fix: openosaka import --game <original-game-dir>"), "{}", stdout(&output));
    assert!(stderr(&output).contains("1 check(s) failed"), "{}", stderr(&output));
    Ok(())
}

#[test]
fn doctor_reports_a_settings_file_that_does_not_parse() -> TestResult {
    let scratch = Scratch::new("doctor-bad-settings")?;
    std::fs::create_dir_all(scratch.settings().parent().ok_or("no parent")?)?;
    std::fs::write(scratch.settings(), "[frame]\npresent_mode = \"on\"\n")?;
    let output = scratch.run(&["doctor", "--no-gpu"])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("[FAIL] settings:"), "{}", stdout(&output));
    assert!(stdout(&output).contains("`frame.present_mode` must be \"fifo\", \"fifo-relaxed\""), "{}", stdout(&output));
    assert!(stdout(&output).contains("[ ok ] journal:"), "the checks that need no settings still run");
    Ok(())
}

/// The names inside a zip.
#[cfg(feature = "debug")]
fn zip_names(path: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    (0..archive.len()).map(|index| Ok(archive.by_index(index)?.name()?.into_owned())).collect()
}

#[cfg(feature = "debug")]
#[test]
fn a_crash_saves_a_bug_report_with_the_journal_and_the_panic() -> TestResult {
    let scratch = Scratch::new("crash-test")?;
    let output = scratch.run(&["--preset", "original", "--set", "audio.volume=7", "debug", "crash-test"])?;
    // A test build unwinds to 101; a release build (`panic = "abort"`) dies by SIGABRT after the hook ran.
    assert!(matches!(output.status.code(), Some(101) | None), "{:?}\n{}", output.status, stderr(&output));
    let text = stderr(&output);
    let (_, saved) = text.split_once("bug report saved to ").ok_or_else(|| format!("no report path in:\n{text}"))?;
    let zip = Path::new(saved.lines().next().ok_or("empty report path")?);
    let names = zip_names(zip)?;
    for wanted in ["header.json", "crash.json", "journal.jsonl", "doctor.json"] {
        assert!(names.iter().any(|name| name == wanted), "{wanted} is not in {names:?}");
    }
    assert!(!names.iter().any(|name| name == "settings.toml"), "the file on disk is not the session's: {names:?}");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    let header: Value = serde_json::from_reader(archive.by_name("header.json")?)?;
    let used = |key: &str| header["settings"][key].as_str().map(str::to_owned);
    assert_eq!(used("game.pacing").as_deref(), Some("\"original\""), "{header}");
    assert_eq!(used("audio.volume").as_deref(), Some("7"), "{header}");
    let crash: Value = serde_json::from_reader(archive.by_name("crash.json")?)?;
    assert_eq!(crash["message"].as_str(), Some("crash-test: deliberate panic"));

    // The crashed session is listed, and `report` packages it again to the asked file.
    let list = scratch.run(&["report", "--list"])?;
    let listing = stdout(&list);
    let row = listing.lines().find(|line| line.contains("crash-test")).ok_or("crash session is not listed")?;
    for field in ["seed 0", "update 0", "marks 0", "crashed"] {
        assert!(row.contains(field), "{row}");
    }
    let again = scratch.path().join("again.zip");
    let report = scratch.run(&["report", "--session", "latest", "--out", &again.to_string_lossy()])?;
    assert!(report.status.success(), "{}", stderr(&report));
    assert!(zip_names(&again)?.iter().any(|name| name == "crash.json"));
    assert!(stdout(&report).contains("attach it to the bug report"), "{}", stdout(&report));
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn a_crash_does_not_panic_again_when_stderr_is_closed() -> TestResult {
    let scratch = Scratch::new("crash-closed-stderr")?;
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    let status = scratch.command().args(["debug", "crash-test"]).stderr(std::process::Stdio::from(writer)).status()?;
    assert_eq!(status.code(), Some(101), "panic hook aborted instead of unwinding: {status}");
    Ok(())
}

#[test]
fn report_without_a_session_says_so() -> TestResult {
    let scratch = Scratch::new("report-empty")?;
    let output = scratch.run(&["report"])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("no recorded sessions"), "{}", stderr(&output));
    let list = scratch.run(&["report", "--list"])?;
    assert!(list.status.success() && stdout(&list).contains("no recorded sessions"), "{}", stdout(&list));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_fatal_error_exits_normally_when_stderr_is_closed() -> TestResult {
    let scratch = Scratch::new("fatal-closed-stderr")?;
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    let status = scratch.command().arg("report").stderr(std::process::Stdio::from(writer)).status()?;
    assert_eq!(status.code(), Some(1), "fatal error reporting did not return its normal exit status: {status}");
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_tools_lists_the_mcp_tools_with_their_schemas() -> TestResult {
    let scratch = Scratch::new("debug-tools")?;
    let output = scratch.run(&["debug", "tools", "--json"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    let tools: Value = serde_json::from_slice(&output.stdout)?;
    let tools = tools.as_array().ok_or("not an array")?;
    let world_step = tools.iter().find(|tool| tool["name"] == "world_step").ok_or("no world_step")?;
    assert!(world_step["input_schema"]["properties"]["passes"].is_object(), "{world_step}");
    assert!(stdout(&scratch.run(&["debug", "tools"])?).contains("frame_capture"));
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_rules_prints_the_reference_and_the_editor_definitions() -> TestResult {
    let scratch = Scratch::new("debug-rules-text")?;
    let reference = stdout(&scratch.run(&["debug", "rules", "reference"])?);
    assert!(reference.starts_with("# Rules reference"), "{reference}");
    assert!(reference.contains("### `choice_record`"));
    let types = stdout(&scratch.run(&["debug", "rules", "types"])?);
    assert!(types.contains("declare data: DataStage") && types.contains("type Facts = {"), "{types}");
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn capture_rejects_case_insensitive_variant_collisions_before_creating_output() -> TestResult {
    let scratch = Scratch::new("capture-variant-collision")?;
    let out = scratch.path().join("out");
    let output = scratch.run(&[
        "debug",
        "capture",
        "--seed",
        "1",
        "--at",
        "1",
        "--out",
        &out.to_string_lossy(),
        "--variant",
        "Demo",
        "--variant",
        "demo",
    ])?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(stderr(&output).contains("given twice"), "{}", stderr(&output));
    assert!(!out.exists(), "collision must not create the output directory");
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_run_refuses_a_bad_scenario_and_records_a_failed_call() -> TestResult {
    let scratch = Scratch::new("debug-run-bad")?;
    let bad = scratch.path().join("bad.jsonl");
    std::fs::write(&bad, "// comment\n{\"tool\": \"nope\"}\n")?;
    let output = scratch.run(&["debug", "run", &bad.to_string_lossy()])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("line 2: unknown tool `nope`"), "{}", stderr(&output));

    // Without a world, a step fails: the failure is in results.jsonl and ends the run (exit 1).
    let failing = scratch.path().join("failing.jsonl");
    std::fs::write(&failing, "{\"tool\": \"world_step\", \"args\": {\"passes\": 1}}\n{\"tool\": \"list_items\"}\n")?;
    let out = scratch.path().join("out");
    let output = scratch.run(&["debug", "run", &failing.to_string_lossy(), "--out", &out.to_string_lossy()])?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let results = std::fs::read_to_string(out.join("results.jsonl"))?;
    assert_eq!(results.lines().count(), 1, "the run stops at the first failure: {results}");
    let line: Value = serde_json::from_str(results.trim())?;
    assert_eq!((line["ok"].as_bool(), line["line"].as_u64()), (Some(false), Some(1)), "{line}");

    // `--keep-going` plays on, and a call that needs no world works without one.
    let kept = scratch.path().join("kept");
    let output =
        scratch.run(&["debug", "run", &failing.to_string_lossy(), "--out", &kept.to_string_lossy(), "--keep-going"])?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(kept.join("results.jsonl"))?.lines().count(), 2);
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_trace_preserves_existing_output_when_world_cannot_start() -> TestResult {
    let scratch = Scratch::new("trace-missing-content")?;
    let out = scratch.path().join("trace.jsonl");
    std::fs::write(&out, b"previous trace")?;
    let output =
        scratch.command().args(["debug", "trace", "--seed", "1", "--updates", "0", "--out"]).arg(&out).output()?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(std::fs::read(&out)?, b"previous trace");
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_trace_rejects_a_scenario_save_that_matches_its_output() -> TestResult {
    let scratch = Scratch::new("trace-save-collision")?;
    let out = scratch.path().join("trace-2.jsonl");
    let scenario = scratch.path().join("scenario.jsonl");
    std::fs::write(&out, b"previous trace")?;
    std::fs::write(&scenario, "{\"tool\":\"world_state\",\"save\":\"trace-{i}.jsonl\",\"repeat\":3}\n")?;
    let output = scratch
        .command()
        .args(["debug", "trace", "--seed", "1", "--updates", "0", "--scenario"])
        .arg(&scenario)
        .arg("--out")
        .arg(&out)
        .output()?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(stderr(&output).contains("conflicts with trace"), "{}", stderr(&output));
    assert_eq!(std::fs::read(&out)?, b"previous trace");
    Ok(())
}

/// The report of `debug power --json` with `extra` arguments, run against this test process.
#[cfg(feature = "debug")]
fn power_report(scratch: &Scratch, extra: &[&str]) -> Result<Value, Box<dyn Error>> {
    let pid = std::process::id().to_string();
    let mut args = vec!["debug", "power", "--pid", &pid, "--seconds", "1", "--interval", "0.5", "--json"];
    args.extend_from_slice(extra);
    let output = scratch.run(&args)?;
    assert!(output.status.success(), "{}", stderr(&output));
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[cfg(feature = "debug")]
#[test]
fn debug_power_measures_a_running_process_and_reports_every_source_without_failing() -> TestResult {
    let scratch = Scratch::new("debug-power")?;
    // Each report measures for whole seconds: run the plain one and the one with a baseline and threads side by side.
    let (report, extended) = std::thread::scope(|scope| {
        let extended =
            scope.spawn(|| power_report(&scratch, &["--baseline", "1", "--threads"]).map_err(|e| e.to_string()));
        (power_report(&scratch, &[]).map_err(|e| e.to_string()), extended.join())
    });
    let report = report?;
    let extended = extended.map_err(|_| "the extended report panicked")??;
    for source in ["package", "gpu", "process"] {
        assert!(answered(&report[source]), "{source} has neither a figure nor a reason: {report}");
    }
    if cfg!(target_os = "linux") {
        // The process is this test: its resident memory is always readable.
        assert!(report["process"]["rss_last_kib"].as_u64().is_some_and(|kib| kib > 0), "{report}");
        assert!(report["process"]["wakeups_per_s"].is_number(), "{report}");
    } else {
        assert!(report["process"]["unavailable"].is_string(), "{report}");
    }
    assert_eq!(report["target"]["pid"], std::process::id());

    assert!(extended["baseline"]["process"].is_null(), "the baseline has no process: {extended}");
    assert!(answered(&extended["baseline"]["package"]), "{extended}");

    assert!(report["threads"].is_null(), "per-thread figures are listed only on request: {report}");
    if cfg!(target_os = "linux") {
        let pid = u64::from(std::process::id());
        let threads = extended["threads"].as_array().ok_or("`threads` is a list")?;
        assert!(
            threads.iter().any(|thread| thread["tid"] == pid && thread["wakeups_per_s"].is_number()),
            "the main thread of the measured process is listed: {extended}"
        );
    }
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_power_refuses_what_it_cannot_measure() -> TestResult {
    let scratch = Scratch::new("debug-power-refused")?;
    let missing = scratch.run(&["debug", "power", "--pid", "4294967295", "--seconds", "1"])?;
    // Without /proc a pid cannot be told from another, so only Linux can refuse it.
    assert_eq!(missing.status.success(), !cfg!(target_os = "linux"), "{}", stderr(&missing));
    let settle = scratch.run(&["debug", "power", "--pid", "1", "--settle", "2"])?;
    assert!(!settle.status.success() && stderr(&settle).contains("--settle"), "{}", stderr(&settle));
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_power_spawns_a_command_and_says_when_it_ends_early() -> TestResult {
    let scratch = Scratch::new("debug-power-spawn")?;
    let binary = env!("CARGO_BIN_EXE_openosaka");
    let output = scratch.run(&["debug", "power", "--spawn", "--seconds", "5", "--json", "--", binary, "--version"])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("warning:") && stderr(&output).contains("exited on its own"),
        "{}",
        stderr(&output)
    );
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert!(report["target"]["spawned"].as_array().is_some_and(|command| command.len() == 2), "{report}");
    let failing = scratch.run(&["debug", "power", "--spawn", "--seconds", "5", "--", binary, "--no-such-option"])?;
    assert!(!failing.status.success(), "a command that fails is a failure of the run");
    Ok(())
}

/// A folder with `frame.png` (4x4, one flat colour with `changed` set to another) and a `trace.jsonl` of two lines.
#[cfg(feature = "debug")]
fn capture_folder(path: &Path, changed: Option<(u32, u32)>, second_line: &str) -> TestResult {
    std::fs::create_dir_all(path)?;
    let mut pixels = [10, 20, 30, 255].repeat(4 * 4);
    if let Some((x, y)) = changed {
        let at = (y as usize * 4 + x as usize) * 4;
        pixels[at..at + 4].copy_from_slice(&[200, 20, 30, 255]);
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels)?;
    writer.finish()?;
    std::fs::write(path.join("frame.png"), bytes)?;
    std::fs::write(path.join("trace.jsonl"), format!("{{\"u\":1,\"state\":{{\"money\":5}}}}\n{second_line}\n"))?;
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_compare_reports_the_differing_pixel_and_json_pointer() -> TestResult {
    let scratch = Scratch::new("debug-compare")?;
    let (a, b, c) = (scratch.path().join("a"), scratch.path().join("b"), scratch.path().join("c"));
    capture_folder(&a, None, "{\"u\":2,\"state\":{\"money\":6}}")?;
    capture_folder(&b, None, "{\"u\":2,\"state\":{\"money\":6}}")?;
    capture_folder(&c, Some((2, 1)), "{\"u\":2,\"state\":{\"money\":7}}")?;
    let (a, b, c) =
        (a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned(), c.to_string_lossy().into_owned());

    let same = scratch.run(&["debug", "compare", &a, &b, "--json"])?;
    assert!(same.status.success(), "{}", stderr(&same));
    assert_eq!(serde_json::from_slice::<Value>(&same.stdout)?["identical"], true);

    let out = scratch.path().join("diff");
    let different = scratch.run(&["debug", "compare", &a, &c, "--json", "--out", &out.to_string_lossy()])?;
    assert_eq!(different.status.code(), Some(1), "{}", stderr(&different));
    let report: Value = serde_json::from_slice(&different.stdout)?;
    assert_eq!(report["identical"], false);
    let files = report["files"].as_array().ok_or("no files")?;
    let frame = files.iter().find(|file| file["path"] == "frame.png").ok_or("no frame.png")?;
    assert_eq!((frame["differing_pixels"].as_u64(), frame["max_delta"].as_u64()), (Some(1), Some(190)), "{frame}");
    assert_eq!(frame["bbox"], serde_json::json!({ "x": 2, "y": 1, "width": 1, "height": 1 }));
    assert!(out.join("frame.png.diff.png").is_file());
    let trace = files.iter().find(|file| file["path"] == "trace.jsonl").ok_or("no trace.jsonl")?;
    assert_eq!(trace["first_difference"]["line"], 2, "{trace}");
    assert_eq!(trace["first_difference"]["pointers"], serde_json::json!(["/state/money"]));

    // Under a tolerance above the largest delta the pixels count as equal, and a missing file is named.
    std::fs::remove_file(Path::new(&c).join("trace.jsonl"))?;
    let tolerant = scratch.run(&["debug", "compare", &a, &c, "--json", "--tolerance", "200"])?;
    let report: Value = serde_json::from_slice(&tolerant.stdout)?;
    assert_eq!(report["only_a"], serde_json::json!(["trace.jsonl"]), "{report}");
    assert_eq!(report["files"][0]["differing_pixels"], 0);
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
fn debug_compare_reports_nested_relative_paths() -> TestResult {
    let scratch = Scratch::new("debug-compare-nested")?;
    let (a, b) = (scratch.path().join("a"), scratch.path().join("b"));
    for folder in [&a, &b] {
        std::fs::create_dir_all(folder.join("nested"))?;
    }
    std::fs::write(a.join("nested/shared.txt"), b"a")?;
    std::fs::write(b.join("nested/shared.txt"), b"b")?;
    std::fs::write(a.join("nested/only-a.txt"), b"a")?;
    std::fs::write(b.join("nested/only-b.txt"), b"b")?;
    let output = scratch.run(&["debug", "compare", &a.to_string_lossy(), &b.to_string_lossy(), "--json"])?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["only_a"], serde_json::json!(["nested/only-a.txt"]));
    assert_eq!(report["only_b"], serde_json::json!(["nested/only-b.txt"]));
    assert_eq!(report["files"][0]["path"], "nested/shared.txt");
    assert_eq!(report["files"][0]["identical"], false);
    Ok(())
}

#[cfg(feature = "debug")]
#[cfg(unix)]
#[test]
fn debug_compare_follows_file_links() -> TestResult {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("debug-compare-links")?;
    let (a, b) = (scratch.path().join("a"), scratch.path().join("b"));
    std::fs::create_dir_all(&a)?;
    std::fs::create_dir_all(&b)?;
    let (target_a, target_b) = (scratch.path().join("target-a"), scratch.path().join("target-b"));
    std::fs::write(&target_a, b"a")?;
    std::fs::write(&target_b, b"b")?;
    symlink(&target_a, a.join("linked.txt"))?;
    symlink(&target_b, b.join("linked.txt"))?;
    let output = scratch.run(&["debug", "compare", &a.to_string_lossy(), &b.to_string_lossy(), "--json"])?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["files"].as_array().map(Vec::len), Some(1));
    assert_eq!(report["files"][0]["path"], "linked.txt");
    assert_eq!(report["files"][0]["identical"], false);
    Ok(())
}

#[cfg(feature = "debug")]
#[cfg(unix)]
#[test]
fn debug_compare_refuses_directory_links_and_cycles() -> TestResult {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("debug-compare-directory-links")?;
    let (a, b, target) = (scratch.path().join("a"), scratch.path().join("b"), scratch.path().join("target"));
    for folder in [&a, &b, &target] {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(target.join("content.txt"), b"content")?;
    for (name, destination) in [("linked", &target), ("cycle", &a)] {
        let link = a.join(name);
        symlink(destination, &link)?;
        let output = scratch.run(&["debug", "compare", &a.to_string_lossy(), &b.to_string_lossy(), "--json"])?;
        assert!(!output.status.success(), "{name}");
        assert!(stderr(&output).contains("directory symlinks cannot be compared"), "{name}: {}", stderr(&output));
        assert!(output.stdout.is_empty(), "{name}: {}", stdout(&output));
        std::fs::remove_file(link)?;
    }
    Ok(())
}

/// A word that is no command and no file is a mistyped command: clap's usage error (status 2) with its suggestion. It
/// must not reach the opening of paths, which may show a message box that a developer's desktop or a Windows runner
/// would wait on.
#[test]
fn a_mistyped_command_is_a_usage_error_that_names_the_similar_one() -> TestResult {
    let scratch = Scratch::new("mistyped-command")?;
    let output = scratch.run(&["improt", "--game", "x"])?;
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("unrecognized subcommand 'improt'"), "{}", stderr(&output));
    assert!(stderr(&output).contains("similar subcommand exists: 'import'"), "{}", stderr(&output));
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
    Ok(())
}
