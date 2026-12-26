//! The run stage of the Luau rules, with rules written for the test: what a call may spend and change, and what a pick or
//! a script does with the facts and the actor. What the data stage refuses is tested in `openosaka-rules`.
use openosaka_content::ModRules;
use openosaka_rules::ScriptError;
use openosaka_rules::stage::SourceFile;
use openosaka_rules::tables::{CounterDef, CounterReset};
use openosaka_sim::Rng;
use openosaka_sim::action::{ActionOrigin, Actor, Command, ExpansionError, expand_script};
use openosaka_sim::choice::{Facts, pick};
use openosaka_sim::counters::Counters;
use openosaka_sim::declared::Rules;
use openosaka_sim::supplier::History;
use std::sync::LazyLock;

/// The gate and the three choices the simulation always reads, as small as the schema allows, and the scripts their keys
/// name (a key no script has is refused at load).
const REQUIRED: &str = r#"
data:extend {
  { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original", source = "test" },
  { type = "choice", name = "fallback", source = "test" },
  { type = "choice_stage", name = "fallback_only", choice = "fallback" },
  { type = "choice_record", name = "fallback_stand", stage = "fallback_only", key = "stand", weight = 1 },
  { type = "choice", name = "supplier_asleep", source = "test" },
  { type = "choice_stage", name = "asleep_only", choice = "supplier_asleep" },
  { type = "choice_record", name = "asleep_sleeping", stage = "asleep_only", key = "sleeping", weight = 1 },
  { type = "choice", name = "supplier_awake", source = "test" },
  { type = "choice_stage", name = "awake_only", choice = "supplier_awake" },
  { type = "choice_record", name = "awake_nothing", stage = "awake_only", key = "", weight = 1 },
  { type = "script", name = "stand", run = function(a) end },
  { type = "script", name = "sleeping", run = function(a) end },
  { type = "script", name = "always", run = function(a) end },
  { type = "script", name = "maybe", run = function(a) end },
}
"#;

fn load(extra: &str) -> Result<Rules, ScriptError> {
    Rules::load(&[("required.luau", REQUIRED), ("test.luau", extra)])
}

/// A choice `probe` whose only conditional record runs `body` as its `when` function.
fn probe(body: &str) -> String {
    probe_named("probe", body)
}

/// [`probe`] under the name `name`, which its stage and records start with.
fn probe_named(name: &str, body: &str) -> String {
    format!(
        r#"data:extend {{
            {{ type = "choice", name = "{name}", source = "test" }},
            {{ type = "choice_stage", name = "{name}_only", choice = "{name}" }},
            {{ type = "choice_record", name = "{name}_always", stage = "{name}_only", key = "always", weight = 1 }},
            {{ type = "choice_record", name = "{name}_maybe", stage = "{name}_only", key = "maybe", weight = 1,
               when = function(f) {body} end }},
        }}"#
    )
}

fn picked(rules: &Rules) -> Result<String, ScriptError> {
    picked_from(rules, "probe")
}

fn picked_from(rules: &Rules, name: &str) -> Result<String, ScriptError> {
    let history = History::default();
    let mut facts = Facts::at_rest(&history);
    facts.hour = 12;
    let choice = rules.choice(name).expect("the probe choice");
    pick(rules, choice, &facts, &mut Rng::new(1)).map(str::to_owned)
}

#[test]
fn the_libraries_cannot_be_changed_and_nothing_changes_after_the_data_stage() {
    let error = load("math.floor = nil").expect_err("math is read-only").to_string();
    assert!(error.contains("readonly"), "{error}");
    for body in [
        "leaked = 1 return true",
        "gates.supplier_guard = 0.123 return true",
        "f.hour = 1 return true",
        "data:extend({})  return true",
    ] {
        let rules = load(&probe(body)).expect("the rules load");
        let error = picked(&rules).expect_err("a run-stage write").to_string();
        assert!(error.contains("readonly") || error.contains("index nil"), "{body}: {error}");
    }
    // A handle on `data` kept from the data stage declares nothing once the stage is over.
    let rules = load(&format!("local kept = data\n{}", probe("kept:extend({ { type = \"gate\", name = \"zz\", chance = 0.5, layer = \"original\", source = \"x\" } }) return true")))
        .expect("the rules load");
    let error = picked(&rules).expect_err("the stage is over").to_string();
    assert!(error.contains("data stage is over"), "{error}");
}

