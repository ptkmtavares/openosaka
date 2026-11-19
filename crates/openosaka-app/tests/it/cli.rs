//! The command line of the installed binary, in an isolated environment: `config` edits the settings file and `doctor`
//! reports on it. No imported game content is needed.
use std::{error::Error, path::Path, process::Output};

use serde_json::Value;

use crate::support::{Scratch, stderr, stdout};

type TestResult = Result<(), Box<dyn Error>>;

/// The most allocations the first blend of a run may make: it gives the presenter its own copy of the frame (22 measured).
/// A blend that allocated per draw would make more than this every time.
#[cfg(feature = "debug")]
const FIRST_BLEND_ALLOCS: u64 = 40;

/// Allocations above the largest median measured that the render guards allow. Our choice: wgpu's own bookkeeping makes a
/// few more or fewer calls per backend and per wgpu release (49 on Vulkan against 57 on GL for the same frame), so the
/// margin has to clear that spread, and a draw of ours that allocated would add one per draw (about fifty in a room
/// frame), so it must stay far below that.
#[cfg(feature = "debug")]
#[cfg(feature = "window")]
const RENDER_ALLOCS_MARGIN: u64 = 10;

/// The most allocations the median frame of `debug bench --render` may make: all of them are wgpu's own (encoder, pass
/// and tracker bookkeeping, the staging belt's copies and re-map, the submit); 49 measured on Vulkan, 57 on GL through a
/// software rasterizer (the larger one, so the guard holds on either), plus [`RENDER_ALLOCS_MARGIN`].
#[cfg(feature = "debug")]
#[cfg(feature = "window")]
const RENDER_ALLOCS: u64 = 57 + RENDER_ALLOCS_MARGIN;

/// [`RENDER_ALLOCS`] with the menu panel drawn over the room: 76 measured on Vulkan, 85 on GL, plus the margin.
#[cfg(feature = "debug")]
#[cfg(feature = "window")]
const RENDER_MENU_ALLOCS: u64 = 85 + RENDER_ALLOCS_MARGIN;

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
fn config_set_get_show_and_reset_round_trip() -> TestResult {
    let scratch = Scratch::new("round-trip")?;
    let set = scratch.run(&["config", "set", "display.backend", "vulkan"])?;
    assert!(set.status.success(), "{}", stderr(&set));
    assert!(stdout(&set).contains("display.backend = \"vulkan\" written to"), "{}", stdout(&set));
    assert!(std::fs::read_to_string(scratch.settings())?.contains("backend = \"vulkan\""));

    let get = scratch.run(&["config", "get", "display.backend"])?;
    assert_eq!(stdout(&get).trim(), "\"vulkan\"");
    let unset = scratch.run(&["config", "get", "game.seed"])?;
    assert_eq!(stdout(&unset).trim(), "unset");

    let show = scratch.run(&["config", "show", "--json"])?;
    let entry = shown(&show, "display.backend")?;
    assert_eq!((entry["source"].as_str(), entry["value"].as_str()), (Some("file"), Some("vulkan")));
    assert_eq!(entry["default"].as_str(), Some("auto"));
    let untouched = shown(&show, "display.vsync")?;
    assert_eq!(untouched["source"].as_str(), Some("default"));

    let human = scratch.run(&["config", "show"])?;
    assert!(stdout(&human).contains("backend = \"vulkan\"   (file)"), "{}", stdout(&human));
    assert!(!stdout(&human).contains("vsync"), "{}", stdout(&human));

    let reset = scratch.run(&["config", "reset", "display.backend"])?;
    assert!(reset.status.success(), "{}", stderr(&reset));
    let after = scratch.run(&["config", "show", "--json"])?;
    assert_eq!(shown(&after, "display.backend")?["source"].as_str(), Some("default"));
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
fn config_set_refuses_a_bad_value_and_an_unknown_key() -> TestResult {
    let scratch = Scratch::new("refuse")?;
    let bad = scratch.run(&["config", "set", "display.vsync", "maybe"])?;
    assert_eq!(bad.status.code(), Some(1));
    assert!(stderr(&bad).contains("`display.vsync` must be true or false"), "{}", stderr(&bad));
    let unknown = scratch.run(&["config", "set", "display.nope", "1"])?;
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        stderr(&unknown).contains("unknown key `display.nope`; keys of [display]: backend"),
        "{}",
        stderr(&unknown)
    );
    let get = scratch.run(&["config", "get", "nope"])?;
    assert_eq!(get.status.code(), Some(1));
    assert!(stderr(&get).contains("sections: paths, game, display"), "{}", stderr(&get));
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
    std::fs::write(scratch.settings(), "[display]\nvsync = \"on\"\n")?;
    let reset = scratch.run(&["config", "reset", "--all", "--yes"])?;
    assert!(reset.status.success(), "{}", stderr(&reset));
    assert!(!std::fs::read_to_string(scratch.settings())?.contains("\nvsync = "));
    assert!(scratch.run(&["config", "show"])?.status.success());
    Ok(())
}

