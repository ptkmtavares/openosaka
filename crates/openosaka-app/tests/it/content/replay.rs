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

fn assert_agrees(report: &Value) {
    assert_eq!(report["replayed_to"], 2400, "{report}");
    assert_eq!(report["checkpoints"]["compared"], 4, "{report}");
    assert_eq!(report["checkpoints"]["matched"], 4, "{report}");
    assert!(report["checkpoints"]["first_divergence"].is_null(), "{report}");
    assert_eq!(report["build_match"], true, "{report}");
    assert_eq!(report["content_match"], true, "{report}");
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
    assert_eq!(started["replay"]["build_match"], true, "{results}");
    assert_eq!(started["replay"]["header"]["seed"], 7, "{results}");
    assert_eq!(lines[1]["result"]["state"]["updates"], 2405, "{results}");
}