#[test]
fn a_call_that_never_ends_spends_its_budget_and_fails() {
    let rules = load(&probe("while true do end")).expect("the rules load");
    let error = picked(&rules).expect_err("the loop is stopped").to_string();
    assert!(error.contains("budget"), "{error}");
    // The VM is still usable afterwards.
    let other = load(&probe("return false")).expect("the rules load");
    assert_eq!(picked(&other).unwrap(), "always");
}

fn actor(rules: &Rules) -> Actor<'_> {
    static NO_HISTORY: LazyLock<History> = LazyLock::new(History::default);
    Actor { facts: Facts::at_rest(&NO_HISTORY), rules, action_origins: &[] }
}

fn run_script(body: &str) -> Result<Vec<Command>, ExpansionError> {
    let rules =
        load(&format!("data:extend {{ {{ type = \"script\", name = \"probe\", run = function(a) {body} end }} }}"))
            .expect("the rules load");
    expand_script("probe", &actor(&rules), &mut Rng::new(1))
}

/// A mod without places that requires no other.
fn owner(id: &str) -> ModRules {
    ModRules { id: id.to_owned(), ..ModRules::default() }
}

/// The rules with a mod whose script `tuner:run` runs `script` and whose choice `tuner:probe` asks `when` and `weight`,
/// and what running both reports: the mod to blame and the message.
fn failures_of(script: &str, when: &str, weight: &str) -> Vec<(Option<String>, String)> {
    let source =
        probe_named("tuner:probe", &format!("{when} end, weight = function(f) {weight}")).replace("weight = 1,\n", "");
    let source = format!(
        "{source}\ndata:extend {{ {{ type = \"script\", name = \"tuner:run\", run = function(a) {script} end }} }}"
    );
    let files = [
        SourceFile::builtin("required.luau", REQUIRED),
        SourceFile::builtin(
            "commands.luau",
            r#"data:extend { { type = "command", name = "wait" }, { type = "command", name = "face" },
                              { type = "command", name = "stand" }, { type = "command", name = "blend" } }"#,
        ),
        SourceFile { owner: Some(&owner("tuner")), name: "tuner/a.luau", source: &source },
    ];
    let rules = Rules::load_files(&files).expect("the rules load");
    // `stand` is a clip of 200 frames.
    let origins = [ActionOrigin { action_name: "stand", stored_origin: [0.0; 3], clip_period: Some(200.0) }];
    let with_clip = Actor { action_origins: &origins, ..actor(&rules) };
    let blamed = |error: &ScriptError| error.mod_id().map(str::to_owned);
    let ran = expand_script("tuner:run", &with_clip, &mut Rng::new(1))
        .err()
        .map(|error| (blamed(error.script_error()), error.to_string()));
    let picked = picked_from(&rules, "tuner:probe").err().map(|error| (blamed(&error), error.to_string()));
    ran.into_iter().chain(picked).collect()
}

/// The game leaves a mod out when an error names one of its files, so every way a mod's function can fail must.
#[test]
fn a_failing_rule_of_a_mod_names_its_file() {
    const CASES: &[(&str, &str, &str, &str, &str)] = &[
        ("when answers nil", "", "return nil", "return 1", "not a boolean"),
        ("weight answers a word", "", "return true", "return \"much\"", "number"),
        ("when never ends", "", "while true do end", "return 1", "budget"),
        ("when reads a missing gate", "", "return gates.nope > 0", "return 1", "no gate `nope`"),
        ("a misspelled fact", "", "return not f.sleping", "return 1", "`f` has no member `sleping`"),
        ("a misspelled item", "", "local k = \"kotastu\" return f.active(k)", "return 1", "kotastu\")` names no item"),
        (
            "a misspelled latest",
            "",
            "return f.latest_is(\"dnace\")",
            "return 1",
            "latest_is(\"dnace\")` names no script",
        ),
        ("a misspelled repetition", "", "return true", "return f.repetition(\"dnace\")", "names no script"),
        ("a misspelled repeated", "", "return true", "return f.repeated(\"dnace\", 9)", "names no script"),
        ("a misspelled actor member", "a.emti(\"stand\")", "return false", "return 1", "`a` has no member `emti`"),
        ("script raises without a position", "error(\"boom\", 0)", "return false", "return 1", "boom"),
        ("unknown sound", "a.sound(\"tuner:nope\")", "return false", "return 1", "manual audio event"),
        ("unknown object", "a.walk_to(\"nope\", \"both\")", "return false", "return 1", "action origin for `nope`"),
        ("unusable wait", "a.emit(\"wait\", 1e30)", "return false", "return 1", "cannot run"),
        ("a tick count without its `t`", "a.emit(\"stand\", 16000000)", "return false", "return 1", "cannot run"),
        ("unusable face", "a.emit(\"face\", -1, 1, 100)", "return false", "return 1", "cannot run"),
        ("blend without a length", "a.cue(\"blend\")", "return false", "return 1", "cannot run"),
        ("blend of no ticks", "a.emit(\"blend\", 0, 0)", "return false", "return 1", "cannot run"),
        ("a message naming another mod", "error(\"see good/10.luau\")", "return false", "return 1", "see good"),
        ("walk to nowhere", "a.walk(0 / 0, 0, \"both\")", "return false", "return 1", "cannot run"),
        ("emit of no command", "a.emit(\"stnad\", \"2000t\")", "return false", "return 1", "`stnad`"),
        ("cue of no command", "a.cue(\"fcae\")", "return false", "return 1", "`fcae`"),
        ("origin of no command", "a.at_origin(\"trun\", \"nope\")", "return false", "return 1", "`trun`"),
        ("roll of no command", "a.rolled(\"wiat\", 5, 1)", "return false", "return 1", "`wiat`"),
    ];
    for (case, script, when, weight, named) in CASES {
        let errors = failures_of(script, when, weight);
        let [(blamed, error)] = errors.as_slice() else { panic!("{case}: {errors:?}") };
        assert_eq!(blamed.as_deref(), Some("tuner"), "{case}: {error}");
        assert!(error.starts_with("rules: tuner/a.luau:"), "{case}: {error}");
        assert!(error.contains(named), "{case}: {error}");
    }
}

