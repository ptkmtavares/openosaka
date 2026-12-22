//! What an author sees of a mod from the debug session: its scripts on demand, why a record was or was not picked,
//! which mods apply and what the rules read.
use std::path::Path;

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, CommandError, PickReport, Session, SessionConfig, Timing, Verdict};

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
