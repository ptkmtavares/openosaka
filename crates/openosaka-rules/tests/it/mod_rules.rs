//! A session's rules with mods: their files run after the game's, may touch only the types open to mods, and a mod that
//! breaks the rules is named.
use openosaka_content::{ModRules, RuleFile};
use openosaka_rules::stage::Operation;
use openosaka_rules::{Difference, ModRulesError, Ruleset, diff};

fn mod_rules(id: &str, files: &[(&str, &str)]) -> ModRules {
    ModRules {
        id: id.to_owned(),
        files: files
            .iter()
            .map(|(name, source)| RuleFile { name: format!("{id}/{name}.luau"), source: (*source).to_owned() })
            .collect(),
    }
}

fn gate_of(ruleset: &Ruleset, name: &str) -> Option<f64> {
    ruleset.rules().expect("the rules load").gate(name)
}

fn refusal(mods: &[ModRules]) -> ModRulesError {
    Ruleset::with_mods(mods).expect_err("the mods break the rules")
}

#[test]
fn a_mod_changes_adds_and_removes_gates() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "tuner",
        &[(
            "gates",
            r#"
            data:modify { type = "gate", name = "dance_monkey", chance = 0.75 }
            data:extend { { type = "gate", name = "tuner_extra", chance = 0.25, layer = "original", source = "A new draw." } }
            data:remove { type = "gate", name = "milk_split" }
            "#,
        )],
    )])
    .expect("the rules load");
    assert_eq!(gate_of(&ruleset, "dance_monkey"), Some(0.75));
    assert_eq!(gate_of(&ruleset, "tuner_extra"), Some(0.25));
    assert_eq!(gate_of(&ruleset, "milk_split"), None);
    assert_eq!(gate_of(Ruleset::builtin(), "dance_monkey"), Some(0.2f32 as f64), "the built-in rules do not change");
}

#[test]
fn a_mod_sees_what_the_mods_before_it_declared() {
    let first = mod_rules(
        "first",
        &[(
            "gates",
            r#"data:extend { { type = "gate", name = "shared", chance = 0.1, layer = "original", source = "First." } }"#,
        )],
    );
    let second = mod_rules("second", &[("gates", r#"data:modify { type = "gate", name = "shared", chance = 0.9 }"#)]);
    let ruleset = Ruleset::with_mods(&[first.clone(), second.clone()]).expect("the rules load");
    assert_eq!(gate_of(&ruleset, "shared"), Some(f64::from(0.9f32)));
    let error = refusal(&[second, first]);
    assert_eq!(error.mod_id(), Some("second"), "{error}");
    assert!(error.to_string().contains("no gate `shared` is declared"), "{error}");
}

#[test]
fn the_files_of_a_mod_run_in_the_order_given() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "ordered",
        &[
            (
                "a",
                r#"data:extend { { type = "gate", name = "late", chance = 0.1, layer = "original", source = "A." } }"#,
            ),
            ("b", r#"data:modify { type = "gate", name = "late", chance = 0.2 }"#),
        ],
    )])
    .expect("the rules load");
    assert_eq!(gate_of(&ruleset, "late"), Some(f64::from(0.2f32)));
}

#[test]
fn a_mod_cannot_touch_a_type_that_is_not_open_to_mods() {
    for call in [
        r#"data:modify { type = "item_model", name = "anything", element = "x" }"#,
        r#"data:remove { type = "shop_card", name = "anything" }"#,
        r#"data:extend { { type = "model_set", name = "anything" } }"#,
    ] {
        let error = refusal(&[mod_rules("sneaky", &[("rules", call)])]);
        assert_eq!(error.mod_id(), Some("sneaky"), "{call}");
        let message = error.to_string();
        assert!(message.contains("is not open to mods"), "{call}: {message}");
        assert!(message.contains("sneaky/rules.luau"), "{call}: {message}");
    }
}