/// A mod may give a rule a function it did not write. Its failure is the mod's, and what such a script queues is checked
/// as if the mod had written it.
#[test]
fn a_function_a_mod_borrows_fails_as_the_mods() {
    // Stands for `go_out`: a function of the game's own files.
    const HELPER: &str = r#"function borrowed(x) x.cue("stnad") end
data:extend { { type = "script", name = "stock", run = function(a) end } }"#;
    let failure = |source: &str, run: &dyn Fn(&Rules) -> Option<ScriptError>| {
        let files = [
            SourceFile::builtin("required.luau", REQUIRED),
            SourceFile::builtin("helper.luau", HELPER),
            SourceFile { owner: Some(&owner("tuner")), name: "tuner/a.luau", source },
        ];
        let rules = Rules::load_files(&files).expect("the rules load");
        let error = run(&rules).unwrap_or_else(|| panic!("{source}: no failure"));
        assert_eq!(error.mod_id(), Some("tuner"), "{source}: {error}");
        assert!(error.to_string().starts_with("rules: tuner/a.luau: "), "{source}: {error}");
    };
    let expanded = |key: &'static str| {
        move |rules: &Rules| {
            expand_script(key, &actor(rules), &mut Rng::new(1)).err().map(|error| error.script_error().clone())
        }
    };
    for run in ["borrowed", "error"] {
        let added = format!("data:extend {{ {{ type = \"script\", name = \"tuner:run\", run = {run} }} }}");
        failure(&added, &expanded("tuner:run"));
        failure(&format!("data:modify {{ type = \"script\", name = \"stock\", run = {run} }}"), &expanded("stock"));
    }
    let condition = probe_named("tuner:probe", "").replace("function(f)  end", "borrowed");
    failure(&condition, &|rules| picked_from(rules, "tuner:probe").err());
}

