//! The run stage of the Luau rules, with rules written for the test: what a call may spend and change, and what a pick or
//! a script does with the facts and the actor. What the data stage refuses is tested in `openosaka-rules`.
use openosaka_rules::ScriptError;
use openosaka_sim::Rng;
use openosaka_sim::action::{Actor, Command, ExpansionError, expand_script};
use openosaka_sim::choice::{Facts, pick};
use openosaka_sim::declared::Rules;
use openosaka_sim::layer::Layers;
use openosaka_sim::supplier::{History, Needs};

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
    format!(
        r#"data:extend {{
            {{ type = "choice", name = "probe", source = "test" }},
            {{ type = "choice_stage", name = "probe_only", choice = "probe" }},
            {{ type = "choice_record", name = "probe_always", stage = "probe_only", key = "always", weight = 1 }},
            {{ type = "choice_record", name = "probe_maybe", stage = "probe_only", key = "maybe", weight = 1,
               when = function(f) {body} end }},
        }}"#
    )
}

fn picked(rules: &Rules) -> Result<String, ScriptError> {
    picked_from(rules, "probe")
}

fn picked_from(rules: &Rules, name: &str) -> Result<String, ScriptError> {
    let history = History::default();
    let facts = Facts {
        layers: Layers::ORIGINAL,
        offline: false,
        sleeping: false,
        in_nightwear: false,
        hour: 12,
        needs: Needs::default(),
        context_flag: false,
        offers_suppressed: false,
        balance: 0,
        candidate_registry: &[],
        chiyo_mimi: None,
        active: &|_| false,
        history: &history,
    };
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
    Actor {
        sleeping: false,
        in_nightwear: false,
        kotatsu_active: false,
        layers: Layers::ORIGINAL,
        rules,
        action_origins: &[],
    }
}

fn run_script(body: &str) -> Result<Vec<Command>, ExpansionError> {
    let rules =
        load(&format!("data:extend {{ {{ type = \"script\", name = \"probe\", run = function(a) {body} end }} }}"))
            .expect("the rules load");
    expand_script("probe", &actor(&rules), &mut Rng::new(1))
}

#[test]
fn a_script_is_bounded_and_its_arguments_are_checked() {
    for (body, named) in [
        ("while true do end", "budget"),
        ("a.rolled(\"x\", 0, 1)", "nonzero modulus"),
        ("a.nope()", "nil value"),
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
    let facts = Facts {
        layers: Layers::ORIGINAL,
        offline: false,
        sleeping: false,
        in_nightwear: false,
        hour: 0,
        needs: Needs::default(),
        context_flag: false,
        offers_suppressed: false,
        balance: 0,
        candidate_registry: &[],
        chiyo_mimi: None,
        active: &|_| false,
        history: &history,
    };
    let mut rng = Rng::new(7);
    pick(&rules, rules.choice("probe").unwrap(), &facts, &mut rng).unwrap();
    let mut expected = Rng::new(7);
    expected.next_u15();
    expected.next_u15();
    assert_eq!(rng.state(), expected.state());
}

/// Every member the reference documents for the facts `f` and the actor `a` exists in the table a rule function receives.
#[test]
fn the_documented_facts_and_actor_members_exist() {
    for member in openosaka_rules::reference::FACTS {
        let body = format!("if f.{} == nil then error(\"missing\") end return true", member.name);
        let rules = load(&probe(&body)).expect("the rules load");
        picked(&rules).unwrap_or_else(|error| panic!("f.{} is documented but missing: {error}", member.name));
    }
    for member in openosaka_rules::reference::ACTOR {
        let body = format!("if a.{} == nil then error(\"missing\") end", member.name);
        run_script(&body).unwrap_or_else(|error| panic!("a.{} is documented but missing: {error}", member.name));
    }
}
