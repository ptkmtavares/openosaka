//! Tier 1: the simulation on a synthetic content store, so CI runs gameplay behavior without imported content.
//!
//! The store (`support::synthetic`) holds one single-track clip for every animation group the action registry loads and
//! the OSAKA model is a two-transform skeleton. The clips animate nothing visible, so these tests pin what does not
//! depend on the original's data: seeded determinism, the clock, the controller's action choices, the debug setters
//! and the shop's purchase. Tests using real poses and item scene nodes are in `content/`.
use openosaka_content::ModelAsset;
use openosaka_content::mods::{ModRules, RuleFile};
use openosaka_content::native_save::{encode_native_save, parse_native_save};
use openosaka_content::save::{ProgressView, SavedCounter};
use openosaka_rules::Ruleset;
use openosaka_sim::Tables;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::layer::Layers;
use openosaka_sim::scheduler::INTERVAL_MS;
use openosaka_sim::shop::{Shop, ShopInput};
use openosaka_sim::simulation::{Simulation, Start};
use openosaka_sim::world::WorldClock;

use crate::support::synthetic::{self, Store};
use crate::support::tables;

/// Starting money of the synthetic progress: enough for any offer.
const MONEY: u32 = 50_000;
/// Viewport the shop clicks are made in.
const VIEWPORT: (u32, u32) = (640, 480);

/// A synthetic world: the content store and the model.
pub(crate) struct World<'r> {
    pub(crate) tables: Tables<'r>,
    pub(crate) store: Store,
    pub(crate) model: ModelAsset,
}

impl World<'_> {
    pub(crate) fn new() -> Self {
        Self { tables: tables(), store: synthetic::world_store(), model: synthetic::osaka_model() }
    }

    pub(crate) fn simulation(&self, seed: u32) -> Simulation<'_> {
        self.simulation_from(seed, &ProgressView { camera_words: [0; 4], balance: MONEY, items: &[], counters: &[] })
    }

    fn simulation_from(&self, seed: u32, progress: &ProgressView<'_>) -> Simulation<'_> {
        let start = Start {
            seed,
            clock: WorldClock::of(&self.tables),
            date: openosaka_sim::Date::FIXED,
            hirahira: false,
            context_flag: false,
            layers: Layers::ORIGINAL,
        };
        Simulation::new(&self.tables, &self.store, &self.model, &[], progress, start).expect("synthetic world builds")
    }
}

