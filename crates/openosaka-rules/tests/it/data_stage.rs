//! What a file may do to the prototypes the files before it declared: change, remove and place them. The built-in files
//! are written with the same calls, so these tests use rules small enough to read at a glance.
use openosaka_rules::ScriptError;
use openosaka_rules::declared::{Outcome, Rules};

/// The gate and the three choices the simulation always reads, one stage each, and the scripts their keys name. The
/// `fallback` stage holds the records `stand` and `walk`, in that order.
const BASE: &str = r#"
data:extend {
  { type = "gate", name = "supplier_guard", chance = 0.8, layer = "original", source = "base" },
  { type = "script", name = "stand", run = function(a) end },
  { type = "script", name = "walk", run = function(a) end },
  { type = "script", name = "sleeping", run = function(a) end },
  { type = "script", name = "extra", run = function(a) end },
  { type = "choice", name = "fallback", source = "base" },
  { type = "choice_stage", name = "fallback_only", choice = "fallback" },
  { type = "choice_record", name = "fallback_stand", stage = "fallback_only", key = "stand", weight = 1 },
  { type = "choice_record", name = "fallback_walk", stage = "fallback_only", key = "walk", weight = 2 },
  { type = "choice", name = "supplier_asleep", source = "base" },
  { type = "choice_stage", name = "asleep_only", choice = "supplier_asleep" },
  { type = "choice_record", name = "asleep_sleeping", stage = "asleep_only", key = "sleeping", weight = 1 },
  { type = "choice", name = "supplier_awake", source = "base" },
  { type = "choice_stage", name = "awake_only", choice = "supplier_awake" },
  { type = "choice_record", name = "awake_nothing", stage = "awake_only", key = "", weight = 1 },
}
"#;

fn load(change: &str) -> Result<Rules, ScriptError> {
    Rules::load(&[("base.luau", BASE), ("change.luau", change)])
}

fn error_of(change: &str) -> String {
    load(change).expect_err("the change is refused").to_string()
}

/// The keys of the records of the `fallback` stage, in scan order.
fn fallback_keys(rules: &Rules) -> Vec<String> {
    let choice = rules.choice("fallback").expect("the fallback choice");
    choice.stages[0]
        .records
        .iter()
        .map(|record| match &record.outcome {
            Outcome::Script(key) => key.clone(),
            Outcome::Choice(name) => format!("choice {name}"),
        })
        .collect()
}

