//! What an author sees of a mod from the debug session: its scripts on demand, why a record was or was not picked,
//! which mods apply and what the rules read.
use std::path::Path;

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{
    Command, CommandError, EventKind, FactValue, PickReport, Session, SessionConfig, Timing, Verdict,
};

use super::rules_mod;

/// The content with one installed mod whose rule file is `rules`.
fn with_mod(scratch: &Path, id: &str, rules: &str) -> ContentStore {
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = rules_mod(&scratch.join("build"), id, "debugging", rules);
    modpack::add(&content, &mods, &source).expect("install the mod");
    ContentStore::open_with_mods(&content, &mods).expect("open the content with the mod")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_left_out_of_the_world_is_named_with_why() {
    let scratch = openosaka_testkit::Scratch::new("mods-left-out");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let broken = r#"data:extend { { type = "choice_record", name = "typo:idle", stage = "no_such_stage", key = "", weight = 1 } }"#;
    for (id, rules) in [("steady", "-- nothing"), ("typo", "-- nothing")] {
        let source = rules_mod(&scratch.join("build"), id, "debugging", rules);
        modpack::add(&content, &mods, &source).expect("install the mod");
    }
    // The installed copy changes after its build, so the built layer is out of date.
    std::fs::write(mods.join("typo/rules/debugging.luau"), broken).expect("edit the installed copy");
    let store = ContentStore::open_with_mods(&content, &mods).expect("open the content");
    Session::with(&store, &SessionConfig::new(7), |session| {
        let report = session.mods();
        assert_eq!(report.applied.iter().map(|info| info.id.as_str()).collect::<Vec<_>>(), ["steady"]);
        assert!(
            report.ignored.iter().any(|line| line.contains("`typo`") && line.contains("mod build typo")),
            "{:?}",
            report.ignored
        );
        Ok(())
    })
    .expect("session");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_state_shows_her_face_script_place_and_what_the_rules_read() {
    let scratch = openosaka_testkit::Scratch::new("debug-state");
    let store = with_mod(
        scratch.as_ref(),
        "wink",
        r#"data:extend {
  { type = "script", name = "wink:wink", run = function(a) a.emit("face", 0, 4, 60000); a.emit("stand", "infinit") end },
}"#,
    );
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        session
            .command(Command::ForceScript { script: "wink:wink".into(), timing: Timing::Now })
            .expect("the script runs");
        session.step(5)?;
        assert_eq!(session.state().face.map(|face| face.slot), Some(4));
        assert_eq!(session.state().script.as_deref(), Some("wink:wink"));
        let facts = session.rule_facts();
        assert!(facts.values.contains(&("hour", FactValue::Number(18.0))), "{facts:?}");
        assert!(facts.repetition.iter().any(|(key, value)| key == "wink:wink" && *value == 0.0), "{facts:?}");

        let place = Command::PlaceActor { position: Some([120.0, 90.0]), heading: Some(1.0) };
        session.command(place).expect("place her");
        // The interrupted action is retired over the next updates and writes her place no more.
        session.step(5)?;
        let state = session.state();
        assert_eq!([state.position[0], state.position[2], state.heading], [120.0, 90.0, 1.0]);
        Ok(())
    })
    .expect("session");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_trace_names_the_mods_it_ran_with() {
    let scratch = openosaka_testkit::Scratch::new("trace-mods");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = rules_mod(&scratch.join("build"), "quiet", "debugging", "-- nothing");
    modpack::add(&content, &mods, &source).expect("install the mod");
    let settings = scratch.join("settings.toml");
    std::fs::write(&settings, format!("[paths]\nmods = {mods:?}\n")).expect("settings");
    let first_line = |settings_text: Option<&str>| {
        if let Some(text) = settings_text {
            std::fs::write(&settings, text).expect("settings");
        }
        let out = scratch.join("trace.jsonl");
        let status = std::process::Command::new(env!("CARGO_BIN_EXE_openosaka"))
            .args(["debug", "trace", "--seed", "7", "--updates", "1", "--config"])
            .arg(&settings)
            .arg("--content")
            .arg(&content)
            .arg("--out")
            .arg(&out)
            .status()
            .expect("run debug trace");
        assert!(status.success(), "{status}");
        let text = std::fs::read_to_string(&out).expect("the trace");
        serde_json::from_str::<serde_json::Value>(text.lines().next().expect("a line")).expect("JSON")
    };
    assert_eq!(first_line(None)["mods"]["applied"][0]["id"], "quiet");
    // A run without mods writes what it wrote before mods were named, so traces still compare byte for byte.
    let without = format!("[paths]\nmods = {:?}\n", scratch.join("none"));
    assert!(first_line(Some(&without)).get("mods").is_none());
}

