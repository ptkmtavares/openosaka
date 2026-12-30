//! A session's rules with mods: their files run after the game's, may touch only the types open to mods, and a mod that
//! breaks the rules is named.
use openosaka_content::{ModRules, RuleFile};
use openosaka_rules::stage::Operation;
use openosaka_rules::tables::{BalloonStyle, ShopCardFace, SpeechFace};
use openosaka_rules::{Difference, ModRulesError, Ruleset, diff};

fn mod_rules(id: &str, files: &[(&str, &str)]) -> ModRules {
    ModRules {
        id: id.to_owned(),
        files: files
            .iter()
            .map(|(name, source)| RuleFile { name: format!("{id}/{name}.luau"), source: (*source).to_owned() })
            .collect(),
        ..ModRules::default()
    }
}

fn gate_of(ruleset: &Ruleset, name: &str) -> Option<f64> {
    ruleset.rules().expect("the rules load").gate(name)
}

fn refusal(mods: &[ModRules]) -> ModRulesError {
    Ruleset::with_mods(mods).expect_err("the mods break the rules")
}

/// A mod whose items the save could not hold is refused when the rules load, naming the rule.
#[test]
fn items_the_save_cannot_hold_are_refused() {
    let item =
        |name: &str| format!("data:extend {{ {{ type = \"item\", name = \"{name}\", class = \"room\", price = 1 }} }}");
    let long = "x".repeat(256);
    for name in ["\u{304a}\u{5b88}\u{308a}", "tab\\there", &long] {
        let error = refusal(&[mod_rules("charm", &[("items", &item(name))])]);
        assert_eq!(error.mod_id(), Some("charm"), "{name}");
        assert!(error.to_string().contains("printable ASCII"), "{name}: {error}");
    }
    Ruleset::with_mods(&[mod_rules("charm", &[("items", &item(&"x".repeat(255)))])]).expect("255 bytes fit");

    let base = Ruleset::builtin().tables().items.len();
    let many = |count: usize| {
        let items: String = (0..count)
            .map(|index| format!("{{ type = \"item\", name = \"c{index}\", class = \"room\", price = 1 }},"))
            .collect();
        mod_rules("charm", &[("items", &format!("data:extend {{ {items} }}"))])
    };
    Ruleset::with_mods(&[many(255 - base)]).expect("255 items fit");
    let error = refusal(&[many(256 - base)]);
    assert_eq!(error.mod_id(), Some("charm"));
    assert!(error.to_string().contains("at most 255"), "{error}");
}

fn registry_mod(id: &str, source: &str) -> ModRules {
    mod_rules(id, &[("registries", source)])
}