#[test]
fn a_modified_prototype_is_read_with_its_new_fields() {
    let rules = load(r#"data:modify { type = "gate", name = "supplier_guard", chance = 0.25 }"#).expect("loads");
    assert_eq!(rules.supplier_guard(), f64::from(0.25_f32));
    // The weight of a record is replaced as a whole.
    let rules = load(r#"data:modify { type = "choice_record", name = "fallback_walk", weight = 7 }"#).expect("loads");
    let weights: Vec<_> = rules.choice("fallback").expect("choice").stages[0]
        .records
        .iter()
        .map(|record| format!("{:?}", record.weight))
        .collect();
    assert_eq!(weights, ["Fixed(1)", "Fixed(7)"]);
}

#[test]
fn a_field_named_by_unset_is_removed() {
    let with_condition =
        r#"data:modify { type = "choice_record", name = "fallback_walk", when = function(f) return false end }"#;
    let rules = load(with_condition).expect("loads");
    assert!(rules.choice("fallback").expect("choice").stages[0].records[1].when.is_some());
    let rules = Rules::load(&[
        ("base.luau", BASE),
        ("a.luau", with_condition),
        ("b.luau", r#"data:modify { type = "choice_record", name = "fallback_walk", unset = { "when" } }"#),
    ])
    .expect("loads");
    assert!(rules.choice("fallback").expect("choice").stages[0].records[1].when.is_none());
}

#[test]
fn a_removed_prototype_is_gone_and_what_named_it_is_refused() {
    let rules = load(r#"data:remove { type = "choice_record", name = "fallback_walk" }"#).expect("loads");
    assert_eq!(fallback_keys(&rules), ["stand"]);
    // The script is not removed with its record, and a script nobody names is no problem.
    load(r#"data:remove { type = "script", name = "extra" }"#).expect("an unused script may go");
    let error = error_of(r#"data:remove { type = "script", name = "walk" }"#);
    assert!(error.contains("`walk`") && error.contains("no script has"), "{error}");
}

#[test]
fn a_prototype_may_be_placed_before_or_after_another_of_its_type() {
    let record = |name: &str, key: &str, place: &str| {
        format!(
            r#"data:extend {{ {{ type = "choice_record", name = "{name}", stage = "fallback_only", key = "{key}", weight = 1, {place} }} }}"#
        )
    };
    let rules = load(&record("first", "extra", r#"before = "fallback_stand""#)).expect("loads");
    assert_eq!(fallback_keys(&rules), ["extra", "stand", "walk"]);
    let rules = load(&record("middle", "extra", r#"after = "fallback_stand""#)).expect("loads");
    assert_eq!(fallback_keys(&rules), ["stand", "extra", "walk"]);
    let rules = load(&record("last", "extra", r#"after = "fallback_walk""#)).expect("loads");
    assert_eq!(fallback_keys(&rules), ["stand", "walk", "extra"]);
    // Without a place a prototype goes to the end, after what every earlier file declared.
    let rules = load(r#"data:extend { { type = "choice_record", name = "end", stage = "fallback_only", key = "extra", weight = 1 } }"#)
        .expect("loads");
    assert_eq!(fallback_keys(&rules), ["stand", "walk", "extra"]);
}

#[test]
fn a_prototype_removed_and_declared_again_takes_the_new_place() {
    let rules = load(
        r#"data:remove { type = "choice_record", name = "fallback_stand" }
        data:extend { { type = "choice_record", name = "fallback_stand", stage = "fallback_only", key = "stand", weight = 3 } }"#,
    )
    .expect("loads");
    assert_eq!(fallback_keys(&rules), ["walk", "stand"]);
}

#[test]
fn a_file_sees_what_the_files_before_it_left() {
    let rules = Rules::load(&[
        ("base.luau", BASE),
        ("one.luau", r#"data:modify { type = "gate", name = "supplier_guard", chance = 0.5 }"#),
        ("two.luau", r#"data:modify { type = "gate", name = "supplier_guard", chance = 0.75 }"#),
    ])
    .expect("loads");
    assert_eq!(rules.supplier_guard(), 0.75);
}

#[test]
fn a_change_that_cannot_apply_names_what_is_missing() {
    for (change, named) in [
        (r#"data:modify { type = "gate", name = "ghost", chance = 0.5 }"#, "no gate `ghost`"),
        (r#"data:remove { type = "gate", name = "ghost" }"#, "no gate `ghost`"),
        (r#"data:modify { type = "ghost", name = "x" }"#, "is not one of"),
        (
            r#"data:extend { { type = "choice_record", name = "r", stage = "fallback_only", key = "stand", weight = 1, after = "ghost" } }"#,
            "after `ghost`",
        ),
        (
            r#"data:extend { { type = "choice_record", name = "r", stage = "fallback_only", key = "stand", weight = 1, before = "fallback_walk", after = "fallback_stand" } }"#,
            "both `after` and `before`",
        ),
        (
            r#"data:extend { { type = "script", name = "late", run = function(a) end, after = "walk" } }"#,
            "`after` does nothing",
        ),
        (
            r#"data:extend { { type = "choice_record", name = "r", stage = "fallback_only", key = "stand", weight = 1, after = "walk" } }"#,
            "after `walk`",
        ),
        (r#"data:modify { type = "gate", name = "supplier_guard", unset = { "name" } }"#, "identifies the prototype"),
        (r#"data:modify { type = "gate", name = "supplier_guard", after = "x" }"#, "places a new prototype"),
        (r#"data:remove { type = "gate", name = "supplier_guard", chance = 1 }"#, "`chance`"),
    ] {
        let error = error_of(change);
        assert!(error.contains(named), "{named}: {error}");
        assert!(error.contains("change.luau"), "the file is named: {error}");
    }
}

#[test]
fn a_prototype_declared_twice_names_both_files() {
    let error = error_of(r#"data:extend { { type = "script", name = "walk", run = function(a) end } }"#);
    assert!(error.contains("`walk` is declared twice") && error.contains("first in base.luau"), "{error}");
    assert!(error.contains("again in change.luau"), "{error}");
}

#[test]
fn a_prototype_in_error_names_the_file_that_declared_it() {
    let error =
        error_of(r#"data:extend { { type = "gate", name = "g", chance = 2, layer = "original", source = "x" } }"#);
    assert!(error.contains("not in 0..=1") && error.contains("declared in change.luau"), "{error}");
}