#[test]
fn config_path_and_explain_work_without_a_file() -> TestResult {
    let scratch = Scratch::new("path-explain")?;
    let path = scratch.run(&["config", "path"])?;
    assert_eq!(Path::new(stdout(&path).trim()), scratch.settings());
    let one = scratch.run(&["config", "explain", "display.backend"])?;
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

#[test]
fn doctor_json_reports_the_content_fingerprint_and_every_check() -> TestResult {
    let scratch = Scratch::new("doctor")?;
    let content = scratch.empty_content()?;
    let output = scratch.run(&["--content", &content.to_string_lossy(), "doctor", "--json", "--no-gpu"])?;
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert!(report["build"]["features"].is_array() && report["build"]["commit"].is_string(), "{report}");
    let check =
        |name: &str| -> Option<&Value> { report["checks"].as_array()?.iter().find(|check| check["name"] == name) };
    let content_check = check("content").ok_or("no content check")?;
    assert_eq!(content_check["status"].as_str(), Some("ok"), "{report}");
    let expected = std::fs::read(content.join("base/content.toml"))?;
    let fingerprint = format!("fingerprint blake3:{}", blake3_hex(&expected));
    assert!(content_check["detail"].as_str().is_some_and(|detail| detail.contains(&fingerprint)), "{report}");
    for name in ["build", "settings", "profile", "journal"] {
        assert!(check(name).is_some(), "missing the {name} check: {report}");
    }
    assert!(check("gpu").is_none(), "--no-gpu skips the graphics check");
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
    std::fs::write(scratch.settings(), "[display]\nvsync = \"on\"\n")?;
    let output = scratch.run(&["doctor", "--no-gpu"])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("[FAIL] settings:"), "{}", stdout(&output));
    assert!(stdout(&output).contains("`display.vsync` must be true or false"), "{}", stdout(&output));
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
    let output = scratch.run(&["debug", "crash-test"])?;
    // A test build unwinds to 101; a release build (`panic = "abort"`) dies by SIGABRT after the hook ran.
    assert!(matches!(output.status.code(), Some(101) | None), "{:?}\n{}", output.status, stderr(&output));
    let text = stderr(&output);
    let (_, saved) = text.split_once("bug report saved to ").ok_or_else(|| format!("no report path in:\n{text}"))?;
    let zip = Path::new(saved.lines().next().ok_or("empty report path")?);
    let names = zip_names(zip)?;
    for wanted in ["header.json", "crash.json", "journal.jsonl", "doctor.json"] {
        assert!(names.iter().any(|name| name == wanted), "{wanted} is not in {names:?}");
    }
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
    let crash: Value = serde_json::from_reader(archive.by_name("crash.json")?)?;
    assert_eq!(crash["message"].as_str(), Some("crash-test: deliberate panic"));

    // The crashed session is listed, and `report` packages it again to the asked file.
    let list = scratch.run(&["report", "--list"])?;
    assert!(stdout(&list).contains("crash-test  seed 0  update 0  marks 0  crashed"), "{}", stdout(&list));
    let again = scratch.path().join("again.zip");
    let report = scratch.run(&["report", "--session", "latest", "--out", &again.to_string_lossy()])?;
    assert!(report.status.success(), "{}", stderr(&report));
    assert!(zip_names(&again)?.iter().any(|name| name == "crash.json"));
    assert!(stdout(&report).contains("attach it to the bug report"), "{}", stdout(&report));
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

#[cfg(all(feature = "debug", feature = "window"))]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_run_plays_a_scenario_and_saves_a_frame() -> TestResult {
    let content = openosaka_testkit::content();
    let scratch = Scratch::new("debug-run")?;
    let scenario = scratch.path().join("s.jsonl");
    std::fs::write(
        &scenario,
        "{\"tool\":\"world_start\",\"args\":{\"seed\":7}}\n\
         {\"tool\":\"world_step\",\"args\":{\"passes\":600}}\n\
         {\"tool\":\"frame_capture\",\"save\":\"u600.png\"}\n",
    )?;
    let out = scratch.path().join("out");
    let output = scratch.run(&[
        "--content",
        &content.to_string_lossy(),
        "debug",
        "run",
        &scenario.to_string_lossy(),
        "--out",
        &out.to_string_lossy(),
    ])?;
    assert!(output.status.success(), "{}", stderr(&output));
    let results = std::fs::read_to_string(out.join("results.jsonl"))?;
    let lines: Vec<Value> = results.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|line| line["ok"] == true), "{results}");
    assert_eq!(lines[2]["result"]["image"].as_str(), Some("u600.png"), "{results}");
    assert_eq!(lines[1]["result"]["state"]["updates"].as_u64(), Some(600), "{results}");
    let png = std::fs::read(out.join("u600.png"))?;
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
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

