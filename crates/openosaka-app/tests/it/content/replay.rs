//! `openosaka debug replay` on the imported content: a recorded play session rebuilt from its journal agrees with the
//! recording at every checkpoint.
#![cfg(feature = "debug")]
use std::{
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use crate::support::{self, stderr};

/// The isolated environment, with the directories a recorded session lands in.
struct Scratch(support::Scratch);

impl Scratch {
    fn new(name: &str) -> Self {
        let scratch = support::Scratch::new(name).unwrap();
        std::fs::create_dir_all(scratch.join("config/openosaka")).unwrap();
        std::fs::create_dir_all(scratch.join("state")).unwrap();
        Self(scratch)
    }

    /// `openosaka` with the isolated environment, against the imported content.
    fn app(&self) -> Command {
        let mut command = self.0.command();
        command.arg("--content").arg(openosaka_testkit::content());
        command
    }

    /// The only session folder the scratch state directory holds.
    fn only_session(&self) -> PathBuf {
        let sessions = self.0.join("state/openosaka/sessions");
        let dirs: Vec<PathBuf> = std::fs::read_dir(&sessions)
            .unwrap_or_else(|error| panic!("{}: {error}", sessions.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(dirs.len(), 1, "expected one session under {}: {dirs:?}", sessions.display());
        dirs.into_iter().next().unwrap()
    }
}

/// Records a 2400-update headless run with a click at update 1200 into the scratch state directory.
fn record(scratch: &Scratch) {
    let output = scratch
        .app()
        .args(["play", "--persistence", "off", "--headless", "2400", "--seed", "7", "--click", "1200", "400", "300"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Runs `debug replay` on `bundle` and returns its `--json` report.
fn replay(scratch: &Scratch, bundle: &Path, out: &Path) -> Value {
    let output =
        scratch.app().args(["debug", "replay"]).arg(bundle).arg("--json").arg("--out").arg(out).output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!("replay --json is not JSON ({error}): {}", String::from_utf8_lossy(&output.stdout))
    })
}

fn current_build_can_be_confirmed() -> bool {
    let build = openosaka_runtime::build_info(&[]);
    build.commit != "unknown" && build.dirty == Some(false)
}

fn assert_agrees(report: &Value) {
    assert_eq!(report["replayed_to"], 2400, "{report}");
    assert_eq!(report["checkpoints"]["compared"], 4, "{report}");
    assert_eq!(report["checkpoints"]["matched"], 4, "{report}");
    assert!(report["checkpoints"]["first_divergence"].is_null(), "{report}");
    assert_eq!(report["build_match"], current_build_can_be_confirmed(), "{report}");
    assert_eq!(report["content_match"], true, "{report}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn replay_warns_for_original_pacing_with_toml_string_quotes() {
    use openosaka_runtime::journal::{Header, Journal};

    let scratch = Scratch::new("pacing-quotes");
    for (index, (literal, expected)) in
        [("\"original\"", true), ("'original'", true), ("\"modern\"", false)].into_iter().enumerate()
    {
        let mut header =
            Header::new("headless", openosaka_runtime::build_info(&[]), &openosaka_config::Settings::default());
        header.settings.insert("game.pacing".into(), literal.into());
        let dir = scratch.0.join(format!("session-{index}"));
        drop(Journal::create(&dir, &header, None).unwrap());
        let output = scratch
            .app()
            .args(["debug", "replay"])
            .arg(&dir)
            .arg("--json")
            .arg("--out")
            .arg(scratch.0.join(format!("out-{index}")))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(stderr(&output).matches("recording ran with game.pacing").count(), usize::from(expected));
        let warns = report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().is_some_and(|text| text.contains("recording ran with game.pacing")));
        assert_eq!(warns, expected, "pacing {literal}: {report}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn replay_only_confirms_identical_clean_known_builds() {
    use openosaka_runtime::journal::{Header, Journal};

    let scratch = Scratch::new("build-match");
    let build = openosaka_runtime::build_info(&[]);
    let cases = [
        ("unknown", "unknown".to_owned(), Some(false), false),
        ("dirty", build.commit.clone(), Some(true), false),
        ("unknown-cleanliness", build.commit.clone(), None, false),
        ("different", "different-commit".to_owned(), Some(false), false),
        ("same-clean", build.commit.clone(), Some(false), current_build_can_be_confirmed()),
    ];
    for (name, commit, dirty, expected) in cases {
        let mut header = Header::new("headless", build.clone(), &openosaka_config::Settings::default());
        header.build.commit = commit;
        header.build.dirty = dirty;
        let dir = scratch.0.join(format!("session-{name}"));
        drop(Journal::create(&dir, &header, None).unwrap());
        let report = replay(&scratch, &dir, &scratch.0.join(format!("out-{name}")));
        assert_eq!(report["build_match"], expected, "{name}: {report}");
        let warned = report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().is_some_and(|text| text.contains("confirmed clean matching commit")));
        assert_eq!(warned, !expected, "{name}: {report}");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn replay_writes_trace_at_requested_intervals() {
    use openosaka_runtime::journal::{Header, Journal};

    let scratch = Scratch::new("trace-intervals");
    let header = Header::new("headless", openosaka_runtime::build_info(&[]), &openosaka_config::Settings::default());
    let dir = scratch.0.join("session");
    drop(Journal::create(&dir, &header, None).unwrap());
    let out = scratch.0.join("out");
    let output = scratch
        .app()
        .args(["debug", "replay"])
        .arg(&dir)
        .args(["--until", "5", "--trace-every", "2", "--json", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["replayed_to"], 5);
    let trace = std::fs::read_to_string(out.join("trace.jsonl")).unwrap();
    let updates: Vec<u64> =
        trace.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["u"].as_u64().unwrap()).collect();
    assert_eq!(updates, [2, 4]);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn replay_reports_a_trace_flush_failure() {
    use openosaka_runtime::journal::{Header, Journal};
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("trace-flush");
    let header = Header::new("headless", openosaka_runtime::build_info(&[]), &openosaka_config::Settings::default());
    let session = scratch.0.join("session");
    drop(Journal::create(&session, &header, None).unwrap());
    let out = scratch.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    symlink("/dev/full", out.join("trace.jsonl")).unwrap();
    let output = scratch
        .app()
        .env("LC_ALL", "C")
        .args(["debug", "replay"])
        .arg(&session)
        .args(["--until", "1", "--trace-every", "1", "--json", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("No space left on device"), "{}", stderr(&output));
    assert!(!out.join("replay.json").exists());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_recorded_session_replays_to_the_same_checkpoints() {
    let scratch = Scratch::new("folder");
    record(&scratch);
    let out = scratch.0.join("out");
    let report = replay(&scratch, &scratch.only_session(), &out);
    assert_agrees(&report);
    assert!(out.join("replay.json").is_file());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_modern_routine_replays_without_the_live_profile() {
    use openosaka_config::{Pacing, Persistence, SaveName, Settings};
    use openosaka_content::ContentStore;
    use openosaka_runtime::{
        CameraPointer, Console, WorldError, WorldSpec, build_info,
        journal::{Header, JournalSpec, START_ROUTINE_FILE},
        with_world,
    };

    let scratch = Scratch::new("routine-replay");
    let content_path = openosaka_testkit::content();
    let content = ContentStore::open(&content_path).unwrap();
    let mut settings = Settings { content: Some(content_path), resolution: Some(1), ..Settings::default() };
    // The header records the settings the replay runs with: they must say what the recorded world ran with.
    settings.game.hidden_content = false;
    let pointer = CameraPointer::default();
    let profile = scratch.0.join("profiles");
    let session = scratch.0.join("state/openosaka/sessions/routine");
    let spec = WorldSpec {
        content: &content,
        seed: None,
        world_seconds: None,
        date: None,
        pacing: Pacing::Modern,
        visual: settings.visual,
        resolution: settings.resolution,
        camera_auto: None,
        hirahira: None,
        hidden_content: settings.game.hidden_content,
        mod_options: settings.mod_options.clone(),
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        mute_when_hidden: false,
        audio_device: None,
        headless: false,
        clicks: Vec::new(),
        pointer: &pointer,
        persistence: Some(Persistence::new(profile.clone(), SaveName::default())),
        autobuy_ms: None,
        console: Console::silent(),
        journal: Some(JournalSpec {
            dir: session.clone(),
            keep: 1,
            header: Header::new("test", build_info(&[]), &settings),
        }),
    };
    with_world::<_, WorldError>(spec, |input| {
        let mut world = input.build()?;
        drop(world.initial_frame()?);
        world.pass(600, false)?;
        world.journal_end("quit", None);
        world.finish().map_err(Into::into)
    })
    .unwrap();
    assert!(session.join(START_ROUTINE_FILE).is_file());
    std::fs::remove_dir_all(profile).unwrap();

    let report = replay(&scratch, &session, &scratch.0.join("out"));
    assert_eq!(report["replayed_to"], 600, "{report}");
    assert_eq!(report["checkpoints"]["matched"], 1, "{report}");
    assert!(report["checkpoints"]["first_divergence"].is_null(), "{report}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_report_zip_replays_like_the_session_folder() {
    let scratch = Scratch::new("zip");
    record(&scratch);
    let zip = scratch.0.join("report.zip");
    let output = scratch.app().args(["report", "--session", "latest", "--out"]).arg(&zip).output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let report = replay(&scratch, &zip, &scratch.0.join("out"));
    assert_agrees(&report);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_replay_stops_at_the_update_it_is_asked_for() {
    let scratch = Scratch::new("until");
    record(&scratch);
    let output = scratch
        .app()
        .args(["debug", "replay"])
        .arg(scratch.only_session())
        .args(["--until", "1300", "--json", "--out"])
        .arg(scratch.0.join("out"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["replayed_to"], 1300, "{report}");
    assert_eq!(report["checkpoints"]["compared"], 2, "{report}");
    assert_eq!(report["checkpoints"]["matched"], 2, "{report}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_world_replay_tool_leaves_the_replayed_world_to_inspect() {
    let scratch = Scratch::new("tool");
    record(&scratch);
    let scenario = scratch.0.join("scenario.jsonl");
    let replay_line = serde_json::json!({ "tool": "world_replay", "args": { "bundle": scratch.only_session() } });
    std::fs::write(
        &scenario,
        format!("{replay_line}\n{{\"tool\":\"world_step\",\"args\":{{\"passes\":5}}}}\n{{\"tool\":\"world_state\"}}\n"),
    )
    .unwrap();
    let out = scratch.0.join("run");
    let output = scratch.app().args(["debug", "run"]).arg(&scenario).arg("--out").arg(&out).output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let results = std::fs::read_to_string(out.join("results.jsonl")).unwrap();
    let lines: Vec<Value> = results.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines.len(), 3, "{results}");
    let started = &lines[0]["result"];
    assert_eq!(started["replayed_to"], 2400, "{results}");
    assert_eq!(started["checkpoints"]["compared"], 4, "{results}");
    assert_eq!(started["checkpoints"]["matched"], 4, "{results}");
    assert!(started["checkpoints"]["first_divergence"].is_null(), "{results}");
    assert_eq!(started["replay"]["build_match"], current_build_can_be_confirmed(), "{results}");
    assert_eq!(started["replay"]["header"]["seed"], 7, "{results}");
    assert_eq!(lines[1]["result"]["state"]["updates"], 2405, "{results}");
}