#[test]
fn a_face_command_takes_the_names_of_faces() {
    const GAME: &str = r#"
data:extend {
  { type = "command", name = "face" },
  { type = "face", name = "face_2", slot = 2, texture = "OSAKA_FACE_2" },
}
"#;
    let run = |call: &str| {
        let source = format!(
            r#"data:extend {{ {{ type = "face", name = "tuner:a-long-name-of-a-face-past-a-token", texture = "A" }},
                             {{ type = "script", name = "tuner:run", run = function(a) {call} end }} }}"#
        );
        let files = [
            SourceFile::builtin("required.luau", REQUIRED),
            SourceFile::builtin("game.luau", GAME),
            SourceFile { owner: Some(&owner("tuner")), name: "tuner/a.luau", source: &source },
        ];
        let rules = Rules::load_files(&files).expect("the rules load");
        expand_script("tuner:run", &actor(&rules), &mut Rng::new(1))
    };
    let queued = run(r#"a.emit("face", 0, "tuner:a-long-name-of-a-face-past-a-token", 100, "face_2", 50, "4", 10)"#)
        .expect("the script runs");
    let numbers: Vec<f32> = queued[0].params.iter().map(|token| token.number()).collect();
    assert_eq!(numbers, [0.0, 13.0, 100.0, 2.0, 50.0, 4.0, 10.0]);
    let error = run(r#"a.emit("face", 0, "tuner:nobody", 100)"#).expect_err("no such face").to_string();
    assert!(error.contains("names no face `tuner:nobody`"), "{error}");
}

/// The files of a mod share globals of their own over the game's: what a mod writes changes neither the game's rules
/// nor another mod's.
#[test]
fn a_mods_globals_are_its_own() {
    const GAME: &str = r#"
function helper(a) a.emit("blend", 0, 30) end
data:extend {
  { type = "command", name = "blend" },
  { type = "script", name = "stock", run = function(a) helper(a) end },
}
"#;
    let owners = ["one", "two"].map(owner);
    let owned = |name: &'static str, source: &'static str| {
        let owner = owners.iter().find(|owner| name.starts_with(&owner.id));
        SourceFile { owner, name, source }
    };
    let rules = Rules::load_files(&[
        SourceFile::builtin("required.luau", REQUIRED),
        SourceFile::builtin("game.luau", GAME),
        owned("one/a.luau", "function helper(a) end shared = 1"),
        owned(
            "one/b.luau",
            r#"data:extend { { type = "script", name = "one:run", run = function(a)
                helper(a) assert(shared == 1) end } }"#,
        ),
        owned(
            "two/a.luau",
            r#"data:extend { { type = "script", name = "two:run", run = function(a)
                assert(shared == nil) helper(a) end },
              { type = "script", name = "two:write", run = function(a) helper = nil end } }"#,
        ),
    ])
    .expect("the rules load");
    let queued = |key: &str| expand_script(key, &actor(&rules), &mut Rng::new(1)).expect("the script runs").len();
    assert_eq!([queued("stock"), queued("one:run"), queued("two:run")], [1, 0, 1]);
    let error = expand_script("two:write", &actor(&rules), &mut Rng::new(1)).expect_err("frozen").to_string();
    assert!(error.contains("readonly"), "{error}");
    for source in ["data.extend = nil", "gates.supplier_guard = 1", "math.floor = nil"] {
        let files = [SourceFile::builtin("required.luau", REQUIRED), owned("one/a.luau", source)];
        let error = Rules::load_files(&files).expect_err("the game's tables are read-only").to_string();
        assert!(error.contains("readonly"), "{source}: {error}");
    }
}

#[test]
fn a_script_is_bounded_and_its_arguments_are_checked() {
    for (body, named) in [
        ("while true do end", "budget"),
        ("a.rolled(\"x\", 0, 1)", "nonzero modulus"),
        ("a.nope()", "no member `nope`"),
        ("a.draw = nil", "readonly"),
        ("local t = {} for i = 1, 1500000 do t[i] = { i, i, i, i, i, i, i, i } end", "memory"),
    ] {
        let error = run_script(body).expect_err("the script fails").to_string();
        assert!(error.contains(named), "{body}: {error}");
    }
    assert_eq!(run_script("a.emit(\"blend\", 0, 30)").expect("a plain script runs").len(), 1);
}

#[test]
fn the_actor_is_read_only_and_the_functions_of_a_table_work_only_inside_a_call() {
    let error = run_script("a.sleeping = true").expect_err("a write to the actor").to_string();
    assert!(error.contains("readonly"), "{error}");
    // A handle kept on `f` is the persistent table, but its functions answer only while a pick is in progress: a script
    // call is not one.
    let rules = load(
        r#"local kept
        data:extend {
          { type = "choice", name = "probe", source = "test" },
          { type = "choice_stage", name = "probe_only", choice = "probe" },
          { type = "choice_record", name = "probe_always", stage = "probe_only", key = "always", weight = 1 },
          { type = "choice_record", name = "probe_maybe", stage = "probe_only", key = "maybe", weight = 1,
            when = function(f) kept = f return true end },
          { type = "script", name = "late", run = function(a) kept.draw("s") end },
        }"#,
    )
    .expect("the rules load");
    picked(&rules).expect("the pick runs");
    let error = expand_script("late", &actor(&rules), &mut Rng::new(1)).expect_err("a dead handle").to_string();
    assert!(error.contains("only during the pick"), "{error}");
}

