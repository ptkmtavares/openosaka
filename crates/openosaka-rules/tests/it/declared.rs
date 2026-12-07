//! The declaration side of the rules, with rules written for the test: what a file can reach, and what the engine refuses
//! to load.
use openosaka_rules::ScriptError;
use openosaka_rules::declared::Rules;

/// The gate and the three choices the simulation always reads, as small as the schema allows, and the scripts their keys
/// name (a key no script has is refused at load).
const REQUIRED: &str = r#"
data:extend {
  { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original", source = "test" },
  { type = "choice", name = "fallback", source = "test", stages = { { records = { { key = "stand", weight = 1 } } } } },
  { type = "choice", name = "supplier_asleep", source = "test", stages = { { records = { { key = "sleeping", weight = 1 } } } } },
  { type = "choice", name = "supplier_awake", source = "test", stages = { { records = { { key = "", weight = 1 } } } } },
  { type = "script", name = "stand", run = function(a) end },
  { type = "script", name = "sleeping", run = function(a) end },
  { type = "script", name = "always", run = function(a) end },
  { type = "script", name = "maybe", run = function(a) end },
}
"#;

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
        (
            r#"data:extend { { type = "gate", name = "g", chance = 0.5, layr = "openosaka", layer = "original", source = "x" } }"#,
            "`layr`",
        ),
        (
            r#"data:extend { { type = "gate", name = "g", chance = "0.5", layer = "original", source = "x" } }"#,
            "not a number",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { draw = 0, records = { { key = "a", weight = 1 } } } } } }"#,
            "not a boolean",
        ),
        (
            r#"data:extend { { type = "choice", name = "c", source = "x", stages = { { records = { { key = "a", weight = 1 }, extra = 1 } } } } }"#,
            "hole or a field",
        ),
        (r#"data:extend { { type = "item", name = "x", class = "room", price = 1 } }"#, "is not one of gate"),
        (r#"data:extend { { type = "command", name = "bad name" } }"#, "letters, digits"),
        (r#"data:extend { { type = "command", name = "walk" }, { type = "command", name = "walk" } }"#, "twice"),
        (r#"data:extend { { type = "command", name = "walk", source = "x" } }"#, "`source`"),
    ] {
        let error = load(extra).expect_err("the declaration is refused").to_string();
        assert!(error.contains(named), "{named}: {error}");
    }
}
