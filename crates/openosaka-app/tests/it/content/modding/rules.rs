//! A mod's rule files in the real imported world: the session runs the rules the mod declares, deterministically, and
//! the stock rules come back when the mod is disabled.

use openosaka_config::{Pacing, VisualOptions};
use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Session, SessionConfig};
use openosaka_runtime::{CameraPointer, Console, WorldError, WorldSpec, headless, with_world_recovering};

/// A mod that makes `wash` the only thing the actor picks when it has nothing to do.
const ONLY_WASH: &str = r#"
for _, record in ipairs { "stand", "dance", "box", "senti", "chair", "hechyo", "hiji", "roll", "doorbell" } do
  data:remove { type = "choice_record", name = "fallback_" .. record }
end
data:modify { type = "choice_record", name = "fallback_wash", weight = 1 }
"#;

/// A record whose condition reads a gate nobody declared: it fails at the first pick, not when the rules load.
const FAILING_RECORD: &str = r#"
data:extend { { type = "choice_record", name = "broken:fallback", stage = "fallback_awake", key = "stand",
  weight = 1, when = function(f) return gates.nobody_declared_this < 1 end } }
"#;

/// A script that walks to an object the actor does not have, picked nearly every time she has nothing to do.
const FAILING_SCRIPT: &str = r#"
data:extend {
  { type = "script", name = "broken:lost", run = function(a) a.walk_to("nowhere", "both") end },
  { type = "choice_record", name = "broken:fallback_lost", stage = "fallback_awake", key = "broken:lost", weight = 30000 },
}
"#;

const PASSES: u32 = 1800;

/// What a run of `store` leaves behind: the random stream and the pose of the actor.
fn run(store: &ContentStore) -> (u32, u64) {
    Session::with(store, &SessionConfig::new(12345), |session| {
        session.step(PASSES)?;
        let state = session.state();
        Ok((state.rng, state.pose_digest))
    })
    .expect("the world runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mod_rules_change_the_session_and_leave_with_the_mod() {
    let scratch = openosaka_testkit::Scratch::new("mod-rules-session");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = super::rules_mod(&scratch, "washer", "pick", ONLY_WASH);

    let stock = run(&ContentStore::open_with_mods(&content, &mods).unwrap());
    modpack::add(&content, &mods, &source).expect("install the rules mod");
    let modded = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(modded.mods().len(), 1, "{:?}", modded.warnings());
    let first = run(&modded);
    assert_ne!(first, stock, "the mod's rules change what the actor does");
    assert_eq!(run(&modded), first, "the same seed and the same rules give the same world");

    assert!(modpack::set_enabled(&mods, "washer", false).expect("disable the mod"));
    let disabled = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(run(&disabled), stock, "without the mod the stock rules run");
}

/// A rule function that fails while the game runs is not caught at load: the step stops with the error of the rule.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_rule_that_fails_while_playing_stops_the_step_and_names_its_file() {
    let scratch = openosaka_testkit::Scratch::new("mod-rules-failing");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = super::rules_mod(&scratch, "broken", "pick", FAILING_RECORD);
    modpack::add(&content, &mods, &source).expect("the rules load; the function is only called while playing");
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    let error = Session::with(&store, &SessionConfig::new(12345), |session| session.step(PASSES))
        .expect_err("the pick calls the function");
    let message = error.to_string();
    assert!(message.contains("nobody_declared_this") && message.contains("broken/pick.luau"), "{message}");
}

/// A headless, silent world over `store`.
fn spec<'a>(store: &'a ContentStore, pointer: &'a CameraPointer) -> WorldSpec<'a> {
    WorldSpec {
        content: store,
        seed: Some(1),
        world_seconds: None,
        date: Some(openosaka_sim::Date::FIXED),
        pacing: Pacing::Modern,
        visual: VisualOptions::original(),
        resolution: Some(1),
        camera_auto: None,
        hirahira: None,
        hidden_content: false,
        mod_options: Default::default(),
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        mute_when_hidden: true,
        audio_device: None,
        headless: true,
        clicks: Vec::new(),
        pointer,
        persistence: None,
        autobuy_ms: None,
        console: Console::silent(),
        journal: None,
    }
}

/// The game starts again without the mod whose rule failed while playing, and the other mods stay.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_rule_that_fails_while_playing_is_left_out_and_the_world_starts_again() {
    let content = openosaka_testkit::content();
    for (case, failing) in [("record", FAILING_RECORD), ("script", FAILING_SCRIPT)] {
        let scratch = openosaka_testkit::Scratch::new(&format!("mod-rules-recovery-{case}"));
        let mods = scratch.join("mods");
        for (id, rules) in [("washer", ONLY_WASH), ("broken", failing)] {
            modpack::add(&content, &mods, &super::rules_mod(&scratch, id, "pick", rules)).expect("install");
        }
        let store = ContentStore::open_with_mods(&content, &mods).unwrap();
        assert_eq!(store.mods().len(), 2, "{case}: {:?}", store.warnings());

        let pointer = CameraPointer::default();
        let mut attempts = Vec::new();
        let updates = with_world_recovering::<_, WorldError>(spec(&store, &pointer), |input| {
            attempts.push(input.content.mods().iter().map(|info| info.id.clone()).collect::<Vec<_>>());
            let mut world = input.build()?;
            headless(&mut world, u64::from(PASSES))?;
            Ok(world.sim.updates())
        })
        .expect("the world runs once the failing mod is left out");
        assert_eq!(updates, u64::from(PASSES), "{case}");
        assert_eq!(attempts, [vec!["washer".to_owned(), "broken".to_owned()], vec!["washer".to_owned()]], "{case}");
    }
}
