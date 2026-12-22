//! What an author sees of a mod from the debug session: its scripts on demand, why a record was or was not picked,
//! which mods apply and what the rules read.
use std::path::Path;

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, CommandError, Session, SessionConfig, Timing};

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