#[test]
fn api4_registries_compose_and_allow_unused_entries_to_be_removed() {
    let first = registry_mod(
        "dance",
        r#"
        data:extend {
            { type = "action", name = "dance:dance", kind = "clip", group = "dance", zero_root = false },
            { type = "face", name = "dance:smile", slot = 13, texture = "SMILE" },
            { type = "face", name = "dance:blink", slot = 21, texture = "BLINK" },
            { type = "audio_event", name = "dance:beat", sound = "beat", trigger = "action-start", action = "dance:dance" },
        }"#,
    );
    let patch = registry_mod(
        "patch",
        r#"
        data:modify { type = "action", name = "dance:dance", group = "fast-dance" }
        data:modify { type = "face", name = "dance:blink", texture = "SLOW_BLINK" }
        data:modify { type = "audio_event", name = "dance:beat", sound = "quiet-beat" }
        data:remove { type = "face", name = "dance:smile" }
        data:remove { type = "action", name = "segwayOffP03" }"#,
    );
    let mut mods = vec![first, patch];
    let checked = Ruleset::with_mods(&mods).expect("the registry edits apply");
    let tables = checked.tables();
    assert!(tables.actions.iter().any(|entry| entry.name == "dance:dance" && entry.group == "fast-dance"));
    assert!(!tables.actions.iter().any(|entry| entry.name == "segwayOffP03"));
    assert!(!tables.faces.iter().any(|face| face.slot == 13));
    assert!(
        tables.faces.iter().any(|face| face.name == "dance:blink" && face.slot == 21 && face.texture == "SLOW_BLINK")
    );
    assert_eq!(tables.audio_events[0].sound, "quiet-beat");
    mods.push(registry_mod("conflict", r#"data:remove { type = "action", name = "dance:dance" }"#));
    assert!(refusal(&mods).to_string().contains("dance:beat"));
    mods[2] = registry_mod(
        "cleanup",
        r#"
        data:remove { type = "audio_event", name = "dance:beat" }
        data:remove { type = "action", name = "dance:dance" }"#,
    );
    let checked = Ruleset::with_mods(&mods).expect("removing the last reference is allowed");
    assert!(checked.tables().audio_events.is_empty());
    assert!(!checked.tables().actions.iter().any(|entry| entry.name == "dance:dance"));
}

#[test]
fn api4_registries_refuse_ambiguous_or_required_edits() {
    for (source, expected) in [
        (r#"data:remove { type = "action", name = "stand" }"#, "still used"),
        (r#"data:remove { type = "face", name = "face_1" }"#, "required face"),
        (
            r#"data:extend { { type = "action", name = "other:dance", kind = "clip", group = "d", zero_root = false } }"#,
            "bad:<slug>",
        ),
        (r#"data:extend { { type = "face", name = "bad:smile", slot = 1, texture = "SMILE" } }"#, "declared twice"),
        (
            r#"data:extend { { type = "gate", name = "odds", chance = 0.5, layer = "original", source = "x" } }"#,
            "bad:<slug>",
        ),
        (r#"data:extend { { type = "script", name = "other:run", run = function(a) end } }"#, "bad:<slug>"),
        (r#"data:extend { { type = "command", name = "bad:run" } }"#, "not open to mods"),
    ] {
        let error = refusal(&[registry_mod("bad", source)]);
        assert!(error.to_string().contains(expected), "{error}");
    }
}

/// The events of an action are checked as it is declared, and a change of them blames the mod that made it.
#[test]
fn the_events_of_an_action_are_checked() {
    let action = |events: &str| {
        registry_mod(
            "dance",
            &format!(
                r#"data:extend {{
                  {{ type = "audio_event", name = "dance:beat", sound = "beat", trigger = "manual" }},
                  {{ type = "action", name = "dance:dance", kind = "clip", group = "d", zero_root = false,
                    events = {{ {events} }} }} }}"#
            ),
        )
    };
    let good = action(r#"{ frame = 9, sound = "dance:beat" }, { frame = 4, run = function(a) end }"#);
    let ruleset = Ruleset::with_mods(std::slice::from_ref(&good)).expect("the events load");
    let frames: Vec<u32> = ruleset.timed_frames().map(|timed| timed.frame).collect();
    assert_eq!(frames, [4, 9]);
    for (events, expected) in [
        (r#"{ frame = 0, sound = "dance:beat" }"#, "must be positive"),
        (r#"{ frame = 4 }"#, "either `sound` or `run`"),
        (r#"{ frame = 4, sound = "dance:beat", run = function(a) end }"#, "either `sound` or `run`"),
        (r#"{ frame = 4, sound = "dance:baet" }"#, "`dance:baet`, which is no `audio_event`"),
        (r#"{ frame = 4, script = "dance:x" }"#, "script"),
    ] {
        let error = refusal(&[action(events)]).to_string();
        assert!(error.contains(expected), "{events}: {error}");
    }
    let walk = r#"data:extend { { type = "action", name = "bad:walk", kind = "walk", group = "d", rate = 1,
        events = { { frame = 4, run = function(a) end } } } }"#;
    assert!(refusal(&[registry_mod("bad", walk)]).to_string().contains("events"));
    let change = r#"data:modify { type = "action", name = "dance:dance", events = { { frame = 4 } } }"#;
    assert_eq!(refusal(&[good, registry_mod("patch", change)]).mod_id(), Some("patch"));
}

/// A key written out in a call on the facts is checked when the rules load, though the function has not run.
#[test]
fn a_misspelled_key_of_a_fact_is_refused_when_the_rules_load() {
    let choice = |when: &str| {
        format!(
            "data:modify {{ type = \"choice_record\", name = \"fallback_chair\",\n  when = function(f) return {when} end }}"
        )
    };
    for (call, what) in [
        ("f.active(\"kotastu\")", "item"),
        ("f.latest_is(\"dnace\")", "script"),
        ("f.repetition \"dnace\" > 0", "script"),
        ("f.repeated(\"dnace\", 2) > 0", "script"),
    ] {
        let error = refusal(&[mod_rules("typo", &[("choices", &choice(call))])]);
        assert_eq!(error.mod_id(), Some("typo"), "{call}");
        let message = error.to_string();
        assert!(message.contains("typo/choices.luau:2: `f."), "{call}: {message}");
        assert!(message.contains(&format!("names no {what}")), "{call}: {message}");
    }
    // An item a mod removed is still a name, and nobody owns it.
    let removes = mod_rules("less", &[("items", "data:remove { type = \"item\", name = \"furin\" }")]);
    let asks = mod_rules("asks", &[("choices", &choice("f.active(\"furin\") or f.latest_is(\"dance\")"))]);
    Ruleset::with_mods(&[removes, asks]).expect("known keys load");
    // A function of the mod's own is not a function of the facts, whatever its parameter is called.
    let helper = "local function mine(f) return f.active(\"own\") end local x = { active = function() return 1 end }";
    Ruleset::with_mods(&[mod_rules("own", &[("helpers", helper)])]).expect("a mod's own `f` is its own");
}

/// A prototype a later file removed and declared again is that file's, whatever an earlier one did to the old one.
#[test]
fn an_error_points_at_the_last_file_that_touched_the_prototype() {
    let first = ("10", r#"data:modify { type = "item", name = "milk", price = 2 }"#);
    let second = (
        "20",
        r#"data:remove { type = "item", name = "milk" }
           data:extend { { type = "item", name = "milk", class = "food", price = -1 } }"#,
    );
    let error = refusal(&[mod_rules("w", &[first, second])]).to_string();
    assert!(error.contains("w/20.luau") && !error.contains("w/10.luau"), "{error}");
}

/// A declaration the game would never consume is refused, naming the mod's file and the field.
#[test]
fn a_declaration_nothing_consumes_is_refused() {
    for (source, named) in [
        (
            r#"data:extend { { type = "item", name = "cape", class = "accessory", price = 1 },
                             { type = "accessory", name = "cape", node = "cap_Mugiwara", bucket = 4 } }"#,
            "`bucket` 4",
        ),
        (r#"data:modify { type = "accessory", name = "greenCap", bucket = 4 }"#, "`bucket` 4"),
        (
            r#"data:extend { { type = "choice", name = "idle:pick", source = "x" },
                             { type = "choice_stage", name = "idle:only", choice = "idle:pick" },
                             { type = "choice_record", name = "idle:stand", stage = "idle:only", key = "stand", weight = 1 } }"#,
            "nothing picks from it",
        ),
        (
            r#"data:extend { { type = "replace", name = "idle:swap", group = "first_supplier", from = "eat", to = "change" } }"#,
            "`group` is `first_supplier`",
        ),
    ] {
        let error = refusal(&[mod_rules("idle", &[("rules", source)])]);
        assert_eq!(error.mod_id(), Some("idle"), "{source}: {error}");
        let message = error.to_string();
        assert!(message.contains(named), "{source}: {message}");
        assert!(message.contains("in idle/rules.luau"), "{source}: {message}");
    }
}

/// What a prop says of its own clips has to make sense before one of them is read.
#[test]
fn a_prop_that_could_not_play_its_clips_is_refused() {
    let prop = |clips: &str| {
        format!(
            r#"data:extend {{ {{ type = "prop", name = "fair:lamp", model = "LAMP", element = "lamp_root", {clips} }} }}"#
        )
    };
    let fine = prop(r#"clip = "hang", loop_from = 30, leave = "go", moves = { "jump", "spin" }"#);
    let ruleset = Ruleset::with_mods(&[mod_rules("fair", &[("rules", &fine)])]).expect("the rules load");
    let lamp = &ruleset.tables().catalog.props[0];
    assert_eq!(lamp.clips().collect::<Vec<_>>(), ["hang", "go", "jump", "spin"]);
    assert_eq!((lamp.leave_place(), lamp.first_move()), (Some(1), 2));

    for (clips, named) in [
        ("loop_from = 30", "`loop_from` is a frame of `clip`"),
        (r#"moves = { "jump", "jump" }"#, "`moves` names `jump` twice"),
        (r#"clip = "hang", loop_from = -1"#, "loop_from"),
        (r#"moves = "jump""#, "moves"),
    ] {
        let error = refusal(&[mod_rules("fair", &[("rules", &prop(clips))])]).to_string();
        assert!(error.contains(named), "{clips}: {error}");
    }
}

/// A reaction that could never run is refused with its mod: an unknown event, script, action or item.
#[test]
fn a_reaction_that_names_nothing_is_refused() {
    for (fields, named) in [
        (r#"trigger = "manual", script = "eat""#, "unknown reaction trigger `manual`"),
        (r#"trigger = "action-start", action = "stand", script = "react:gone""#, "unavailable script `react:gone`"),
        (r#"trigger = "action-start", action = "fly", script = "eat""#, "unavailable action `fly`"),
        (r#"trigger = "shop-purchase", item = "cape", script = "eat""#, "unavailable item `cape`"),
        (r#"trigger = "item-shown", item = "greenCap", script = "eat""#, "unavailable item `greenCap`"),
        (r#"trigger = "item-shown", action = "stand", script = "eat""#, "`action` is not a field here"),
        (r#"trigger = "item-shown", item = "furin", node = "tvRoot", script = "eat""#, "`node` is not a field here"),
        (r#"trigger = "poke", node = "", script = "eat""#, "`node` is empty"),
    ] {
        let source = format!(r#"data:extend {{ {{ type = "reaction", name = "react:one", {fields} }} }}"#);
        let error = refusal(&[mod_rules("react", &[("rules", &source)])]);
        assert_eq!(error.mod_id(), Some("react"), "{fields}: {error}");
        assert!(error.to_string().contains(named), "{fields}: {error}");
    }
}

/// Choices that pick from each other, or from one nobody declared, would have no answer: the mod is refused.
#[test]
fn a_record_picks_from_a_declared_choice_without_a_loop() {
    let choice = |name: &str, next: &str| {
        format!(
            r#"data:extend {{ {{ type = "choice", name = "loop:{name}", source = "x" }},
                {{ type = "choice_stage", name = "loop:{name}_only", choice = "loop:{name}" }},
                {{ type = "choice_record", name = "loop:{name}_stand", stage = "loop:{name}_only", key = "stand", weight = 1 }},
                {{ type = "choice_record", name = "loop:{name}_on", stage = "loop:{name}_only", choice = "{next}", weight = 1 }} }}"#
        )
    };
    let entry = r#"data:extend { { type = "choice_record", name = "loop:in", stage = "supplier_awake_main", choice = "loop:a", weight = 1 } }"#;
    for (inner, named) in
        [(choice("b", "loop:a"), "pick from each other"), (choice("b", "loop:nowhere"), "`loop:nowhere`, which is not")]
    {
        let source = [entry, &choice("a", "loop:b"), &inner].join("\n");
        let error = refusal(&[mod_rules("loop", &[("rules", &source)])]);
        assert_eq!(error.mod_id(), Some("loop"), "{error}");
        assert!(error.to_string().contains(named), "{error}");
    }
}

#[test]
fn faces_without_a_slot_take_the_free_ones_in_load_order() {
    let face = |name: &str, slot: &str| {
        format!("data:extend {{ {{ type = \"face\", name = \"{name}\", {slot} texture = \"SMILE\" }} }}")
    };
    let mods = [
        mod_rules("one", &[("faces", &face("one:smile", ""))]),
        mod_rules("two", &[("faces", &face("two:frown", ""))]),
        mod_rules("pinned", &[("faces", &face("pinned:wink", "slot = 13,"))]),
    ];
    let ruleset = Ruleset::with_mods(&mods).expect("the faces coexist");
    let rules = ruleset.rules().expect("the rules load");
    let slot = |name: &str| ruleset.tables().faces.iter().find(|face| face.name == name).map(|face| face.slot);
    for (name, expected) in [("one:smile", 14), ("two:frown", 15), ("pinned:wink", 13)] {
        assert_eq!(slot(name), Some(expected), "{name}");
        assert_eq!(rules.face_slot(name), Some(expected), "{name}");
    }
}

#[test]
fn a_mod_changes_adds_and_removes_gates() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "tuner",
        &[(
            "gates",
            r#"
            data:modify { type = "gate", name = "dance_monkey", chance = 0.75 }
            data:extend { { type = "gate", name = "tuner:extra", chance = 0.25, layer = "original", source = "A new draw." } }
            data:extend { { type = "gate", name = "tuner:gone", chance = 0.5, layer = "original", source = "Short lived." } }
            data:remove { type = "gate", name = "tuner:gone" }
            "#,
        )],
    )])
    .expect("the rules load");
    assert_eq!(gate_of(&ruleset, "dance_monkey"), Some(0.75));
    assert_eq!(gate_of(&ruleset, "tuner:extra"), Some(0.25));
    assert_eq!(gate_of(&ruleset, "tuner:gone"), None);
    assert_eq!(gate_of(Ruleset::builtin(), "dance_monkey"), Some(0.2f32 as f64), "the built-in rules do not change");
}

#[test]
fn a_mod_sees_what_the_mods_before_it_declared() {
    let first = mod_rules(
        "first",
        &[(
            "gates",
            r#"data:extend { { type = "gate", name = "first:shared", chance = 0.1, layer = "original", source = "First." } }"#,
        )],
    );
    let second =
        mod_rules("second", &[("gates", r#"data:modify { type = "gate", name = "first:shared", chance = 0.9 }"#)]);
    let ruleset = Ruleset::with_mods(&[first.clone(), second.clone()]).expect("the rules load");
    assert_eq!(gate_of(&ruleset, "first:shared"), Some(f64::from(0.9f32)));
    let error = refusal(&[second, first]);
    assert_eq!(error.mod_id(), Some("second"), "{error}");
    assert!(error.to_string().contains("no gate `first:shared` is declared"), "{error}");
}

#[test]
fn the_files_of_a_mod_run_in_the_order_given() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "ordered",
        &[
            (
                "a",
                r#"data:extend { { type = "gate", name = "ordered:late", chance = 0.1, layer = "original", source = "A." } }"#,
            ),
            ("b", r#"data:modify { type = "gate", name = "ordered:late", chance = 0.2 }"#),
        ],
    )])
    .expect("the rules load");
    assert_eq!(gate_of(&ruleset, "ordered:late"), Some(f64::from(0.2f32)));
}

#[test]
fn a_mod_cannot_touch_a_type_that_is_not_open_to_mods() {
    for call in [
        r#"data:modify { type = "model_set", name = "autonomous", models = { "X" } }"#,
        r#"data:remove { type = "model_role", name = "tv" }"#,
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
            r#"data:extend { { type = "gate", name = "good:gate", chance = 0.5, layer = "original", source = "Ok." } }"#,
        )],
    );
    let broken = mod_rules(
        "broken",
        &[("gates", r#"data:modify { type = "gate", name = "nobody_declared_this", chance = 1 }"#)],
    );
    let later = mod_rules("later", &[("gates", r#"data:modify { type = "gate", name = "good:gate", chance = 0.6 }"#)]);
    let error = refusal(&[good.clone(), broken.clone(), later.clone()]);
    assert_eq!(error.mod_id(), Some("broken"), "{error}");
    assert!(error.to_string().contains("nobody_declared_this"), "{error}");
    let ruleset = Ruleset::with_mods(&[good, later]).expect("the rules without the broken mod load");
    assert_eq!(gate_of(&ruleset, "good:gate"), Some(f64::from(0.6f32)));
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
        mod_rules(
            "a",
            &[(
                "gates",
                r#"data:modify { type = "gate", name = "dance_monkey", chance = 0.5 }
                   data:extend { { type = "gate", name = "a:temporary", chance = 0.5, layer = "original", source = "A." } }"#,
            )],
        ),
        mod_rules("b", &[("gates", r#"data:remove { type = "gate", name = "a:temporary" }"#)]),
    ])
    .expect("the rules load");
    let touches: Vec<_> = ruleset
        .touches()
        .iter()
        .map(|touch| (touch.owner.as_str(), touch.operation, touch.kind.as_str(), touch.name.as_str()))
        .collect();
    assert_eq!(
        touches,
        [
            ("a", Operation::Modify, "gate", "dance_monkey"),
            ("a", Operation::Add, "gate", "a:temporary"),
            ("b", Operation::Remove, "gate", "a:temporary"),
        ]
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
            data:extend { { type = "gate", name = "tuner:extra", chance = 0.25, layer = "original", source = "A new draw." } }
            data:remove { type = "item", name = "furin" }
            "#,
        )],
    )])
    .expect("the rules load");
    let differences =
        diff(&Ruleset::builtin().prototypes().unwrap(), &ruleset.prototypes().unwrap(), ruleset.touches());
    let removed = differences.iter().any(|d| matches!(d, Difference::Removed(view) if view.name == "furin"));
    let added = differences.iter().any(
        |d| matches!(d, Difference::Added(view) if view.name == "tuner:extra" && view.origin == "tuner/tune.luau"),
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

/// A body and the one garment it cannot do without.
const DOLL: &str = r#"
    data:extend { { type = "body", name = "mannequin" } }
    data:modify { type = "garment", name = "clothDefault", body = "mannequin" }
"#;

fn fitting(ruleset: &Ruleset) -> Vec<&str> {
    let tables = ruleset.tables();
    tables.garments.iter().filter(|garment| tables.fits(garment)).map(|garment| garment.name.as_str()).collect()
}

/// Whether the shop offers the item `name`, and its price.
fn offer(ruleset: &Ruleset, name: &str) -> (bool, u32) {
    let item = ruleset.tables().items.iter().find(|item| item.name == name).expect("the item is declared");
    (item.offered, item.price)
}

#[test]
fn the_last_body_declared_decides_which_garments_fit_and_are_sold() {
    assert_eq!(Ruleset::builtin().tables().body, None);
    assert_eq!(fitting(Ruleset::builtin()).len(), Ruleset::builtin().tables().garments.len());

    let doll = mod_rules("doll", &[("body", DOLL)]);
    let wardrobe = mod_rules(
        "wardrobe",
        &[(
            "clothes",
            r#"
            data:modify { type = "garment", name = "clothPink2", body = "mannequin" }
            data:extend {
                { type = "item", name = "dollHat", class = "clothing", price = 5 },
                { type = "garment", name = "dollHat", ordinary_excluded = false, alternative = 0, body = "absent" },
            }"#,
        )],
    );
    let ruleset = Ruleset::with_mods(&[doll.clone(), wardrobe.clone()]).expect("the rules load");
    assert_eq!(ruleset.tables().body.as_deref(), Some("mannequin"));
    assert_eq!(fitting(&ruleset), ["clothDefault", "clothPink2"]);
    assert_eq!(offer(&ruleset, "clothPink2"), (true, 12800));
    assert_eq!(offer(&ruleset, "swim").1, 0);
    assert!(!offer(&ruleset, "swim").0 && !offer(&ruleset, "dollHat").0);

    let puppet = mod_rules(
        "puppet",
        &[(
            "body",
            r#"
            data:extend { { type = "body", name = "puppet" } }
            data:modify { type = "garment", name = "clothDefault", body = "puppet" }"#,
        )],
    );
    let ruleset = Ruleset::with_mods(&[doll, wardrobe, puppet]).expect("the rules load");
    assert_eq!(ruleset.tables().body.as_deref(), Some("puppet"));
    assert_eq!(fitting(&ruleset), ["clothDefault"]);
}

#[test]
fn a_fallback_that_does_not_fit_is_refused_with_the_mod_that_caused_it() {
    let doll = mod_rules("doll", &[("body", DOLL)]);
    let bare = |id: &str, body: &str| {
        mod_rules(id, &[("body", &format!(r#"data:extend {{ {{ type = "body", name = "{body}" }} }}"#))])
    };
    let claim = mod_rules(
        "claim",
        &[("body", r#"data:modify { type = "garment", name = "clothDefault", body = "mannequin" }"#)],
    );
    let other = mod_rules("tuner", &[("items", r#"data:modify { type = "item", name = "milk", price = 9 }"#)]);
    for (mods, blamed, named) in [
        (vec![other, bare("doll", "mannequin")], "doll", "set `body = \"mannequin\"` on it"),
        (vec![doll, bare("puppet", "puppet")], "puppet", "set `body = \"puppet\"` on it"),
        (vec![claim], "claim", "which no `body` prototype declares"),
    ] {
        let error = refusal(&mods);
        assert_eq!(error.mod_id(), Some(blamed), "{error}");
        assert!(error.to_string().contains("clothDefault") && error.to_string().contains(named), "{error}");
    }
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
        (r#"data:remove { type = "gate", name = "milk_split" }"#, "read by the game's own rules"),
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

#[test]
fn a_mod_writes_the_lines_of_a_card() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "cards",
        &[(
            "cards",
            r#"
            data:extend {
              { type = "item", name = "toyBox", class = "room", price = 500 },
              { type = "shop_card", name = "toyBox", lines = { "おもちゃ", "ばこ" } },
            }
            "#,
        )],
    )])
    .expect("the rules load");
    let card = ruleset.tables().catalog.shop_cards.last().expect("the shop card");
    let lines = vec!["おもちゃ".to_owned(), "ばこ".to_owned()];
    assert_eq!((card.name.as_str(), &card.face), ("toyBox", &ShopCardFace::Lines(lines)));
}

/// A speech is an image or written lines in a balloon, said unless the rules say thought.
#[test]
fn a_mod_writes_the_words_of_a_speech() {
    let source = r#"data:extend {
        { type = "speech", name = "tako:yum", texture = "TAKO_YUM" },
        { type = "speech", name = "tako:hi", lines = { "Hi!", "こんにちは" } },
        { type = "speech", name = "tako:hm", lines = { "..." }, style = "think" },
    }"#;
    let ruleset = Ruleset::with_mods(&[mod_rules("tako", &[("talk", source)])]).expect("the rules load");
    let faces: Vec<_> = ruleset.tables().catalog.speeches.iter().map(|speech| speech.face.clone()).collect();
    let lines = |lines: &[&str], style| SpeechFace::Lines { lines: lines.iter().map(|&l| l.into()).collect(), style };
    assert_eq!(
        faces,
        [
            SpeechFace::Image("TAKO_YUM".into()),
            lines(&["Hi!", "こんにちは"], BalloonStyle::Say),
            lines(&["..."], BalloonStyle::Think),
        ]
    );
}

#[test]
fn a_speech_that_cannot_be_drawn_is_refused() {
    let long = "x".repeat(41);
    for (fields, named) in [
        ("", "one of them"),
        (r#"texture = "T", lines = { "a" }"#, "one of them"),
        (r#"texture = "T", style = "think""#, "`style` shapes the balloon of `lines`"),
        (r#"lines = { "a" }, style = "shout""#, "\"say\" or \"think\""),
        (r#"lines = {}"#, "1 to 3 lines"),
        (r#"lines = { "a", "b", "c", "d" }"#, "1 to 3 lines"),
        (r#"lines = { "" }"#, "1 to 40 characters"),
        (&format!(r#"lines = {{ "{long}" }}"#), "1 to 40 characters"),
        (r#"lines = { "a\tb" }"#, "without control characters"),
        (r#"lines = { "a\nb" }"#, "without control characters"),
        (r#"lines = { "hi", "雪 ☃" }"#, "has no `☃` (U+2603)"),
        (r#"lines = { "a", extra = "b" }"#, "not a position"),
    ] {
        let source = format!(r#"data:extend {{ {{ type = "speech", name = "bad:say", {fields} }} }}"#);
        let error = refusal(&[mod_rules("bad", &[("bad", &source)])]);
        assert_eq!(error.mod_id(), Some("bad"), "{fields}: {error}");
        assert!(error.to_string().contains(named), "{fields}: {error}");
    }
    // Forty characters of the widest script are a line.
    let source =
        format!(r#"data:extend {{ {{ type = "speech", name = "bad:say", lines = {{ "{}" }} }} }}"#, "漢".repeat(40));
    Ruleset::with_mods(&[mod_rules("bad", &[("bad", &source)])]).expect("forty characters fit");
}

#[test]
fn a_mod_adds_an_item_with_its_model_card_and_sprite_and_changes_the_overlay() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "toys",
        &[(
            "toys",
            r#"
            data:extend {
              { type = "item", name = "toyBox", class = "room", price = 500 },
              { type = "item_model", name = "toyBox", model = "TOYBOX", element = "toyBox_root" },
              { type = "item_handle", name = "TOYBOX", group = "toyBoxHandle" },
              { type = "shop_card", name = "toyBox", texture = "TV_ITEM_TOYBOX" },
              { type = "item", name = "toyDress", class = "clothing", price = 1 },
              { type = "garment", name = "toyDress", ordinary_excluded = false, alternative = 0 },
              { type = "clothing_sprite", name = "toyDress", sprite = "CLOTHR_TOYDRESS" },
              { type = "end_texture", name = "END_TOY" },
              { type = "end_material", name = "STAFFC", texture = "END_TOY" },
            }
            data:modify { type = "overlay_light", name = "overlay", direction = { 0, 1, 0 } }
            data:modify { type = "light_owner", name = "renderPntLightTransRoom", root_scalars = { 0, 100, 0, 0, 0, 0, 1, 1, 1 } }
            "#,
        )],
    )])
    .expect("the rules load");
    let tables = ruleset.tables();
    let catalog = &tables.catalog;
    let item = catalog.item_models.last().expect("the item model");
    assert_eq!((item.name.as_str(), item.model.as_str(), item.element.as_str()), ("toyBox", "TOYBOX", "toyBox_root"));
    let autonomous = |tables: &openosaka_rules::tables::TableDefs| {
        tables.catalog.model_sets.iter().find(|set| set.name == "autonomous").expect("the set").models.clone()
    };
    let models = autonomous(tables);
    assert_eq!(models.last().map(String::as_str), Some("TOYBOX"), "the scene loads what its items show");
    assert_eq!(models.len(), autonomous(Ruleset::builtin().tables()).len() + 1);
    assert_eq!(catalog.item_handles.last().map(|pair| pair.value.as_str()), Some("toyBoxHandle"));
    let card = catalog.shop_cards.last().expect("the shop card");
    assert_eq!((card.name.as_str(), &card.face), ("toyBox", &ShopCardFace::Image("TV_ITEM_TOYBOX".into())));
    assert_eq!(catalog.clothing_sprites.last().map(|pair| pair.value.as_str()), Some("CLOTHR_TOYDRESS"));
    assert_eq!(catalog.end_textures.last().map(String::as_str), Some("END_TOY"));
    assert!(catalog.end_materials.iter().any(|pair| pair.name == "STAFFC" && pair.value == "END_TOY"));
    assert_eq!(tables.overlay_light().direction, [0.0, 1.0, 0.0]);
    assert_eq!(tables.light_owner().root_scalars[1], 100.0);
}

#[test]
fn removing_an_item_takes_its_model_card_and_sprite_with_it() {
    let ruleset = Ruleset::with_mods(&[mod_rules(
        "tidy",
        &[(
            "tidy",
            r#"data:remove { type = "item", name = "milk" }
               data:remove { type = "item", name = "swim" }
               data:remove { type = "garment", name = "swim" }"#,
        )],
    )])
    .expect("the rules load");
    let catalog = &ruleset.tables().catalog;
    assert!(catalog.item_models.iter().all(|item| item.name != "milk"));
    assert!(catalog.shop_cards.iter().all(|card| card.name != "milk" && card.name != "swim"));
    assert!(catalog.clothing_sprites.iter().all(|sprite| sprite.name != "swim"));
}

#[test]
fn a_mod_cannot_break_what_the_scene_needs_of_its_catalogs() {
    let card = |fields: &str| format!(r#"data:extend {{ {{ type = "shop_card", name = "chair", {fields} }} }}"#);
    let toy = |model: &str, element: &str| {
        format!(
            r#"data:extend {{
                {{ type = "item", name = "toyBox", class = "room", price = 1 }},
                {{ type = "item_model", name = "toyBox", model = "{model}", element = "{element}" }},
            }}"#
        )
    };
    for (source, named) in [
        (toy("BODYBLADE", "toy_root"), "share the model"),
        (toy("bodyblade", "toy_root"), "share the model"),
        (toy("TSU_HANTV", "toy_root"), "uses for something else"),
        (toy("OSAKA", "toy_root"), "uses for something else"),
        (toy("CLOTH", "toy_root"), "uses for something else"),
        (toy("TOYBOX", "door_root"), "share the element"),
        (toy("TOYBOX", "room_root"), "taken by the scene"),
        (toy("TOYBOX", "renderPntLightTransRoom"), "taken by the scene"),
        (toy("", "toy_root"), "names a model and an element"),
        (
            r#"data:extend { { type = "item_model", name = "clothDefault", model = "M", element = "e" } }"#.to_owned(),
            "not for a room item receiver",
        ),
        (
            r#"data:extend { { type = "item_handle", name = "NOBODY", group = "g" } }"#.to_owned(),
            "not the model of an item",
        ),
        (
            r#"data:extend { { type = "clothing_sprite", name = "chair", sprite = "S" } }"#.to_owned(),
            "not for a clothing receiver",
        ),
        (r#"data:extend { { type = "shop_card", name = "nothing", texture = "T" } }"#.to_owned(), "not for a receiver"),
        (r#"data:modify { type = "item", name = "ending", start = true }"#.to_owned(), "not for the ending"),
        (card(r#""#), "one of them"),
        (card(r#"texture = "T", lines = { "a" }"#), "one of them"),
        (card(r#"lines = {}"#), "1 or 2 lines"),
        (card(r#"lines = { "a", "b", "c" }"#), "1 or 2 lines"),
        (card(r#"lines = { "a", extra = "b" }"#), "not a position"),
        (card(r#"lines = { "" }"#), "1 to 32 characters"),
        (card(r#"lines = { "123456789012345678901234567890123" }"#), "1 to 32 characters"),
        (
            r#"data:extend { { type = "end_material", name = "x", texture = "END_NONE" } }"#.to_owned(),
            "not an end image",
        ),
        (r#"data:remove { type = "end_texture", name = "END_STAFF1" }"#.to_owned(), "not an end image"),
        (
            r#"data:extend { { type = "light_owner", name = "other", root_scalars = { 0, 0, 0, 0, 0, 0, 1, 1, 1 } } }"#
                .to_owned(),
            "is named",
        ),
        (r#"data:modify { type = "overlay_light", name = "overlay", ambient = { 0, 0, 0 } }"#.to_owned(), "exactly 4"),
    ] {
        let error = refusal(&[mod_rules("bad", &[("bad", &source)])]);
        assert_eq!(error.mod_id(), Some("bad"), "{source}: {error}");
        assert!(error.to_string().contains(named), "{source}: {error}");
    }
}

/// A mod reads what another exports only when its manifest requires that one, and cannot change it.
#[test]
fn a_mod_reads_the_exports_of_a_mod_it_requires() {
    let library = mod_rules(
        "library",
        &[(
            "a",
            r#"
            local made = 0
            function exports.pose(name, group)
              made += 1
              data:extend { { type = "action", name = name, kind = "clip", group = group, zero_root = false } }
              return made
            end
            exports.spots = { near = { 1, 2 } }
            exports.spots.self = exports.spots
            exports.lamp = { type = "item", name = "libraryLamp", class = "room", price = 5 }
            data:extend { exports.lamp }
            exports.template = { type = "item", name = "readerLamp", class = "room", price = 7 }"#,
        )],
    );
    let load = |requires: &[&str], source: &str| {
        let reader = ModRules {
            requires: requires.iter().map(|&id| id.to_owned()).collect(),
            ..mod_rules("reader", &[("a", source)])
        };
        Ruleset::with_mods(&[library.clone(), reader])
    };
    let used = r#"local library = require("library")
        library.pose("reader:wave", "osakaStand01")
        assert(library.spots.near[2] == 2 and library.spots.self == library.spots)
        assert(require("library") == library and library.lamp.price == 5)
        data:modify { type = "item", name = "libraryLamp", price = 6 }
        data:extend { library.template }
        data:modify { type = "item", name = "readerLamp", price = 8 }"#;
    let ruleset = load(&["library"], used).expect("the exports are read");
    // What a mod exports and declares stays a rule others can change.
    let price = |name: &str| ruleset.tables().items.iter().find(|item| item.name == name).map(|item| item.price);
    assert_eq!([price("libraryLamp"), price("readerLamp")], [Some(6), Some(8)]);
    assert!(ruleset.tables().actions.iter().any(|action| action.name == "reader:wave"));
    for (requires, source, expected) in [
        (&[][..], used, "does not require `library`"),
        (&["library"], r#"require("library").pose = nil"#, "readonly"),
        (&["library"], r#"require("library").spots.near[1] = 5"#, "readonly"),
        (&["library", "absent"], r#"require("absent")"#, "exports nothing"),
        (&["library"], r#"require("library").pose("library:wave", "osakaStand01")"#, "reader:<slug>"),
    ] {
        let error = load(requires, source).expect_err(source);
        assert_eq!(error.mod_id(), Some("reader"), "{source}");
        assert!(error.to_string().contains(expected), "{source}: {error}");
    }
}

/// The table `places` holds the spots of the mod's `places.toml`, and a name it lacks is an error.
#[test]
fn the_rules_read_the_places_of_their_mod() {
    let load = |source: &str| {
        let places = openosaka_content::Places::parse("[tree]\nposition = [-350, 0, 190]\nheading = 60").unwrap();
        Ruleset::with_mods(&[ModRules { places, ..mod_rules("grove", &[("a", source)]) }])
    };
    load("local p = places.tree assert(p.x == -350 and p.y == 0 and p.z == 190 and p.heading == 60)").unwrap();
    for (source, expected) in [
        ("local p = places.bush", "names no place `bush`"),
        ("local p = places.tree.w", "no `w`"),
        ("places.tree.x = 1", "readonly"),
    ] {
        let error = load(source).expect_err(source).to_string();
        assert!(error.contains(expected), "{source}: {error}");
    }
}