/// A condition is read after every update from the facts of the moment, and asking `f.draw` takes nothing from the
/// generator: the world with conditions runs exactly as the one without.
#[test]
fn decoration_conditions_follow_the_facts_without_drawing() {
    let source = r#"data:extend {
        { type = "decor_visibility", name = "seasons:hat", when = function(f) return f.active("greenCap") end },
        { type = "decor_visibility", name = "seasons:dice", when = function(f) return f.draw("dice") >= 0 end },
    }"#;
    let mods = [ModRules {
        id: "seasons".to_owned(),
        files: vec![RuleFile { name: "seasons/decor.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };

    let mut sim = world.simulation(1);
    sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert!(!sim.decor_shown("seasons:hat"));
    assert!(sim.decor_shown("seasons:dice"));
    assert!(sim.decor_shown("seasons:free"), "a decoration with no condition is shown");
    assert!(sim.grant_item("greenCap"));
    sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert!(sim.decor_shown("seasons:hat"));

    assert_eq!(run(&world, 7, 600), run(&World::new(), 7, 600), "conditions change nothing the actor does");
}

/// The limit on the streams of `f.draw` is each condition's own, so however many decorations draw, none runs out.
#[test]
fn every_decoration_condition_has_its_own_draw_streams() {
    let source = r#"
        for i = 1, 20 do
          data:extend {
            { type = "decor_visibility", name = "many:d" .. i,
              when = function(f) return f.draw("many:d" .. i) >= 0 end },
          }
        end"#;
    let mods = [ModRules {
        id: "many".to_owned(),
        files: vec![RuleFile { name: "many/decor.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };

    let mut sim = world.simulation(1);
    for _ in 0..2 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert!((1..=20).all(|i| sim.decor_shown(&format!("many:d{i}"))));
}

/// A held face is what she shows until it is released, and holding it draws nothing and changes nothing else.
#[test]
fn a_held_face_shows_until_released_and_changes_nothing_else() {
    let world = World::new();
    let (mut plain, mut held) = (world.simulation(7), world.simulation(7));
    held.hold_face(Some(4));
    for update in 0..600 {
        plain.step(INTERVAL_MS, ShopInput::default()).unwrap();
        held.step(INTERVAL_MS, ShopInput::default()).unwrap();
        assert_eq!(held.face(), Some((4, Some("face_4"))), "update {update}");
        assert_eq!(held.rng_state(), plain.rng_state(), "update {update}");
        assert_eq!(held.actor().instance, plain.actor().instance, "update {update}");
        assert_eq!(held.controller().current(), plain.controller().current(), "update {update}");
    }
    held.hold_face(None);
    assert_eq!(held.face(), plain.face());
}

/// The calendar facts are the session's date, which starts as given and can change between updates.
#[test]
fn the_rules_read_the_calendar_date_of_the_session() {
    let source = r#"data:extend {
        { type = "decor_visibility", name = "season:banner",
          when = function(f) return f.month == 3 and f.day == 14 and f.weekday == 7 end },
    }"#;
    let mods = [ModRules {
        id: "season".to_owned(),
        files: vec![RuleFile { name: "season/decor.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(1);
    let shown = |sim: &mut Simulation<'_>| {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        sim.decor_shown("season:banner")
    };
    assert!(!shown(&mut sim));
    sim.set_date("2026-03-14".parse().unwrap());
    assert!(shown(&mut sim));
    sim.set_date("2026-03-15".parse().unwrap());
    assert!(!shown(&mut sim));
}

/// A reaction waits for the queue to drain, runs once for an event, drops when its `when` is false, and stays in the
/// routine image while it waits.
#[test]
fn a_reaction_is_queued_when_the_queue_drains_and_survives_a_routine_image() {
    let source = r#"data:extend {
        { type = "script", name = "hats:proud", run = function(a) a.emit("face", 0, 4, 500); a.emit("stand", "30t") end },
        { type = "script", name = "hats:never", run = function(a) a.emit("stand", "30t") end },
        { type = "reaction", name = "hats:refused", trigger = "item-worn", item = "greenCap", script = "hats:never",
          when = function(f) return f.money == 0 end },
        { type = "reaction", name = "hats:worn", trigger = "item-worn", item = "greenCap", script = "hats:proud" },
    }"#;
    let mods = [ModRules {
        id: "hats".to_owned(),
        files: vec![RuleFile { name: "hats/react.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let step = |sim: &mut Simulation<'_>| sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    let state = |sim: &Simulation<'_>| {
        let (running, waiting) = sim.reaction_state();
        (running.map(str::to_owned), waiting.map(str::to_owned).collect::<Vec<_>>())
    };

    let mut sim = world.simulation(3);
    step(&mut sim);
    sim.wear_accessory("greenCap");
    step(&mut sim);
    assert_eq!(
        state(&sim),
        (None, vec!["hats:refused".to_owned(), "hats:worn".to_owned()]),
        "both wait until the next update"
    );
    let image = sim.routine_image().unwrap();
    let mut restored = world.simulation(3);
    restored.wear_accessory("greenCap");
    restored.restore_routine(&image).unwrap();
    assert_eq!(state(&restored), state(&sim));

    for sim in [&mut sim, &mut restored] {
        let ran = (0..2000).any(|_| {
            step(sim);
            state(sim).0.is_some()
        });
        assert!(ran, "the queue drains");
        assert_eq!(state(sim), (Some("hats:worn".to_owned()), Vec::new()), "the refused one is dropped");
        assert_eq!(sim.latest_script(), Some("hats:proud"));
    }
    assert_eq!((sim.rng_state(), sim.updates()), (restored.rng_state(), restored.updates()));
}

/// A gift or count still queued, or waiting with a reaction, when the game closes is not spent on the catch-up, which
/// neither gives nor counts: the observed session gets it, whether the catch-up resumed the routine or rebuilt it.
#[test]
fn what_she_owes_waits_for_the_observed_session() {
    let source = r#"data:extend {
        { type = "counter", name = "owed:visits", max = 9 },
        { type = "script", name = "owed:later", run = function(a) a.emit("stand", "200t"); a.count("owed:visits", 1) end },
        { type = "script", name = "owed:parcel", run = function(a) a.give("milk"); a.emit("stand", "2t") end },
        { type = "reaction", name = "owed:thanks", trigger = "item-worn", item = "greenCap", script = "owed:parcel" },
    }"#;
    let mods = [ModRules {
        id: "owed".to_owned(),
        files: vec![RuleFile { name: "owed/gift.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let given = |sim: &Simulation<'_>| (sim.items().active("milk"), sim.counters().value("owed:visits", sim.date()));

    let mut live = world.simulation(3);
    assert!(live.run_script("owed:later", true).unwrap());
    live.step(INTERVAL_MS, ShopInput::default()).unwrap();
    live.wear_accessory("greenCap");
    live.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert_eq!(given(&live), (false, Some(0)), "the game closes before either");
    let (image, owed) = (live.routine_image().unwrap(), live.owed_image().unwrap());

    for resumed in [true, false] {
        let mut sim = world.simulation(3);
        sim.wear_accessory("greenCap");
        if resumed {
            sim.restore_routine(&image).unwrap();
        }
        drop(sim.take_owed());
        let owed = sim.read_owed(&owed).unwrap();
        for _ in 0..3000 {
            sim.step_routine(INTERVAL_MS).unwrap();
        }
        sim.begin_observed_routine(owed);
        for _ in 0..3000 {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
        assert_eq!(given(&sim), (true, Some(1)), "resumed: {resumed}");
    }
}

/// `a.wear` puts an owned accessory on with the pieces of its set and takes off the others of their buckets;
/// `a.unwear` takes the set off, and a `changeAcce` that draws one piece wears the other.
#[test]
fn a_script_wears_and_takes_off_a_set() {
    let source = r#"data:modify { type = "accessory", name = "greenCap", set = "dress:pair" }
        data:modify { type = "accessory", name = "nekoMimi", set = "dress:pair" }
        data:extend {
            { type = "script", name = "dress:on", run = function(a) a.wear("greenCap") a.emit("stand", "1t") end },
            { type = "script", name = "dress:off", run = function(a) a.unwear("nekoMimi") a.emit("stand", "1t") end },
            { type = "script", name = "dress:draw", run = function(a) a.emit("changeAcce", "select") end },
        }"#;
    let mods = [ModRules {
        id: "dress".to_owned(),
        files: vec![RuleFile { name: "dress/sets.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    let worn = |sim: &Simulation<'_>| ["greenCap", "nekoMimi", "nurseCap"].map(|key| sim.items().is_worn(key));
    let run = |sim: &mut Simulation<'_>, key: &str| {
        assert!(sim.run_script(key, true).unwrap(), "{key}");
        for _ in 0..4 {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
    };

    assert!(sim.grant_item("nekoMimi"));
    sim.wear_accessory("nurseCap");
    run(&mut sim, "dress:on");
    assert_eq!(worn(&sim), [false, false, true], "what she does not own stays off");
    assert!(sim.grant_item("greenCap"));
    run(&mut sim, "dress:on");
    assert_eq!(worn(&sim), [true, true, false]);
    run(&mut sim, "dress:off");
    assert_eq!(worn(&sim), [false, false, false]);

    let mut drawn = 0;
    for _ in 0..20 {
        run(&mut sim, "dress:draw");
        let [cap, ears, nurse] = worn(&sim);
        assert_eq!(cap, ears, "the set is worn together");
        assert!(!(cap && nurse), "one cap at a time");
        drawn += u32::from(cap);
    }
    assert!(drawn > 0, "the set is drawn");
}

/// A mod's walk goes around furniture as the game's does, and a mod's wrapper without `zero_root` does not move her.
#[test]
fn a_mods_walk_goes_around_and_its_wrapper_can_start_where_she_stands() {
    let source = r#"data:extend {
        { type = "action", name = "tako:stroll", kind = "walk", group = "osakaWalk04", rate = 1 },
        { type = "action", name = "tako:take", kind = "wrapper", group = "osakaStand01", zero_root = false,
          parent = "osakaRoot", child = "takoPick", at_set = true },
        { type = "obstacle", name = "tako:table", x = 0, z = 150, radius = 30 },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/stroll.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    sim.set_scripted_only(true);
    sim.place_actor(Some([-100.0, 150.0]), None);
    let command =
        |name: &'static str, params: &[&str]| Command { name: name.into(), params: Params::copy_of(params).unwrap() };
    assert!(sim.push_command(&command("tako:stroll", &["100", "150"])));
    let mut nearest = f32::INFINITY;
    for _ in 0..600 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        let [x, _, z, ..] = sim.actor().instance;
        nearest = nearest.min(x.hypot(z - 150.0));
    }
    assert!(nearest > 30.0, "she passes beside the circle: {nearest}");
    let [x, _, z, ..] = sim.actor().instance;
    assert!((x - 100.0).hypot(z - 150.0) < 2.0, "and arrives: {x} {z}");
    assert!(sim.push_command(&command("tako:take", &["100t"])));
    for _ in 0..20 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert_eq!(sim.actor().instance[0], x);
    assert_eq!(sim.actor().instance[2], z);
}

/// A mod's prop starts hidden, `a.show` and `a.hide` move its gate in command order, and a routine image keeps it.
#[test]
fn a_script_shows_and_hides_a_prop() {
    let source = r#"data:extend {
        { type = "prop", name = "tako:pick", model = "PICK", element = "pick_root" },
        { type = "script", name = "tako:show", run = function(a) a.show("tako:pick") a.emit("stand", "1t") end },
        { type = "script", name = "tako:hide", run = function(a) a.hide("tako:pick") a.emit("stand", "1t") end },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/pick.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let gate = |sim: &Simulation<'_>| {
        sim.actor().pose.props().find(|(prop, _, _)| prop.name() == "pick_root").unwrap().0.render_gate()
    };
    let run = |sim: &mut Simulation<'_>, key: &str| {
        assert!(sim.run_script(key, true).unwrap(), "{key}");
        for _ in 0..4 {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
    };
    let mut sim = world.simulation(3);
    assert_eq!(gate(&sim), 0.0);
    run(&mut sim, "tako:show");
    assert_eq!(gate(&sim), 1.0);
    let mut restored = world.simulation(3);
    restored.restore_routine(&sim.routine_image().unwrap()).unwrap();
    assert_eq!(gate(&restored), 1.0);
    run(&mut restored, "tako:hide");
    assert_eq!(gate(&restored), 0.0);
}

/// A cue of a marker script takes effect on the marked frame, not after what is queued behind the running action.
#[test]
fn a_marker_script_cue_takes_effect_on_its_frame() {
    let source = r#"data:extend {
        { type = "prop", name = "tako:pick", model = "PICK", element = "pick_root" },
        { type = "speech", name = "tako:yum", texture = "TAKO_YUM" },
        { type = "camera_shot", name = "tako:close", zoom = 600 },
        { type = "animation_marker", name = "tako:beat", clip = "osakaStand01", frame = 2 },
        { type = "script", name = "tako:beat", run = function(a)
          a.show("tako:pick") a.say("tako:yum", 60000) a.shot("tako:close", 60000)
        end },
        { type = "marker_script", name = "tako:beat", marker = "tako:beat", script = "tako:beat" },
        { type = "script", name = "tako:wait", run = function(a) a.emit("stand", "600t") a.emit("stand", "1t") end },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/beat.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let gate = |sim: &Simulation<'_>| {
        sim.actor().pose.props().find(|(prop, _, _)| prop.name() == "pick_root").unwrap().0.render_gate()
    };
    let mut sim = world.simulation(3);
    assert!(sim.run_script("tako:wait", true).unwrap());
    for _ in 0..20 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert!(sim.controller().queue_len() > 0, "the running action has more queued behind it");
    assert_eq!(gate(&sim), 1.0);
    assert_eq!(sim.speech(), Some("tako:yum"));
    assert!(sim.camera_shot().is_some());
}

/// `a.say` shows the speech until its time runs out, and a routine image keeps what is left of it.
#[test]
fn a_speech_balloon_lasts_its_time_and_survives_a_routine_image() {
    let source = r#"data:extend {
        { type = "speech", name = "tako:yum", texture = "TAKO_YUM" },
        { type = "script", name = "tako:talk", run = function(a) a.say("tako:yum", 500) a.emit("stand", "1t") end },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/talk.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    let run = |sim: &mut Simulation<'_>, updates: u32| {
        for _ in 0..updates {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
    };
    assert!(sim.run_script("tako:talk", true).unwrap());
    run(&mut sim, 4);
    assert_eq!(sim.speech(), Some("tako:yum"));
    let mut restored = world.simulation(3);
    restored.restore_routine(&sim.routine_image().unwrap()).unwrap();
    assert_eq!(restored.speech(), Some("tako:yum"));
    for sim in [&mut sim, &mut restored] {
        run(sim, 20);
        assert_eq!(sim.speech(), Some("tako:yum"), "some 400 ms in");
        run(sim, 12);
        assert_eq!(sim.speech(), None, "past 500 ms");
    }
}

/// `a.roomlight` (or its `a.emit` form) multiplies the room light until its time runs out, a routine image keeps what is
/// left of it, and a value out of range stops the script.
#[test]
fn a_room_light_lasts_its_time_and_refuses_values_out_of_range() {
    let source = r#"data:extend {
        { type = "script", name = "tako:dim", run = function(a) a.roomlight(0.25, 0.5, 2, 1500) a.emit("stand", "1t") end },
        { type = "script", name = "tako:emit", run = function(a) a.emit("roomlight", 0, 0, 0, 2000) a.emit("stand", "1t") end },
        { type = "script", name = "tako:bright", run = function(a) a.roomlight(4.5, 0, 0, 1000) end },
        { type = "script", name = "tako:forever", run = function(a) a.roomlight(1, 1, 1, 60001) end },
        { type = "script", name = "tako:short", run = function(a) a.emit("roomlight", 1, 1, 1) end },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/dim.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    for (key, said) in [("tako:bright", "0 to 4"), ("tako:forever", "1 to 60000 ms"), ("tako:short", "four numbers")] {
        let error = sim.run_script(key, true).unwrap_err().to_string();
        assert!(error.contains("tako/dim.luau") && error.contains(said), "{key}: {error}");
    }
    let run = |sim: &mut Simulation<'_>, updates: u32| {
        for _ in 0..updates {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
    };
    assert_eq!(sim.room_light(), None);
    assert!(sim.run_script("tako:dim", true).unwrap());
    run(&mut sim, 60);
    assert_eq!(sim.room_light(), Some([0.25, 0.5, 2.0]), "held at the middle");
    let mut restored = world.simulation(3);
    restored.restore_routine(&sim.routine_image().unwrap()).unwrap();
    assert_eq!(restored.room_light(), Some([0.25, 0.5, 2.0]));
    for sim in [&mut sim, &mut restored] {
        run(sim, 40);
        assert_eq!(sim.room_light(), None, "past 1500 ms");
    }
    assert!(sim.run_script("tako:emit", true).unwrap());
    run(&mut sim, 60);
    assert_eq!(sim.room_light(), Some([0.0; 3]));
}

/// `a.screen` (or its `a.emit` form) runs a screen effect until its time runs out, a routine image keeps what is left of
/// it, and a name or time out of range stops the script.
#[test]
fn a_screen_effect_lasts_its_time_and_refuses_what_it_does_not_know() {
    let source = r#"data:extend {
        { type = "screen_effect", name = "tako:flash", shader = "tako--flash" },
        { type = "script", name = "tako:show", run = function(a) a.screen("tako:flash", 1500) a.emit("stand", "1t") end },
        { type = "script", name = "tako:emit", run = function(a) a.emit("screen", "tako:flash", 2000) a.emit("stand", "1t") end },
        { type = "script", name = "tako:nothing", run = function(a) a.screen("tako:none", 100) end },
        { type = "script", name = "tako:forever", run = function(a) a.screen("tako:flash", 60001) end },
        { type = "script", name = "tako:short", run = function(a) a.emit("screen", "tako:flash") end },
    }"#;
    let mods = [ModRules {
        id: "tako".to_owned(),
        files: vec![RuleFile { name: "tako/show.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let mut sim = world.simulation(3);
    for (key, said) in [
        ("tako:nothing", "names no screen_effect"),
        ("tako:forever", "1 to 60000 ms"),
        ("tako:short", "a screen_effect name and milliseconds"),
    ] {
        let error = sim.run_script(key, true).unwrap_err().to_string();
        assert!(error.contains("tako/show.luau") && error.contains(said), "{key}: {error}");
    }
    let run = |sim: &mut Simulation<'_>, updates: u32| {
        for _ in 0..updates {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        }
    };
    let shown = |sim: &Simulation<'_>| sim.screen_effect().map(|effect| (effect.name.to_owned(), effect.fade));
    assert_eq!(sim.screen_effect(), None);
    assert!(sim.run_script("tako:show", true).unwrap());
    run(&mut sim, 60);
    assert_eq!(shown(&sim), Some(("tako:flash".to_owned(), 1.0)), "held at the middle");
    assert_eq!(sim.screen_effect().unwrap().shader, "tako--flash");
    assert!(sim.shader_seconds() > 0.0);
    let mut restored = world.simulation(3);
    restored.restore_routine(&sim.routine_image().unwrap()).unwrap();
    assert_eq!(shown(&restored), Some(("tako:flash".to_owned(), 1.0)));
    for sim in [&mut sim, &mut restored] {
        run(sim, 40);
        assert_eq!(sim.screen_effect(), None, "past 1500 ms");
    }
    assert!(sim.run_script("tako:emit", true).unwrap());
    run(&mut sim, 60);
    assert_eq!(shown(&sim), Some(("tako:flash".to_owned(), 1.0)));
}

/// What the world did on one update: the running action and the numbers a determinism check compares.
#[derive(Debug, Clone, PartialEq)]
struct Observation {
    action: Option<String>,
    queued: usize,
    rng: u32,
    seconds_bits: u32,
    balance: u32,
    shop_open: bool,
}

fn observe(sim: &Simulation<'_>) -> Observation {
    Observation {
        action: sim.controller().current().map(|index| sim.objects().name(index).to_owned()),
        queued: sim.controller().queue_len(),
        rng: sim.rng_state(),
        seconds_bits: sim.world_seconds().to_bits(),
        balance: sim.balance(),
        shop_open: sim.shop().open,
    }
}

fn run(world: &World, seed: u32, updates: usize) -> Vec<Observation> {
    let mut sim = world.simulation(seed);
    (0..updates)
        .map(|_| {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
            observe(&sim)
        })
        .collect()
}

#[test]
fn stepping_advances_the_update_count_and_the_game_clock() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let start = sim.world_seconds();
    for _ in 0..600 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert_eq!(sim.updates(), 600);
    assert_eq!(sim.world_seconds(), start + 1200.0, "600 updates at the default clock rate");
}

#[test]
fn the_same_seed_gives_the_same_run_and_another_seed_a_different_one() {
    let world = World::new();
    let mut first_sim = world.simulation(7);
    let mut other_sim = world.simulation(8);
    let mut first = Vec::new();
    let mut other = Vec::new();
    for _ in 0..1500 {
        first_sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        other_sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        first.push(observe(&first_sim));
        other.push(observe(&other_sim));
        if first.last().unwrap().action != other.last().unwrap().action {
            break;
        }
    }
    assert_ne!(first.last().unwrap().action, other.last().unwrap().action, "another seed chooses another action");
    assert_eq!(first, run(&world, 7, first.len()), "same seed, same observations");
}

#[test]
fn routine_snapshot_resumes_the_same_runnable_state_without_changing_progress() {
    let world = World::new();
    let mut original = world.simulation(7);
    for _ in 0..20 {
        original.step_routine(INTERVAL_MS).unwrap();
    }
    let image = original.routine_image().expect("ordinary routine can be saved");
    let mut restored = world.simulation(99);
    restored.restore_routine(&image).expect("routine can be restored");
    assert_eq!(observe(&restored), observe(&original));

    for _ in 0..20 {
        original.step_routine(INTERVAL_MS).unwrap();
        restored.step_routine(INTERVAL_MS).unwrap();
        assert_eq!(observe(&restored), observe(&original), "restored routine continues identically");
        assert_eq!(restored.balance(), MONEY, "closed-time routine does not spend or earn money");
        assert!(!restored.shop().open, "closed-time routine does not open the shop");
    }
}

#[test]
fn routine_queue_limit_is_symmetric_between_capture_and_restore() {
    let world = World::new();
    let mut sim = world.simulation(7);
    let command = Command { name: "wait".into(), params: Params::NONE };
    for _ in sim.controller().queue_len()..4096 {
        assert!(sim.push_command(&command));
    }
    let image = sim.routine_image().expect("the largest supported queue is saved");
    let mut restored = world.simulation(8);
    restored.restore_routine(&image).expect("a saved queue can be restored");
    assert_eq!(restored.controller().queue_len(), 4096);
    assert!(sim.push_command(&command));
    assert!(sim.routine_image().is_err(), "an oversized queue must not produce an unreadable checkpoint");
}

#[test]
fn routine_refuses_an_old_format_and_requires_face_state() {
    use openosaka_sim::simulation::RoutineError;

    let world = World::new();
    let mut sim = world.simulation(7);
    sim.set_scripted_only(true);
    let mut image = sim.routine_image().unwrap();
    let end = image.len();
    // The cue count is the last word when there are no active face cues.
    for cutoff in [end - 4, end - 1] {
        assert_eq!(world.simulation(9).restore_routine(&image[..cutoff]), Err(RoutineError::Invalid));
    }
    image[..8].copy_from_slice(b"OSROUT01");
    assert_eq!(world.simulation(9).restore_routine(&image), Err(RoutineError::Version));
}

#[test]
fn offline_routine_wakes_without_crediting_money() {
    let world = World::new();
    for offline in [false, true] {
        let mut sim = world.simulation(7);
        sim.set_world_seconds(11.0 * 3600.0);
        sim.set_sleeping(true);
        for _ in 0..1200 {
            if offline {
                sim.step_routine(INTERVAL_MS).unwrap();
            } else {
                sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
            }
            if !sim.brain().sleeping {
                break;
            }
        }
        assert!(!sim.brain().sleeping, "Osaka wakes naturally, offline={offline}");
        assert_eq!(sim.balance(), if offline { MONEY } else { MONEY + 5000 }, "offline={offline}");
        assert!(!sim.shop().open, "offline={offline}");
    }
}

#[test]
fn offline_routine_refuses_checkpoints_with_pending_progression() {
    let world = World::new();
    let mut shop = world.simulation(7);
    assert!(shop.force_offer("milk"));
    assert!(matches!(shop.routine_image(), Err(openosaka_sim::simulation::RoutineError::UnsafeChain)));
    assert_eq!(shop.balance(), MONEY);
    assert!(!shop.items().active("milk"));

    let mut ending = world.simulation(7);
    ending.start_ending();
    assert!(matches!(ending.routine_image(), Err(openosaka_sim::simulation::RoutineError::UnsafeChain)));
    assert!(ending.ending().is_none(), "the pending ending has not been advanced");
}

#[test]
fn granting_and_revoking_items_changes_ownership() {
    let world = World::new();
    let mut sim = world.simulation(1);

    let key = sim.items().candidates[0].key.to_owned();
    assert!(!sim.items().active(&key), "the item starts unowned");
    assert!(sim.grant_item(&key));
    assert!(sim.items().active(&key));
    assert!(sim.revoke_item(&key));
    assert!(!sim.items().active(&key));

    assert!(!sim.grant_item("no-such-item"), "an unknown item is refused");
}

/// What takes an accessory off between two updates hides its node at once: an update writes only what it changes.
#[test]
fn an_accessory_taken_off_by_a_command_is_hidden() {
    let mut world = World::new();
    let mut cap = world.model.transforms[1].clone();
    "capGreenBeret".clone_into(&mut cap.name);
    world.model.transforms.push(cap);
    let mut sim = world.simulation(1);
    let gate = |sim: &Simulation<'_>| {
        let transforms = sim.actor().pose.transforms();
        transforms.iter().find(|transform| transform.name() == "capGreenBeret").unwrap().render_gate()
    };
    type Change = fn(&mut Simulation<'_>);
    let changes: [(&str, Change); 2] =
        [("revoke", |sim| assert!(sim.revoke_item("greenCap"))), ("grant", |sim| assert!(sim.grant_item("greenCap")))];

    for (name, change) in changes {
        sim.wear_accessory("greenCap");
        assert_eq!(gate(&sim), 1.0, "{name}: worn");
        change(&mut sim);
        assert!(!sim.items().is_worn("greenCap"), "{name}: off");
        assert_eq!(gate(&sim), 0.0, "{name}: hidden");
    }
}

#[test]
fn a_forced_offer_is_bought_for_its_price_and_the_item_becomes_owned() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let key = sim.items().candidates[0].key.to_owned();
    assert!(sim.force_offer(&key));

    let mut updates = 0;
    while sim.shop().state != openosaka_sim::shop::ShopStage::Offering || !sim.shop().open {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        updates += 1;
        assert!(updates < 2000, "the offer never waits for a click");
    }
    let price = sim.shop().candidate.expect("an offer is open").price;
    let (x, y) = Shop::centre_click(VIEWPORT);
    sim.step(INTERVAL_MS, ShopInput { click: Some((x, y)), viewport: VIEWPORT }).unwrap();

    assert_eq!(sim.balance(), MONEY - price);
    assert!(sim.items().active(&key), "the bought item is owned");
}

#[test]
fn an_unclicked_offer_expires_without_spending_or_owning() {
    let world = World::new();
    let mut sim = world.simulation(1);
    let key = sim.items().candidates[0].key.to_owned();
    assert!(sim.force_offer(&key));
    for _ in 0..2000 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    }
    assert!(!sim.shop().open, "the offer closed");
    assert_eq!(sim.balance(), MONEY);
    assert!(!sim.items().active(&key));
}

#[test]
fn the_ending_starts_on_request() {
    let world = World::new();
    let mut sim = world.simulation(1);
    assert!(sim.ending().is_none());
    sim.start_ending();
    sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert_eq!(sim.ending().unwrap().phase(), None);
    sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
    assert_eq!(sim.ending().unwrap().phase(), Some(openosaka_sim::ending::Phase::Init));
}

/// The scene cannot present the shop and the ending together, and a mod's script can queue both at once.
#[test]
fn the_shop_and_the_ending_asked_for_together_are_shown_one_after_the_other() {
    let world = World::new();
    for order in [["japanet", "ending"], ["ending", "japanet"]] {
        let mut sim = world.simulation(1);
        sim.set_scripted_only(true);
        for name in order {
            assert!(sim.push_command(&Command { name: name.into(), params: Params::NONE }), "{name}");
        }
        let (mut shop, mut ending) = (false, false);
        for update in 0..3000 {
            sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
            let open = sim.shop().open;
            assert!(!(open && sim.ending().is_some()), "{order:?}: both up at update {update}");
            shop |= open;
            ending |= sim.ending().is_some();
        }
        // The one asked for second is only late.
        assert!(ending && (shop || order[0] == "ending"), "{order:?}: shop {shop}, ending {ending}");
    }
}

#[test]
fn a_store_missing_a_clip_group_fails_the_build_with_its_name() {
    let mut groups = synthetic::all_groups();
    let missing = *groups.iter().next().unwrap();
    groups.remove(missing);
    let store = synthetic::store(&groups);
    let model = synthetic::osaka_model();
    let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[], counters: &[] };
    let tables = tables();
    let start = Start {
        seed: 1,
        clock: WorldClock::of(&tables),
        date: openosaka_sim::Date::FIXED,
        hirahira: false,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };

    let error = Simulation::new(&tables, &store, &model, &[], &progress, start).err().expect("the build is refused");
    assert!(error.to_string().contains(missing), "{error}");
}

#[test]
fn invalid_clip_periods_are_rejected_before_the_world_runs() {
    let store = synthetic::world_store();
    let model = synthetic::osaka_model();
    let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[], counters: &[] };
    let tables = tables();
    let start = Start {
        seed: 1,
        clock: WorldClock::of(&tables),
        date: openosaka_sim::Date::FIXED,
        hirahira: false,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };

    for (case, period, durations) in [
        ("fractional frame count", 0.5, vec![0.5]),
        ("frame count exceeds i32", 2_147_483_648.0, vec![2_147_483_648.0]),
        ("segment duration sum overflows", 60.0, vec![f32::MAX, f32::MAX]),
    ] {
        store.replace_clip("osakaStand01", period, &durations);
        let error = Simulation::new(&tables, &store, &model, &[], &progress, start)
            .err()
            .unwrap_or_else(|| panic!("{case}: invalid clip must be rejected"));
        let message = error.to_string();
        assert!(message.contains("osakaStand01"), "{case}: error must name the group: {message}");
        assert!(message.contains("period"), "{case}: error must explain the invalid period: {message}");
    }
}

#[test]
fn clip_periods_of_at_least_one_frame_remain_valid() {
    let store = synthetic::world_store();
    let model = synthetic::osaka_model();
    let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[], counters: &[] };
    let tables = tables();
    let start = Start {
        seed: 1,
        clock: WorldClock::of(&tables),
        date: openosaka_sim::Date::FIXED,
        hirahira: false,
        context_flag: false,
        layers: Layers::ORIGINAL,
    };

    for period in [1.0, 1.5, 60.0] {
        store.replace_clip("osakaStand01", period, &[period]);
        assert!(
            Simulation::new(&tables, &store, &model, &[], &progress, start).is_ok(),
            "valid period {period} must be accepted"
        );
    }
}

/// Runs the script `key` now and updates until the queue drains.
fn play(sim: &mut Simulation<'_>, key: &str) {
    assert!(sim.run_script(key, true).unwrap(), "{key} queues commands");
    for _ in 0..5000 {
        sim.step(INTERVAL_MS, ShopInput::default()).unwrap();
        if sim.controller().queue_names().next().is_none() {
            return;
        }
    }
    panic!("{key} never finished");
}

/// The catch-up can wake her, which resets counters the save still holds: the routine image has them as they are then,
/// so a world built from that save, as a replay is, starts with the same counts.
#[test]
fn a_routine_image_keeps_the_counters_a_wakeup_reset() {
    let source = r#"data:extend { { type = "counter", name = "nap:yawns", max = 9, reset = "wake" } }"#;
    let mods = [ModRules {
        id: "nap".to_owned(),
        files: vec![RuleFile { name: "nap/count.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let counters = [SavedCounter { name: "nap:yawns", value: 3, day: 20_010_604 }];
    let progress = ProgressView { camera_words: [0; 4], balance: MONEY, items: &[], counters: &counters };
    let yawns = |sim: &Simulation<'_>| sim.counters().value("nap:yawns", sim.date());

    let mut live = world.simulation_from(7, &progress);
    live.set_world_seconds(11.0 * 3600.0);
    live.set_sleeping(true);
    for _ in 0..1200 {
        live.step_routine(INTERVAL_MS).unwrap();
        if !live.brain().sleeping {
            break;
        }
    }
    assert_eq!(yawns(&live), Some(0), "she woke while catching up");

    let mut replayed = world.simulation_from(7, &progress);
    replayed.restore_routine(&live.routine_image().unwrap()).unwrap();
    assert_eq!(yawns(&replayed), Some(0));
}

/// A mod's counters stop at their `max`, reset as declared, are read by conditions, and stay in the save, also while
/// the mod is off.
#[test]
fn counters_are_kept_by_the_save_and_reset_as_declared() {
    let source = r#"data:extend {
        { type = "counter", name = "tea:days", max = 3 },
        { type = "counter", name = "tea:today", max = 1, reset = "day" },
        { type = "counter", name = "tea:awake", max = 9, reset = "wake" },
        { type = "script", name = "tea:drink", run = function(a)
            if a.count("tea:today") == 0 then a.count("tea:days", 1) end
            a.count("tea:today", 1)
            a.count("tea:awake", 2)
            a.emit("stand", "2t")
          end },
        { type = "decor_visibility", name = "tea:pot", when = function(f) return f.count("tea:days") >= 3 end },
    }"#;
    let mods = [ModRules {
        id: "tea".to_owned(),
        files: vec![RuleFile { name: "tea/tea.luau".to_owned(), source: source.to_owned() }],
        ..ModRules::default()
    }];
    let ruleset = Ruleset::with_mods(&mods).expect("the mod's rules load");
    let world = World { tables: Tables::of(&ruleset), ..World::new() };
    let counts = |sim: &Simulation<'_>| {
        ["tea:days", "tea:today", "tea:awake"].map(|name| sim.counters().value(name, sim.date()).unwrap())
    };

    let mut sim = world.simulation(5);
    for date in ["2001-06-04", "2001-06-04", "2001-06-05"] {
        sim.set_date(date.parse().unwrap());
        play(&mut sim, "tea:drink");
    }
    assert_eq!(counts(&sim), [2, 1, 6], "one per day, however often she drinks");
    assert!(!sim.decor_shown("tea:pot"));
    let save = sim.take_save_request().expect("a change of a counter asks for a save");
    let items = save.all_items();
    let counters = save.all_counters();
    let view = ProgressView { camera_words: [0; 4], balance: save.balance, items: &items, counters: &counters };
    let image = encode_native_save(&view).unwrap();

    // A restart, on a later day.
    let parsed = parse_native_save(&image).unwrap();
    let mut sim = world.simulation_from(5, &parsed.progress());
    sim.set_date("2001-06-09".parse().unwrap());
    assert_eq!(counts(&sim), [2, 0, 6]);
    play(&mut sim, "tea:drink");
    assert_eq!(counts(&sim), [3, 1, 8]);
    assert!(sim.decor_shown("tea:pot"));
    sim.set_date("2001-06-10".parse().unwrap());
    play(&mut sim, "tea:drink");
    assert_eq!(counts(&sim)[0], 3, "a counter stops at its max");
    play(&mut sim, "wakeup");
    assert_eq!(counts(&sim), [3, 1, 0]);

    // Without the mod the records are kept as they were.
    let plain = World::new();
    let without = plain.simulation_from(5, &parsed.progress()).saved_progress().unwrap();
    assert_eq!(without.all_counters(), parsed.counters);
}