/// The verdict and the mods of the record `name` in the reports of `choice`.
fn record(picks: &[PickReport], choice: &str, name: &str) -> (Verdict, Vec<String>) {
    let record = picks
        .iter()
        .filter(|pick| pick.choice == choice)
        .flat_map(|pick| &pick.stages)
        .flat_map(|stage| &stage.records)
        .find(|record| record.declaration.name == name)
        .unwrap_or_else(|| panic!("no record {name} in {choice}"));
    (record.verdict, record.declaration.mods.clone())
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_pick_is_explained_record_by_record_without_touching_the_game() {
    let scratch = openosaka_testkit::Scratch::new("explain-pick");
    let store = with_mod(
        scratch.as_ref(),
        "late-riser",
        r#"data:extend {
  { type = "script", name = "late-riser:nap", run = function(a) a.emit("sleep", "600t") end },
  { type = "choice_record", name = "late-riser:never", stage = "supplier_awake_main", key = "late-riser:nap", weight = 10,
    when = function(f) return f.hour >= 1700 end },
  { type = "choice_record", name = "late-riser:often", stage = "supplier_awake_main", key = "late-riser:nap", weight = 30000 },
}"#,
    );
    Session::with(&store, &SessionConfig::new(7), |session| {
        let rng = session.state().rng;
        let explained = session.explain_choices().expect("the rules explain");
        assert_eq!(session.state().rng, rng, "explaining draws from a copy of the generator");
        let mods = vec!["late-riser".to_owned()];
        assert_eq!(record(&explained, "supplier_awake", "late-riser:never"), (Verdict::WhenFalse, mods.clone()));
        assert_eq!(
            record(&explained, "supplier_awake", "late-riser:often"),
            (Verdict::Candidate { weight: 30_000 }, mods.clone())
        );

        // The picks really made are reported while they are logged, the game unchanged by the log.
        session.command(Command::LogPicks(true)).expect("log");
        let mut picks = Vec::new();
        for _ in 0..40 {
            session.step(100)?;
            picks.append(&mut session.drain_picks());
            if picks.iter().any(|pick| pick.choice == "supplier_awake") {
                break;
            }
        }
        assert_eq!(record(&picks, "supplier_awake", "late-riser:never"), (Verdict::WhenFalse, mods));
        Ok(())
    })
    .expect("session");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mods_script_runs_on_demand_with_its_effect() {
    let scratch = openosaka_testkit::Scratch::new("force-script");
    let store = with_mod(
        scratch.as_ref(),
        "stage-hand",
        r#"data:extend {
  { type = "script", name = "stage-hand:nap", effect = "sleep", run = function(a) a.emit("sleep", "600t") end },
}"#,
    );
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        let force = |script: &str| Command::ForceScript { script: script.into(), timing: Timing::Now };
        session.command(force("stage-hand:nap")).expect("the mod's script runs");
        session.step(3)?;
        let state = session.state();
        assert_eq!(state.action.as_deref(), Some("sleep"));
        assert!(state.sleeping, "the script's effect applies");
        let unknown = session.command(force("stage-hand:snore"));
        assert!(
            matches!(&unknown, Err(CommandError::UnknownScript { valid, .. }) if valid.iter().any(|key| key == "stage-hand:nap")),
            "{unknown:?}"
        );
        Ok(())
    })
    .expect("session");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_behavior_starter_plays_and_sounds_as_written() {
    let scratch = openosaka_testkit::Scratch::new("mod-behavior-starter");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = scratch.join("source");
    modpack::init_behavior(&content, &mods, "napper", &source).expect("create the behaviour starter");
    modpack::add(&content, &mods, &source).expect("the starter installs as written");
    let store = ContentStore::open_with_mods(&content, &mods).expect("content with the starter");
    let sounded = Session::with(&store, &SessionConfig::new(1), |session| {
        let script = Command::ForceScript { script: "napper:doze".into(), timing: Timing::Now };
        session.command(script).expect("the starter's script runs");
        session.step(240)?;
        Ok(session
            .drain_events()
            .any(|event| matches!(&event.kind, EventKind::ModSound { binding, .. } if *binding == "napper:blip")))
    })
    .expect("a world with the starter");
    assert!(sounded, "the marker on her clip plays the blip");
}