#[test]
fn a_pick_may_draw_from_a_bounded_number_of_streams_but_a_series_of_picks_may_not_run_out() {
    let draws: String = (0..17).map(|stream| format!("f.draw(\"s{stream}\") ")).collect();
    let rules = load(&probe(&format!("{draws} return true"))).expect("the rules load");
    let error = picked(&rules).expect_err("one stream too many in one pick").to_string();
    assert!(error.contains("at most 16 streams"), "{error}");
    // Each of 40 picks names a stream no other pick does: the names of earlier picks are free again.
    let choices: String = (0..40)
        .map(|n| {
            format!(
                r#"data:extend {{
                {{ type = "choice", name = "p{n}", source = "test" }},
                {{ type = "choice_stage", name = "p{n}_only", choice = "p{n}" }},
                {{ type = "choice_record", name = "p{n}_always", stage = "p{n}_only", key = "always", weight = 1 }},
                {{ type = "choice_record", name = "p{n}_maybe", stage = "p{n}_only", key = "maybe", weight = 1,
                   when = function(f) return f.draw("n{n}") < 2 end }},
                }}
                "#
            )
        })
        .collect();
    let rules = load(&choices).expect("the rules load");
    for n in 0..40 {
        picked_from(&rules, &format!("p{n}")).expect("a pick with a new stream name");
    }
}

#[test]
fn a_condition_answers_a_boolean_and_a_gate_is_read_by_a_declared_name() {
    let rules = load(&probe("return 1")).expect("the rules load");
    let error = picked(&rules).expect_err("a number is not a boolean").to_string();
    assert!(error.contains("not a boolean"), "{error}");
    let rules = load(&probe("return gates.nope < 1")).expect("the rules load");
    let error = picked(&rules).expect_err("an undeclared gate").to_string();
    assert!(error.contains("nope"), "{error}");
    let rules = load(&probe("return gates.supplier_guard > 0.5")).expect("the rules load");
    assert!(["always", "maybe"].contains(&picked(&rules).unwrap().as_str()));
}

#[test]
fn a_pick_gives_the_scan_its_draw_after_the_conditions_made_theirs() {
    // `f.draw` takes one draw the first time it is asked for and reuses it: the scan's own draw is the second.
    let rules = load(&probe("return f.draw(\"s\") < 2 and f.draw(\"s\") < 2")).expect("the rules load");
    let history = History::default();
    let facts = Facts::at_rest(&history);
    let mut rng = Rng::new(7);
    pick(&rules, rules.choice("probe").unwrap(), &facts, &mut rng).unwrap();
    let mut expected = Rng::new(7);
    expected.next_u15();
    expected.next_u15();
    assert_eq!(rng.state(), expected.state());
}

/// What a script reads of the world without a draw: the clock, the money, and what she wears, a garment or an accessory.
#[test]
fn a_script_reads_the_facts_of_the_moment_without_a_draw() {
    let rules = load(
        r#"data:extend { { type = "script", name = "probe", run = function(a)
            a.emit("wait", a.hour * 100 + a.minute)
            if a.money < 500 and a.worn("clothPink") and a.worn("nenekoCap") and not a.worn("chiyoMimi") then
                a.cue(a.clothing())
            end
        end } }
        data:extend {
          { type = "item", name = "clothPink", class = "clothing", price = 1 },
          { type = "item", name = "nenekoCap", class = "accessory", price = 1 },
          { type = "item", name = "chiyoMimi", class = "accessory", price = 1 },
          { type = "command", name = "clothPink" },
        }"#,
    )
    .expect("the rules load");
    let history = History::default();
    let mut facts = Facts::at_rest(&history);
    (facts.hour, facts.minute, facts.balance) = (21, 7, 499);
    facts.clothing = "clothPink";
    facts.worn = &|key| key == "nenekoCap";
    let mut rng = Rng::new(9);
    let actor = Actor { facts, rules: &rules, action_origins: &[] };
    let commands = expand_script("probe", &actor, &mut rng).expect("the script runs");
    let queued: Vec<&str> = commands.iter().map(|command| command.name.as_str()).collect();
    assert_eq!(queued, ["wait", "clothPink"]);
    assert_eq!(commands[0].params, openosaka_sim::action::Params::floats(&[2107.0]));
    assert_eq!(rng.state(), 9);
}