#[test]
fn the_first_mod_that_breaks_the_rules_is_named_and_the_others_still_load() {
    let good = mod_rules(
        "good",
        &[(
            "gates",
            r#"data:extend { { type = "gate", name = "good_gate", chance = 0.5, layer = "original", source = "Ok." } }"#,
        )],
    );
    let broken = mod_rules(
        "broken",
        &[("gates", r#"data:modify { type = "gate", name = "nobody_declared_this", chance = 1 }"#)],
    );
    let later = mod_rules("later", &[("gates", r#"data:modify { type = "gate", name = "good_gate", chance = 0.6 }"#)]);
    let error = refusal(&[good.clone(), broken.clone(), later.clone()]);
    assert_eq!(error.mod_id(), Some("broken"), "{error}");
    assert!(error.to_string().contains("nobody_declared_this"), "{error}");
    let ruleset = Ruleset::with_mods(&[good, later]).expect("the rules without the broken mod load");
    assert_eq!(gate_of(&ruleset, "good_gate"), Some(f64::from(0.6f32)));
}

#[test]
fn a_mod_that_removes_what_the_game_reads_is_named() {
    let error = refusal(&[mod_rules("hollow", &[("rules", r#"data:remove { type = "choice", name = "fallback" }"#)])]);
    assert_eq!(error.mod_id(), Some("hollow"), "{error}");
    assert!(error.to_string().contains("fallback"), "{error}");
}

#[test]
fn a_syntax_error_and_a_runaway_loop_are_a_mods_error() {
    for source in ["data:extend {", "while true do end"] {
        let error = refusal(&[mod_rules("bad", &[("rules", source)])]);
        assert_eq!(error.mod_id(), Some("bad"), "{source}");
    }
}

#[test]
fn the_calls_of_the_mods_are_recorded_and_the_games_own_are_not() {
    let ruleset = Ruleset::with_mods(&[
        mod_rules("a", &[("gates", r#"data:modify { type = "gate", name = "dance_monkey", chance = 0.5 }"#)]),
        mod_rules("b", &[("gates", r#"data:remove { type = "gate", name = "dance_monkey" }"#)]),
    ])
    .expect("the rules load");
    let touches: Vec<_> = ruleset
        .touches()
        .iter()
        .map(|touch| (touch.owner.as_str(), touch.operation, touch.kind.as_str(), touch.name.as_str()))
        .collect();
    assert_eq!(
        touches,
        [("a", Operation::Modify, "gate", "dance_monkey"), ("b", Operation::Remove, "gate", "dance_monkey")]
    );
    assert!(Ruleset::builtin().touches().is_empty());
}

#[test]
fn the_diff_against_the_built_in_rules_names_what_a_mod_did() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "tuner",
        &[(
            "tune",
            r#"
            data:modify { type = "gate", name = "dance_monkey", chance = 0.75 }
            data:modify { type = "choice_record", name = "fallback_chair", when = function(f) return true end }
            data:extend { { type = "gate", name = "tuner_extra", chance = 0.25, layer = "original", source = "A new draw." } }
            data:remove { type = "gate", name = "milk_split" }
            "#,
        )],
    )])
    .expect("the rules load");
    let differences =
        diff(&Ruleset::builtin().prototypes().unwrap(), &ruleset.prototypes().unwrap(), ruleset.touches());
    let removed = differences.iter().any(|d| matches!(d, Difference::Removed(view) if view.name == "milk_split"));
    let added = differences.iter().any(
        |d| matches!(d, Difference::Added(view) if view.name == "tuner_extra" && view.origin == "tuner/tune.luau"),
    );
    let chance = differences.iter().any(|d| matches!(d, Difference::Changed { name, fields, .. }
        if name == "dance_monkey" && fields.iter().any(|(field, _, after)| field == "chance" && after.as_deref() == Some("0.75"))));
    let function = differences.iter().any(|d| {
        matches!(d, Difference::Changed { name, functions, .. }
        if name == "fallback_chair" && *functions == [("when".to_owned(), "tuner".to_owned())])
    });
    assert!(removed && added && chance && function, "{differences:?}");
    assert_eq!(differences.len(), 4, "{differences:?}");
    assert!(diff(&Ruleset::builtin().prototypes().unwrap(), &Ruleset::builtin().prototypes().unwrap(), &[]).is_empty());
}

fn item_price(ruleset: &Ruleset, name: &str) -> Option<u32> {
    ruleset.tables().items.iter().find(|item| item.name == name).map(|item| item.price)
}

#[test]
fn a_mod_adds_changes_and_removes_items_and_the_items_stay_in_key_order() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "shopkeeper",
        &[(
            "items",
            r#"
            data:extend {
              { type = "item", name = "zzCap", class = "accessory", price = 100 },
              { type = "accessory", name = "zzCap", node = "cap_Mugiwara", bucket = 0 },
              { type = "item", name = "aaCoupon", class = "room", price = 5 },
              { type = "item", name = "dressUp", class = "clothing", price = 700 },
              { type = "garment", name = "dressUp", ordinary_excluded = false, node = "miniSkirt", alternative = 0,
                pairs = { { "miniSkirt_m4", "clothHatan.tga" } } },
            }
            data:modify { type = "item", name = "milk", price = 9 }
            data:remove { type = "item", name = "furin" }
            data:modify { type = "shop", name = "shop", close_after_ms = 3500 }
            data:modify { type = "ending", name = "ending", roll_speed = 2 }
            "#,
        )],
    )])
    .expect("the rules load");
    let tables = ruleset.tables();
    assert_eq!(item_price(&ruleset, "milk"), Some(9));
    assert_eq!(item_price(&ruleset, "furin"), None);
    assert_eq!(item_price(&ruleset, "zzCap"), Some(100));
    assert!(tables.items.windows(2).all(|pair| pair[0].name.as_bytes() < pair[1].name.as_bytes()));
    assert_eq!(tables.items.first().map(|item| item.name.as_str()), Some("aaCoupon"));
    assert_eq!(tables.garments.last().map(|garment| garment.name.as_str()), Some("dressUp"));
    assert_eq!(tables.shop().close_after_ms, 3500.0);
    assert_eq!(tables.ending().roll_speed, 2.0);
    assert_eq!(item_price(Ruleset::builtin(), "milk"), Some(450), "the built-in rules do not change");
}

#[test]
fn a_mod_cannot_take_away_what_the_game_reads_by_name() {
    for (source, named) in [
        (r#"data:remove { type = "item", name = "door" }"#, "the item `door` is missing"),
        (r#"data:remove { type = "item", name = "ending" }"#, "the item `ending` is missing"),
        (r#"data:modify { type = "item", name = "ending", class = "room" }"#, "not of the class"),
        (r#"data:modify { type = "item", name = "kotatsu", class = "clothing" }"#, "is not for a room item"),
        (r#"data:modify { type = "item", name = "chiyoMimi", class = "room" }"#, "not an item of the class accessory"),
        (
            r#"data:extend { { type = "item", name = "second", class = "ending", price = 0 } }"#,
            "which only the item `ending` is",
        ),
        (
            r#"data:extend { { type = "item", name = "bare", class = "clothing", price = 1 } }"#,
            "the clothing item `bare` has no garment",
        ),
        (r#"data:remove { type = "garment", name = "swim" }"#, "the clothing item `swim` has no garment"),
        (
            r#"data:extend { { type = "item", name = "capless", class = "accessory", price = 1 } }"#,
            "no accessory prototype",
        ),
        (r#"data:remove { type = "shop", name = "shop" }"#, "the shop is missing"),
        (r#"data:modify { type = "shop", name = "shop", countdown_rate = 0 }"#, "above zero"),
        (r#"data:modify { type = "shop", name = "shop", spin = 1 }"#, "is not a field here"),
        (r#"data:modify { type = "ending", name = "ending", camera_eye = { 0, 1 } }"#, "exactly 3"),
        (r#"data:modify { type = "alternative", name = "osaka2003E", pairs = {} }"#, "not open to mods"),
    ] {
        let error = refusal(&[mod_rules("bad", &[("bad", source)])]);
        assert_eq!(error.mod_id(), Some("bad"), "{source}: {error}");
        assert!(error.to_string().contains(named), "{source}: {error}");
    }
}

#[test]
fn a_mod_changes_the_cues_the_lighting_and_the_clock() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "ambience",
        &[(
            "world",
            r#"
            data:modify { type = "cue", name = "shop_open", key = "chime" }
            data:modify { type = "world", name = "world", start_seconds = 21600, start_ratio = 60 }
            data:modify { type = "palette", name = "noon", vectors = { { 0, 0, 0, 1 }, { 0, 0, 0, 1 }, { 0, 0, 0, 1 }, { 0, 0, 0, 1 } } }
            data:modify { type = "time_fade", name = "skyCilinderDay", materials = { "a", "b" } }
            data:remove { type = "sound_cue", name = "otamaSound" }
            data:extend { { type = "sound_cue", name = "partySound", cue = "otama" } }
            data:remove { type = "sound_element", name = "furin_root" }
            data:extend { { type = "sound_element", name = "party_root", before = "room_root" } }
            "#,
        )],
    )])
    .expect("the rules load");
    let tables = ruleset.tables();
    assert_eq!(tables.cue("shop_open").unwrap(), "chime");
    assert_eq!(tables.world().start_seconds, 21600.0);
    assert_eq!(tables.world().start_ratio, 60.0);
    assert_eq!(tables.palettes[1].name, "noon");
    assert_eq!(tables.palettes[1].vectors[0], [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(tables.fades[0].materials, ["a", "b"]);
    assert_eq!(
        tables.sound_cues.last().map(|(node, cue)| (node.as_str(), cue.as_str())),
        Some(("partySound", "otama"))
    );
    assert!(tables.sound_cues.iter().all(|(node, _)| node != "otamaSound"));
    assert_eq!(tables.sound_elements.first().map(String::as_str), Some("party_root"));
    assert!(!tables.sound_elements.iter().any(|element| element == "furin_root"));
    assert_eq!(Ruleset::builtin().tables().cue("shop_open").unwrap(), "tvJingle", "the built-in rules do not change");
}

#[test]
fn a_mod_cannot_break_what_the_clock_the_lighting_and_the_sound_walker_need() {
    for (source, named) in [
        (r#"data:modify { type = "cue", name = "doorbell", key = "nothing" }"#, "not one the content has a sound for"),
        (r#"data:extend { { type = "cue", name = "weather", key = "chime" } }"#, "raises no cue"),
        (r#"data:remove { type = "cue", name = "shop_pay" }"#, "`shop_pay` is missing"),
        (r#"data:extend { { type = "sound_cue", name = "twin", cue = "otama" } }"#, "repeats the cue key"),
        (
            r#"data:modify { type = "sound_cue", name = "otamaSound", cue = "nothing" }"#,
            "not one the content has a sound for",
        ),
        (r#"data:remove { type = "sound_element", name = "osaka_mdl_root" }"#, "osaka_mdl_root"),
        (r#"data:extend { { type = "sound_element", name = "party" } }"#, "<item>_root"),
        (r#"data:remove { type = "palette", name = "dawn" }"#, "4 palettes"),
        (
            r#"data:modify { type = "palette", name = "dawn", vectors = { { 2, 0, 0, 1 }, { 0, 0, 0, 1 }, { 0, 0, 0, 1 }, { 0, 0, 0, 1 } } }"#,
            "not in 0..=1",
        ),
        (r#"data:remove { type = "time_fade", name = "skyCilinderDay" }"#, "5 time fades"),
        (
            r#"data:modify { type = "time_fade", name = "skyCilinderNight", materials = { "skyCilinderDay_m0", "x" } }"#,
            "faded by more than one slot",
        ),
        (r#"data:modify { type = "world", name = "world", start_seconds = 90000 }"#, "not a second of the day"),
        (r#"data:modify { type = "world", name = "world", start_ratio = -1 }"#, "not a rate"),
        (r#"data:remove { type = "world", name = "world" }"#, "the world is missing"),
    ] {
        let error = refusal(&[mod_rules("bad", &[("bad", source)])]);
        assert_eq!(error.mod_id(), Some("bad"), "{source}: {error}");
        assert!(error.to_string().contains(named), "{source}: {error}");
    }
}
