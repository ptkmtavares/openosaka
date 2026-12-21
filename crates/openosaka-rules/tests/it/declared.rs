//! The declaration side of the rules, with rules written for the test: what a file can reach, and what the engine refuses
//! to load.
use openosaka_rules::ScriptError;
use openosaka_rules::declared::Rules;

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

/// A choice `c` with the stages and the records given, as Luau prototypes.
fn choice(stages: &str, records: &str) -> String {
    format!(r#"data:extend {{ {{ type = "choice", name = "c", source = "x" }}, {stages}, {records} }}"#)
}

fn load(extra: &str) -> Result<Rules, ScriptError> {
    Rules::load(&[("required.luau", REQUIRED), ("test.luau", extra)])
}

#[test]
fn a_file_sees_math_and_nothing_that_reaches_the_host_or_a_large_value() {
    let hidden = [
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
        "string",
        "table",
        "utf8",
        "pairs",
        "next",
        "tostring",
        "typeof",
        "pcall",
        "unpack",
    ];
    for name in hidden {
        let source = format!("assert({name} == nil, \"{name} is visible\")");
        load(&source).unwrap_or_else(|error| panic!("{error}"));
    }
    // Chance comes from the engine's draw only.
    load("assert(math.random == nil and math.randomseed == nil, \"math.random is visible\")").unwrap();
    // `math` stays, and `f32` rounds to binary32.
    load("assert(math.floor(2.5) == 2 and math.max(1, 3) == 3 and f32(0.1) ~= 0.1 and tonumber(\"4\") == 4)").unwrap();
    let error = load("os.exit()").expect_err("os is not there").to_string();
    assert!(error.contains("index nil") && error.contains("exit"), "{error}");
}

#[test]
fn a_file_is_text_and_never_precompiled_bytecode() {
    let error = load("\u{1b}Lua").expect_err("bytecode is refused").to_string();
    assert!(!error.is_empty());
}

#[test]
fn a_key_no_script_has_is_refused_at_load() {
    let typo = REQUIRED.replace("key = \"sleeping\"", "key = \"sleepin\"");
    let error = Rules::load(&[("rules.luau", &typo)]).expect_err("the key has no script").to_string();
    assert!(error.contains("sleepin"), "{error}");
}

#[test]
fn a_data_stage_that_never_ends_fails_the_load() {
    let error = load("while true do end").expect_err("the loop is stopped").to_string();
    assert!(error.contains("budget"), "{error}");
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
            r#"data:extend { { type = "gate", name = "g", chance = 1.5, layer = "original", source = "x" } }"#.to_owned(),
            "not in 0..=1",
        ),
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, chance_f64 = 0.5, layer = "original", source = "x" } }"#.to_owned(),
            "exactly one",
        ),
        (r#"data:extend { { type = "gate", name = "g", chance = 0.5, layer = "modern", source = "x" } }"#.to_owned(), "modern"),
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, layer = "original", source = " " } }"#.to_owned(),
            "`source`",
        ),
        (r#"data:extend { { type = "gate", name = "Bad", chance = 0.5, layer = "original", source = "x" } }"#.to_owned(), "Bad"),
        (choice(r#"{ type = "choice_stage", name = "s", choice = "c" }"#, r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 0 }"#), "weighs 0"),
        (
            choice(
                r#"{ type = "choice_stage", name = "s", choice = "c" }"#,
                r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 32767 }, { type = "choice_record", name = "q", stage = "s", key = "b", weight = 1 }"#,
            ),
            "add up past",
        ),
        (
            choice(r#"{ type = "choice_stage", name = "s", choice = "c" }"#, r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 1, layer = "openosaka" }"#),
            "always holds",
        ),
        (
            choice(
                r#"{ type = "choice_stage", name = "s", choice = "c", when = function(f) return true end }"#,
                r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 1 }"#,
            ),
            "last stage has a condition",
        ),
        (
            choice(
                r#"{ type = "choice_stage", name = "s", choice = "c" }, { type = "choice_stage", name = "t", choice = "c" }"#,
                r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 1 }, { type = "choice_record", name = "q", stage = "t", key = "b", weight = 1 }"#,
            ),
            "not the last stage",
        ),
        (r#"data:extend { { type = "choice", name = "c", source = "x" } }"#.to_owned(), "stages"),
        (
            r#"data:extend { { type = "choice", name = "c", source = " " } }"#.to_owned(),
            "`source`",
        ),
        (
            choice(
                r#"{ type = "choice_stage", name = "s", choice = "c", draw = 0 }"#,
                r#"{ type = "choice_record", name = "r", stage = "s", key = "a", weight = 1 }"#,
            ),
            "not a boolean",
        ),
        (
            choice(r#"{ type = "choice_stage", name = "s", choice = "c" }"#, r#"{ type = "choice_record", name = "r", stage = "nowhere", key = "a", weight = 1 }"#),
            "`nowhere`, which is not declared",
        ),
        (
            choice(r#"{ type = "choice_stage", name = "s", choice = "nowhere" }"#, r#"{ type = "gate", name = "g", chance = 0.5, layer = "original", source = "x" }"#),
            "`nowhere`, which is not declared",
        ),
        (r#"data:extend { { type = "script", name = "s" } }"#.to_owned(), "`run` is missing"),
        (r#"data:extend { { type = "script", name = "s", run = function(a) end, effect = "fly" } }"#.to_owned(), "fly"),
        (
            r#"data:extend { { type = "script", name = "s", run = function(a) end }, { type = "script", name = "s", run = function(a) end } }"#.to_owned(),
            "twice",
        ),
        (r#"data:extend { { type = "replace", name = "r", group = "g", from = "", to = "b" } }"#.to_owned(), "empty key"),
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, layr = "openosaka", layer = "original", source = "x" } }"#.to_owned(),
            "`layr`",
        ),
        (
            r#"data:extend { { type = "gate", name = "g", chance = "0.5", layer = "original", source = "x" } }"#.to_owned(),
            "not a number",
        ),
        (r#"data:extend { { type = "itm", name = "x", class = "room", price = 1 } }"#.to_owned(), "is not one of gate"),
        (r#"data:extend { { type = "command", name = "bad name" } }"#.to_owned(), "letters, digits"),
        (
            format!(r#"data:extend {{ {{ type = "command", name = "{}" }} }}"#, "x".repeat(49)),
            "at most 48 are allowed",
        ),
        (r#"data:extend { { type = "command", name = "My:run" } }"#.to_owned(), "`<mod>:<slug>`"),
        (r#"data:extend { { type = "command", name = "walk" }, { type = "command", name = "walk" } }"#.to_owned(), "twice"),
        (r#"data:extend { { type = "command", name = "walk", source = "x" } }"#.to_owned(), "`source`"),
    ] {
        let error = load(&extra).expect_err("the declaration is refused").to_string();
        assert!(error.contains(named), "{named}: {error}");
    }
}