/// A record that names a choice goes on in it, with one more draw and the draws of `f` kept, and costs nothing when
/// another record wins.
#[test]
fn a_record_can_pick_from_another_choice() {
    let rules = load(
        r#"data:extend {
          { type = "choice", name = "outer", source = "test" },
          { type = "choice_stage", name = "outer_only", choice = "outer" },
          { type = "choice_record", name = "inner_record", stage = "outer_only", choice = "inner", weight = 1,
            when = function(f) return f.draw("s") < 2 end },
          { type = "choice_record", name = "outer_stand", stage = "outer_only", key = "stand", weight = 2 },
          { type = "choice", name = "inner", source = "test" },
          { type = "choice_stage", name = "inner_only", choice = "inner" },
          { type = "choice_record", name = "inner_maybe", stage = "inner_only", key = "maybe", weight = 1,
            when = function(f) return f.draw("s") < 2 end },
          { type = "choice_record", name = "inner_always", stage = "inner_only", key = "always", weight = 2 },
        }"#,
    )
    .expect("the rules load");
    let history = History::default();
    let facts = Facts::at_rest(&history);
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..64 {
        let mut rng = Rng::new(seed);
        let key = pick(&rules, rules.choice("outer").expect("outer"), &facts, &mut rng).expect("the pick runs");
        let mut expected = Rng::new(seed);
        // The stream `s`, the outer draw, and the inner one only when its record won.
        expected.next_u15();
        expected.next_u15();
        if key != "stand" {
            expected.next_u15();
        }
        assert_eq!(rng.state(), expected.state(), "seed {seed} picked {key}");
        seen.insert(key.to_owned(), seed);
    }
    assert_eq!(seen.keys().collect::<Vec<_>>(), ["always", "maybe", "stand"]);
}

/// Every member the reference documents for the facts `f` and the actor `a` exists in the table a rule function receives.
#[test]
fn the_documented_facts_and_actor_members_exist() {
    use openosaka_rules::reference::{ACTOR, FACTS, SHARED};
    for member in SHARED.iter().chain(FACTS) {
        let body = format!("if f.{} == nil then error(\"missing\") end return true", member.name);
        let rules = load(&probe(&body)).expect("the rules load");
        picked(&rules).unwrap_or_else(|error| panic!("f.{} is documented but missing: {error}", member.name));
    }
    for member in SHARED.iter().chain(ACTOR) {
        let body = format!("if a.{} == nil then error(\"missing\") end", member.name);
        run_script(&body).unwrap_or_else(|error| panic!("a.{} is documented but missing: {error}", member.name));
    }
}

/// `a.another` draws every way but the one before, which its counter remembers, also twice in one script.
#[test]
fn another_way_is_never_the_one_before() {
    let rules = load(
        r#"data:extend {
          { type = "script", name = "probe", run = function(a)
            local first = a.another("tuner:way", 3)
            assert(a.another("tuner:way", 3) ~= first) end },
          { type = "script", name = "back", run = function(a)
            a.count("tuner:way", -100)
            assert(a.another("tuner:way", 1) == 1) end },
          { type = "script", name = "one", run = function(a) assert(a.another("tuner:way", 1) == 1) end },
          { type = "script", name = "many", run = function(a) a.another("tuner:way", 9) end },
          { type = "script", name = "half", run = function(a) a.another("tuner:way", 1.5) end },
        }"#,
    )
    .expect("the rules load");
    let def = CounterDef { name: "tuner:way".to_owned(), max: 5, reset: CounterReset::Never };
    let mut rng = Rng::new(7);
    let mut last = 0;
    let mut seen = [0; 4];
    for _ in 0..200 {
        let saved = [openosaka_content::save::SavedCounter { name: "tuner:way", value: last, day: 0 }];
        let counters = Counters::from_save(std::slice::from_ref(&def), &saved);
        let base = actor(&rules);
        let actor = Actor { facts: Facts { counters: &counters, ..base.facts }, ..base };
        let queued = expand_script("probe", &actor, &mut rng).expect("the script runs");
        for command in &queued {
            // The way itself, whatever the counter holds when the command is reached.
            let way = command.params[0].number() as i32;
            assert!((1..=3).contains(&way) && way != last as i32, "{last} -> {way}");
            last = way as u32;
            seen[last as usize] += 1;
        }
        expand_script("one", &actor, &mut rng).expect("one way is always the same");
        expand_script("back", &actor, &mut rng).expect("a count before it stops at 0");
        for (key, expected) in [("many", "`max` is at least 9"), ("half", "whole number")] {
            let error = expand_script(key, &actor, &mut rng).expect_err("refused").to_string();
            assert!(error.contains(expected), "{error}");
        }
    }
    assert!(seen[1..].iter().all(|&times| times > 80), "{seen:?}");
}
