//! The sandbox and the budgets of the Luau rules, with rules written for the test: what a file can reach, what a call may
//! spend, and what the engine refuses to load.
use openosaka_sim::Rng;
use openosaka_sim::choice::{Facts, pick};
use openosaka_sim::layer::Layers;
use openosaka_sim::rules::Rules;
use openosaka_sim::script::ScriptError;
use openosaka_sim::supplier::{History, Needs};

/// The gate and the three choices the simulation always reads, as small as the schema allows.
const REQUIRED: &str = r#"
data:extend {
  { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original", source = "test" },
  { type = "choice", name = "fallback", source = "test", stages = { { records = { { key = "stand", weight = 1 } } } } },
  { type = "choice", name = "supplier_asleep", source = "test", stages = { { records = { { key = "sleeping", weight = 1 } } } } },
  { type = "choice", name = "supplier_awake", source = "test", stages = { { records = { { key = "", weight = 1 } } } } },
}
"#;

fn load(extra: &str) -> Result<Rules, ScriptError> {
    Rules::load(&[("required.luau", REQUIRED), ("test.luau", extra)])
}

/// A choice `probe` whose only conditional record runs `body` as its `when` function.
fn probe(body: &str) -> String {
    format!(
        r#"data:extend {{ {{ type = "choice", name = "probe", source = "test", stages = {{ {{ records = {{
            {{ key = "always", weight = 1 }},
            {{ key = "maybe", weight = 1, when = function(f) {body} end }},
        }} }} }} }} }}"#
    )
}

fn picked(rules: &Rules) -> Result<String, ScriptError> {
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
    let choice = rules.choice("probe").expect("the probe choice");
    pick(rules, choice, &facts, &mut Rng::new(1)).map(str::to_owned)
}

#[test]
fn a_file_sees_the_pure_libraries_and_nothing_that_reaches_the_host() {
    let reaches = [
        "io",
        "os",
        "debug",
        "require",
        "loadstring",
        "load",
        "getfenv",
        "setfenv",
        "print",
        "collectgarbage",
        "gcinfo",
        "newproxy",
        "setmetatable",
        "getmetatable",
        "rawset",
        "dofile",
        "_G",
        "_ENV",
        "coroutine",
    ];
    for name in reaches {
        let source = format!("assert({name} == nil, \"{name} is visible\")");
        load(&source).unwrap_or_else(|error| panic!("{error}"));
    }
    // Chance comes from the engine's draw only.
    load("assert(math.random == nil and math.randomseed == nil, \"math.random is visible\")").unwrap();
    // The pure libraries stay, and `f32` rounds to binary32.
    load("assert(math.floor(2.5) == 2 and string.rep(\"a\", 2) == \"aa\" and #table.pack(1, 2) >= 0 and f32(0.1) ~= 0.1)").unwrap();
    let error = load("os.exit()").expect_err("os is not there").to_string();
    assert!(error.contains("index nil") && error.contains("exit"), "{error}");
}

#[test]
fn the_libraries_cannot_be_changed_and_the_environment_is_frozen_after_the_data_stage() {
    let error = load("math.floor = nil").expect_err("math is read-only").to_string();
    assert!(error.contains("readonly"), "{error}");
    let error = load(&probe("leaked = 1 return true"))
        .and_then(|rules| picked(&rules))
        .expect_err("a run-stage global write")
        .to_string();
    assert!(error.contains("leaked") || error.contains("readonly"), "{error}");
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

#[test]
fn a_data_stage_that_never_ends_fails_the_load() {
    let error = load("while true do end").expect_err("the loop is stopped").to_string();
    assert!(error.contains("budget"), "{error}");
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
fn rules_without_what_the_simulation_reads_are_refused_by_name() {
    for (files, named) in [
        (vec![("none.luau", "")], "fallback"),
        (
            vec![(
                "gate.luau",
                r#"data:extend { { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original", source = "x" } }"#,
            )],
            "fallback",
        ),
    ] {
        let error = Rules::load(&files).expect_err("the rules are incomplete").to_string();
        assert!(error.contains(named), "{error}");
    }
    let without_guard = REQUIRED.replace("supplier_guard", "other_gate");
    let error = Rules::load(&[("rules.luau", &without_guard)]).expect_err("the guard gate is missing").to_string();
    assert!(error.contains("supplier_guard"), "{error}");
}

#[test]
fn a_declaration_outside_its_bounds_is_refused_with_its_name() {
    for (extra, named) in [
        (
            r#"data:extend { { type = "gate", name = "g", chance = 1.5, layer = "original", source = "x" } }"#,
            "not in 0..=1",
        ),
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, chance_f64 = 0.5, layer = "original", source = "x" } }"#,
            "exactly one",
        ),
        (r#"data:extend { { type = "gate", name = "g", chance = 0.5, layer = "modern", source = "x" } }"#, "modern"),
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, layer = "original", source = " " } }"#,
            "`source`",
        ),
        (r#"data:extend { { type = "gate", name = "Bad", chance = 0.5, layer = "original", source = "x" } }"#, "Bad"),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { records = { { key = "a", weight = 0 } } } } } }"#,
            "weighs 0",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { records = { { key = "a", weight = 32767 }, { key = "b", weight = 1 } } } } } }"#,
            "add up past",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { records = { { key = "a", weight = 1, layer = "openosaka" } } } } } }"#,
            "always holds",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { when = function(f) return true end, records = { { key = "a", weight = 1 } } } } } }"#,
            "last stage has a condition",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { records = { { key = "a", weight = 1 } } }, { records = { { key = "b", weight = 1 } } } } } }"#,
            "not the last stage",
        ),
        (r#"data:extend { { type = "choice", name = "c", source = "x", stages = {} } }"#, "stages"),
        (
            r#"data:extend { { type = "choice", name = "c", source = " ", stages = { { records = { { key = "a", weight = 1 } } } } } }"#,
            "`source`",
        ),
        (r#"data:extend { { type = "script", name = "s" } }"#, "`run` is missing"),
        (r#"data:extend { { type = "script", name = "s", run = function(a) end, effect = "fly" } }"#, "fly"),
        (
            r#"data:extend { { type = "script", name = "s", run = function(a) end }, { type = "script", name = "s", run = function(a) end } }"#,
            "twice",
        ),
        (r#"data:extend { { type = "replace", name = "r", from = "", to = "b" } }"#, "empty key"),
    ] {
        let error = load(extra).expect_err("the declaration is refused").to_string();
        assert!(error.contains(named), "{named}: {error}");
    }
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