/// Whether a source of a power report has a figure or says why it has none (never fails, never omitted).
#[cfg(feature = "debug")]
fn answered(source: &Value) -> bool {
    ["watts", "cpu_percent"].iter().any(|figure| source[figure].is_number())
        || ["unavailable", "not_applicable"].iter().any(|reason| source[reason].is_string())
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

#[cfg(feature = "debug")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_power_adds_the_whole_run_measurements_and_the_renderers_adapter() -> TestResult {
    let content = openosaka_testkit::content();
    let content = content.to_string_lossy();
    let scratch = Scratch::new("debug-bench-power")?;
    let bench = |extra: &[&str]| -> Result<Value, Box<dyn Error>> {
        let mut args = vec![
            "--content",
            &content,
            "debug",
            "bench",
            "--updates",
            "40",
            "--warmup",
            "20",
            "--repeat",
            "1",
            "--json",
        ];
        args.extend_from_slice(extra);
        let output = scratch.run(&args)?;
        assert!(output.status.success(), "{}", stderr(&output));
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let plain = bench(&[])?;
    assert!(plain["power"].is_null(), "{plain}");
    let measured = bench(&["--power"])?;
    for source in ["package", "gpu", "process"] {
        assert!(answered(&measured["power"][source]), "{source}: {measured}");
    }
    assert!(measured["step_allocs"].is_null(), "the sampler allocates, so --power turns the counting off: {measured}");
    assert!(measured["power"]["adapter"].is_null(), "no renderer, no adapter: {measured}");
    #[cfg(feature = "window")]
    {
        let drawn = bench(&["--power", "--render"])?;
        assert!(drawn["power"]["adapter"]["name"].is_string(), "{drawn}");
        assert!(drawn["power"]["adapter"]["kind"].is_string(), "{drawn}");
    }
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_memory_reports_each_phase_of_loading_and_what_the_scene_holds() -> TestResult {
    let content = openosaka_testkit::content();
    let content = content.to_string_lossy();
    let scratch = Scratch::new("debug-bench-memory")?;
    let bench = |extra: &[&str]| -> Result<Value, Box<dyn Error>> {
        let mut args = vec![
            "--content",
            &content,
            "debug",
            "bench",
            "--updates",
            "20",
            "--warmup",
            "20",
            "--repeat",
            "1",
            "--json",
        ];
        args.extend_from_slice(extra);
        let output = scratch.run(&args)?;
        assert!(output.status.success(), "{}", stderr(&output));
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let plain = bench(&[])?;
    assert!(plain["memory"].is_null() && plain["scene_memory"].is_null(), "{plain}");
    let measured = bench(&["--memory"])?;
    let phases: Vec<&str> =
        measured["memory"].as_array().ok_or("no phases")?.iter().filter_map(|row| row["phase"].as_str()).collect();
    assert_eq!(phases, ["process start", "content index opened", "world built", "warmed up"], "{measured}");
    let heap = |phase: usize| measured["memory"][phase]["heap_bytes"].as_i64().unwrap_or(i64::MIN);
    assert!(heap(2) > heap(1), "building the world adds heap: {measured}");
    let scene = &measured["scene_memory"];
    assert!(scene["textures"].as_u64() > Some(0) && scene["encoded_ktx2_bytes"].as_u64() > Some(0), "{scene}");
    assert_eq!(scene["held_ktx2_bytes"], 0, "the encoded textures stay on disk: {scene}");
    assert!(scene["rgba8_chain_bytes"].as_u64() > scene["rgba8_level0_bytes"].as_u64(), "{scene}");
    #[cfg(feature = "window")]
    {
        let drawn = bench(&["--memory", "--render"])?;
        let phases: Vec<&str> =
            drawn["memory"].as_array().ok_or("no phases")?.iter().filter_map(|row| row["phase"].as_str()).collect();
        assert_eq!(
            &phases[4..],
            ["gpu context created", "scene uploaded", "gpu context released", "gpu context rebuilt"],
            "{drawn}"
        );
        assert!(drawn["release_cycles"].is_null(), "one drop and rebuild is the table's own rows: {drawn}");
        let cycled = bench(&["--memory", "--render", "--release-cycles", "4"])?;
        let cycles = cycled["release_cycles"]["cycles"].as_array().ok_or("no cycles")?;
        assert_eq!(cycles.len(), 4, "{cycled}");
        assert!(
            cycles
                .iter()
                .all(|cycle| cycle["rebuilt_rss_kib"].as_u64() > Some(0)
                    && cycle["rebuild_seconds"].as_f64() > Some(0.0)),
            "{cycled}"
        );
        assert!(
            cycled["release_cycles"]["rss_growth_kib_per_cycle"].is_number(),
            "three cycles from the second on give a slope: {cycled}"
        );
        let alone = scratch.run(&["--content", &content, "debug", "bench", "--release-cycles", "3"])?;
        assert!(!alone.status.success(), "--release-cycles needs --memory and --render");
    }
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_reports_the_allocations_of_each_update_and_frame() -> TestResult {
    let content = openosaka_testkit::content();
    let content = content.to_string_lossy();
    let scratch = Scratch::new("debug-bench")?;
    let bench = |extra: &[&str]| -> Result<Value, Box<dyn Error>> {
        let mut args =
            vec!["--content", &content, "debug", "bench", "--updates", "40", "--warmup", "20", "--repeat", "1"];
        args.push("--json");
        args.extend_from_slice(extra);
        let output = scratch.run(&args)?;
        assert!(output.status.success(), "{}", stderr(&output));
        Ok(serde_json::from_slice(&output.stdout)?)
    };

    let counted = bench(&["--frame"])?;
    for (key, timed) in [("step_allocs", 40), ("frame_allocs", 40)] {
        let allocs = &counted[key];
        assert_eq!(allocs["timed"], timed, "{key}: {counted}");
        for figure in ["count", "bytes"] {
            let order: Vec<f64> =
                ["min", "median", "p99", "max"].iter().filter_map(|stat| allocs[figure][stat].as_f64()).collect();
            assert!(order.len() == 4 && order.windows(2).all(|pair| pair[0] <= pair[1]), "{key}.{figure}: {allocs}");
        }
    }
    // Every buffer a step and a frame fill is reserved when the world is built, so not even the first ones allocate.
    for key in ["step_allocs", "frame_allocs"] {
        for figure in ["count", "bytes"] {
            assert_eq!(counted[key][figure]["max"], 0, "{key}.{figure}: {counted}");
        }
    }

    let without_frames = bench(&[])?;
    assert_eq!(without_frames["step_allocs"]["timed"], 40);
    assert!(without_frames["frame_allocs"].is_null() && without_frames["frame_us"].is_null(), "{without_frames}");

    let uncounted = bench(&["--frame", "--no-allocations"])?;
    assert!(uncounted["step_allocs"].is_null() && uncounted["frame_allocs"].is_null(), "{uncounted}");
    assert_eq!(uncounted["step_us"]["count"], 40, "the timings are still taken: {uncounted}");

    // `--blend` implies `--frame` and times the presenter's blend once per frame.
    let blended = bench(&["--blend"])?;
    for key in ["blend_us", "frame_us"] {
        assert_eq!(blended[key]["count"], 40, "{key}: {blended}");
    }
    assert_eq!(blended["blend_allocs"]["timed"], 40, "{blended}");
    assert!(counted["blend_us"].is_null() && counted["blend_allocs"].is_null(), "{counted}");
    // The first blend gives the presenter its own copy of the frame (about twenty allocations, once); the counter is live
    // for it, and every later blend allocates nothing.
    let blend = &blended["blend_allocs"]["count"];
    assert!(blend["max"].as_u64().is_some_and(|max| (1..=FIRST_BLEND_ALLOCS).contains(&max)), "{blended}");
    assert_eq!(blend["median"], 0, "{blended}");
    for key in ["step_allocs", "frame_allocs"] {
        assert_eq!(blended[key]["count"]["max"], 0, "{key}: {blended}");
    }
    Ok(())
}

#[cfg(feature = "debug")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn debug_bench_times_the_frames_drawn_with_an_overlay_open() -> TestResult {
    let content = openosaka_testkit::content();
    let content = content.to_string_lossy();
    let scratch = Scratch::new("debug-bench-overlay")?;
    let bench = |extra: &[&str]| -> std::io::Result<Output> {
        let mut args = vec![
            "--content",
            &content,
            "debug",
            "bench",
            "--updates",
            "40",
            "--warmup",
            "20",
            "--repeat",
            "1",
            "--json",
        ];
        args.extend_from_slice(extra);
        scratch.run(&args)
    };
    // Every overlay, and each shop offer, runs its steps and frames with no allocation at all.
    let offers = ["bodyBlade", "nekoMimi", "clothBlue", "kotatsu", "ending"];
    let runs = [&["--overlay", "shop"][..], &["--overlay", "ending"], &["--overlay", "menu"]]
        .into_iter()
        .map(<[&str]>::to_vec)
        .chain(offers.iter().map(|&offer| vec!["--overlay", "shop", "--offer", offer]));
    for extra in runs {
        let overlay = extra[1];
        let output = bench(&extra)?;
        assert!(output.status.success(), "{extra:?}: {}", stderr(&output));
        let report: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(report["overlay"]["kind"], overlay, "{report}");
        // `--overlay` implies `--frame`, and each of the 40 updates is followed by a frame with the overlay up.
        assert_eq!(report["frame_allocs"]["timed"], 40, "{extra:?}: {report}");
        assert_eq!(report["frame_us"]["count"], 40, "{extra:?}: {report}");
        for key in ["step_allocs", "frame_allocs"] {
            for figure in ["count", "bytes"] {
                assert_eq!(report[key][figure]["max"], 0, "{extra:?} {key}.{figure}: {report}");
            }
        }
    }
    let candidate = bench(&["--overlay", "shop", "--offer", "kotatsu"])?;
    assert!(candidate.status.success(), "{}", stderr(&candidate));
    let report: Value = serde_json::from_slice(&candidate.stdout)?;
    assert_eq!(report["overlay"]["offer"], "kotatsu", "{report}");

    let unknown = bench(&["--overlay", "shop", "--offer", "nope"])?;
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("nope"), "{}", stderr(&unknown));
    let stray = bench(&["--overlay", "menu", "--offer", "kotatsu"])?;
    assert!(!stray.status.success());
    assert!(stderr(&stray).contains("--offer needs --overlay shop"), "{}", stderr(&stray));
    Ok(())
}

/// `--render` draws each frame (the presenter's blend, with the menu panel over it) on an offscreen renderer and times
/// the draw call alone, after the first draw has built the GPU copy of the scene.
#[cfg(feature = "debug")]
#[cfg(feature = "window")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a GPU adapter (a software one will do)"]
fn debug_bench_draws_each_frame_on_the_offscreen_renderer() -> TestResult {
    let content = openosaka_testkit::content();
    let content = content.to_string_lossy();
    let scratch = Scratch::new("debug-bench-render")?;
    for (extra, ceiling) in
        [(&["--render"][..], RENDER_ALLOCS), (&["--render", "--overlay", "menu"][..], RENDER_MENU_ALLOCS)]
    {
        let mut args = vec![
            "--content",
            &content,
            "debug",
            "bench",
            "--updates",
            "20",
            "--warmup",
            "20",
            "--repeat",
            "1",
            "--json",
        ];
        args.extend_from_slice(extra);
        let output = scratch.run(&args)?;
        assert!(output.status.success(), "{extra:?}: {}", stderr(&output));
        let report: Value = serde_json::from_slice(&output.stdout)?;
        // `--render` implies `--blend` and `--frame`, and every frame is drawn once.
        for key in ["render_us", "render_allocs", "blend_us", "frame_us"] {
            assert_eq!(
                report[key]["count"].as_u64().or(report[key]["timed"].as_u64()),
                Some(20),
                "{extra:?} {key}: {report}"
            );
        }
        // Nothing of ours allocates around the draw, and the draw makes what wgpu makes and no more: a draw of ours that
        // allocated would add one per draw to the median.
        for key in ["step_allocs", "frame_allocs"] {
            assert_eq!(report[key]["count"]["max"], 0, "{extra:?} {key}: {report}");
        }
        let median = report["render_allocs"]["count"]["median"].as_u64();
        assert!(median.is_some_and(|median| (1..=ceiling).contains(&median)), "{extra:?} render median: {report}");
    }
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

/// Lowercase hex BLAKE3 digest.
fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
