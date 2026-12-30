//! A mod's reactions in the imported world.
use std::collections::BTreeMap;

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, EventKind, PokeTarget, Session, SessionConfig, Timing};

use super::rules_mod;

/// The content with one installed mod whose rule file is `rules`.
fn with_mod(scratch: &std::path::Path, id: &str, rules: &str) -> ContentStore {
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = rules_mod(&scratch.join("build"), id, "reactions", rules);
    modpack::add(&content, &mods, &source).expect("install the mod");
    ContentStore::open_with_mods(&content, &mods).expect("open the content with the mod")
}

const UNBOX: &str = r#"data:extend {
  { type = "script", name = "unbox:open", run = function(a) a.emit("face", 0, 4, 2000); a.emit("stand", "2000t") end },
  { type = "reaction", name = "unbox:parcel", trigger = "shop-purchase", item = "greenCap", script = "unbox:open" },
}"#;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_purchase_is_reacted_to_when_the_shop_closes() {
    let scratch = openosaka_testkit::Scratch::new("reaction-purchase");
    let store = with_mod(scratch.as_ref(), "unbox", UNBOX);
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::ForceOffer("greenCap".into())).expect("offer");
        session.step(30)?;
        assert_eq!(session.state().waiting_reactions, Vec::<String>::new(), "an offer is not a purchase");
        session.command(Command::BuyOffer).expect("buy");
        for _ in 0..300 {
            session.step(10)?;
            if session.state().reaction.is_some() {
                break;
            }
        }
        let state = session.state();
        assert_eq!(state.reaction.as_deref(), Some("unbox:parcel"));
        assert_eq!(state.script.as_deref(), Some("unbox:open"));
        assert!(state.offer.is_none(), "she reacts once the shop is gone");
        Ok(())
    })
    .expect("session");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_click_on_her_is_reacted_to_and_a_click_beside_her_is_not() {
    let scratch = openosaka_testkit::Scratch::new("reaction-poke");
    let store = with_mod(
        scratch.as_ref(),
        "tickle",
        r#"data:extend {
  { type = "script", name = "tickle:giggle", run = function(a) a.emit("face", 0, 4, 2000); a.emit("stand", "2000t") end },
  { type = "reaction", name = "tickle:poked", trigger = "poke", script = "tickle:giggle" },
}"#,
    );
    let answered = |click: fn(&mut Session<'_>)| {
        Session::with(&store, &SessionConfig::new(7), |session| {
            session.step(30)?;
            click(session);
            for _ in 0..600 {
                session.step(10)?;
                if session.state().script.as_deref() == Some("tickle:giggle") {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .expect("session")
    };
    assert!(answered(|session| session.command(Command::Poke(PokeTarget::Actor)).expect("poke")));
    assert!(answered(|session| {
        session.frame().expect("frame");
        let [left, top, right, bottom] = session.actor_rect().expect("rect").expect("she is shown");
        let (width, height) = session.canvas_size();
        let x = (f32::midpoint(left, right) * width as f32) as i32;
        let y = (f32::midpoint(top, bottom) * height as f32) as i32;
        session.command(Command::Click { x, y }).expect("click");
    }));
    assert!(!answered(|session| session.command(Command::Click { x: 2, y: 2 }).expect("click")));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_dated_mod_acts_only_on_its_date() {
    let scratch = openosaka_testkit::Scratch::new("reaction-date");
    let store = with_mod(
        scratch.as_ref(),
        "calendar",
        r#"data:extend {
  { type = "script", name = "calendar:note", run = function(a) a.emit("stand", "2000t") end },
  { type = "reaction", name = "calendar:hat", trigger = "item-worn", item = "greenCap", script = "calendar:note",
    when = function(f) return f.month == 3 and f.day == 14 end },
}"#,
    );
    let noted = |date: &str, change: Option<&str>| {
        let mut config = SessionConfig::new(7);
        config.date = date.parse().expect("a date");
        Session::with(&store, &config, |session| {
            if let Some(date) = change {
                session.command(Command::SetDate(date.parse().expect("a date"))).expect("date");
            }
            session.command(Command::WearItem("greenCap".into())).expect("wear");
            for _ in 0..300 {
                session.step(10)?;
                if session.state().script.as_deref() == Some("calendar:note") {
                    return Ok(true);
                }
            }
            assert!(session.state().waiting_reactions.is_empty(), "the refused reaction was dropped");
            Ok(false)
        })
        .expect("session")
    };
    assert!(noted("2026-03-14", None));
    assert!(!noted("2026-03-15", None));
    assert!(noted("2026-03-13", Some("2026-03-14")), "a change of date counts from the next update");
}

/// A sheet between the camera and the TV, wide enough to cover it.
const SHEET: &str = r#"
[material.sheet]
colour = [1, 1, 1, ALPHA]
[[node]]
name = "sheetRoot"
position = [336, 60, 148]
[[node]]
name = "sheetHandling"
parent = "sheetRoot"
  [[node.shape]]
  kind = "sprite"
  size = [900, 900]
  material = "sheet"
"#;

/// A box on the floor in front of her, the model of a gift.
const PARCEL: &str = r#"
[[node]]
name = "parcelRoot"
position = [180, 0, 180]
  [[node.shape]]
  kind = "box"
  size = [60, 60, 60]
  position = [0, 30, 0]
"#;

const CLICK_RULES: &str = r#"
data:extend {
  { type = "audio_event", name = "clicks:her", sound = "tap", trigger = "poke" },
  { type = "audio_event", name = "clicks:tv", sound = "tap", trigger = "poke", node = "tvRoot" },
  { type = "prop", name = "clicks:sheet", model = "SHEET", element = "sheet_root" },
  { type = "item", name = "clicksParcel", class = "room", offered = false },
  { type = "item_model", name = "clicksParcel", model = "PARCEL", element = "parcel_root" },
  { type = "audio_event", name = "clicks:parcel", sound = "tap", trigger = "poke", node = "parcelRoot" },
  { type = "action", name = "clicks:take", kind = "wrapper", group = "osakaMilkHandle00", zero_root = false,
    parent = "osakaHandlingL", child = "sheetHandling", at_set = true },
  { type = "script", name = "clicks:show", run = function(a) a.show("clicks:sheet") end },
  { type = "script", name = "clicks:hide", run = function(a) a.show("clicks:sheet"); a.hide("clicks:sheet") end },
  { type = "script", name = "clicks:hold", run = function(a)
    a.show("clicks:sheet")
    a.cue("clicks:take")
    a.hide("clicks:sheet")
  end },
}
"#;

/// Two nodes above the sheet's mesh, both clicked.
const SHEET_RULES: &str = r#"data:extend {
  { type = "audio_event", name = "clicks:root", sound = "tap", trigger = "poke", node = "sheetRoot" },
  { type = "audio_event", name = "clicks:sheet", sound = "tap", trigger = "poke", node = "sheetHandling" },
}"#;

/// The content with the mod `clicks`, whose rules are `rules` and whose sheet is `alpha` opaque.
fn click_content(scratch: &std::path::Path, rules: &str, alpha: u8) -> ContentStore {
    let content = openosaka_testkit::content();
    let source = rules_mod(&scratch.join("build"), "clicks", "clicks", rules);
    for (folder, file, bytes) in [
        ("models", "SHEET.shapes.toml", SHEET.replace("ALPHA", &alpha.to_string())),
        ("models", "PARCEL.shapes.toml", PARCEL.to_owned()),
    ] {
        std::fs::create_dir_all(source.join(folder)).expect("a folder of the mod");
        std::fs::write(source.join(folder).join(file), bytes).expect("a file of the mod");
    }
    let sound = scratch.join("sound");
    modpack::init_sound_event("tap", &sound).expect("sound starter");
    std::fs::create_dir_all(source.join("sounds")).expect("the sounds of the mod");
    std::fs::copy(sound.join("sounds/openosaka-mod/tap/tap.wav"), source.join("sounds/tap.wav")).expect("the sound");
    let mods = scratch.join("mods");
    modpack::add(&content, &mods, &source).expect("install the mod");
    ContentStore::open_with_mods(&content, &mods).expect("open the content with the mod")
}

/// What answers a click on each point of a grid over the canvas, by the sound it plays, while she stands still.
fn answers(store: &ContentStore, prepare: impl Fn(&mut Session<'_>)) -> BTreeMap<(i32, i32), String> {
    Session::with(store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        session.step(60)?;
        prepare(session);
        session.step(600)?;
        let mut heard = BTreeMap::new();
        for (x, y) in (0..40).flat_map(|column| (0..30).map(move |row| (column * 20 + 10, row * 20 + 10))) {
            session.drain_events();
            session.command(Command::Click { x, y }).expect("click");
            session.step(1)?;
            let sounds: Vec<String> = session
                .drain_events()
                .filter_map(|event| match event.kind {
                    EventKind::ModSound { binding, .. } => Some(binding),
                    _ => None,
                })
                .collect();
            assert!(sounds.len() <= 1, "one thing answers the click at {x}, {y}: {sounds:?}");
            heard.extend(sounds.into_iter().map(|sound| ((x, y), sound)));
        }
        Ok(heard)
    })
    .expect("session")
}

/// The points that `name` answers.
fn points(answers: &BTreeMap<(i32, i32), String>, name: &str) -> Vec<(i32, i32)> {
    answers.iter().filter(|(_, sound)| *sound == name).map(|(&at, _)| at).collect()
}

fn run_script(name: &'static str) -> impl Fn(&mut Session<'_>) {
    move |session| {
        session.command(Command::ForceScript { script: name.into(), timing: Timing::Now }).expect("script");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn what_is_in_front_answers_a_click() {
    let scratch = openosaka_testkit::Scratch::new("reaction-node");
    let bare = click_content(scratch.join("bare").as_ref(), CLICK_RULES, 1);
    let still = answers(&bare, |_| ());
    let (tv, her) = (points(&still, "clicks:tv"), points(&still, "clicks:her"));
    assert!(tv.len() > 4 && her.len() > 4, "{still:?}");
    assert!(points(&still, "clicks:parcel").is_empty(), "she does not own the parcel yet");

    let gifted = answers(&bare, |session| {
        session.command(Command::GrantItem("clicksParcel".into())).expect("grant");
    });
    assert!(!points(&gifted, "clicks:parcel").is_empty(), "an item of a mod answers once she owns it");

    let covered = answers(&bare, run_script("clicks:show"));
    assert_eq!(points(&covered, "clicks:tv"), [], "what no rule names hides what is behind it");
    assert_eq!(points(&covered, "clicks:her"), her, "she answers behind anything");
    assert_eq!(answers(&bare, run_script("clicks:hide")), still, "a hidden prop is not there");
    let held = answers(&bare, run_script("clicks:hold"));
    assert!(!points(&held, "clicks:tv").is_empty(), "nor is the part of one a wrapper has moved out of it");

    let clear = click_content(scratch.join("clear").as_ref(), &[CLICK_RULES, SHEET_RULES].concat(), 0);
    let covered = answers(&clear, run_script("clicks:show"));
    let sheet = points(&covered, "clicks:sheet");
    assert!(tv.iter().all(|at| sheet.contains(at)), "a clear sheet answers, by the node nearest to its mesh");
    assert_eq!(points(&covered, "clicks:root"), []);
    let held = answers(&clear, run_script("clicks:hold"));
    assert_eq!(points(&held, "clicks:sheet"), [], "a hidden prop does not answer from her hand");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_click_on_an_object_runs_its_reaction_and_not_hers() {
    let scratch = openosaka_testkit::Scratch::new("reaction-object");
    let store = with_mod(
        scratch.as_ref(),
        "touch",
        r#"data:extend {
  { type = "script", name = "touch:tv", run = function(a) a.emit("stand", "2000t") end },
  { type = "script", name = "touch:her", run = function(a) a.emit("stand", "2000t") end },
  { type = "reaction", name = "touch:tv", trigger = "poke", node = "tvRoot", script = "touch:tv" },
  { type = "reaction", name = "touch:her", trigger = "poke", script = "touch:her" },
}"#,
    );
    for (target, script) in [(PokeTarget::Node("tvRoot".into()), "touch:tv"), (PokeTarget::Actor, "touch:her")] {
        Session::with(&store, &SessionConfig::new(7), |session| {
            session.step(30)?;
            session.command(Command::Poke(target.clone())).expect("poke");
            let mut ran = Vec::new();
            for _ in 0..900 {
                session.step(10)?;
                if let Some(script) = session.state().script
                    && script.starts_with("touch:")
                    && ran.last() != Some(&script)
                {
                    ran.push(script);
                }
            }
            assert_eq!(ran, [script], "{target:?}");
            let unknown = session.command(Command::Poke(PokeTarget::Node("chairRoot".into()))).expect_err("no rule");
            assert!(unknown.to_string().contains("tvRoot"), "{unknown}");
            Ok(())
        })
        .expect("session");
    }
}

/// A sound is heard on its event only while its condition holds, at the moment of the event.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_sound_with_a_condition_is_heard_only_while_it_holds() {
    const RULES: &str = r#"data:extend {
  { type = "counter", name = "clicks:open", max = 1 },
  { type = "script", name = "clicks:start", run = function(a) a.count("clicks:open", 1) end },
  { type = "audio_event", name = "clicks:tv", sound = "tap", trigger = "poke", node = "tvRoot",
    when = function(f) return f.count("clicks:open") == 1 end },
  { type = "audio_event", name = "clicks:her", sound = "tap", trigger = "poke" },
}"#;
    let scratch = openosaka_testkit::Scratch::new("sound-condition");
    let store = click_content(scratch.as_ref(), RULES, 1);
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("autonomy");
        session.step(60)?;
        let heard = |session: &mut Session<'_>, target: PokeTarget| {
            session.drain_events();
            session.command(Command::Poke(target)).expect("poke");
            session.step(1).map(|_| {
                session.drain_events().filter(|event| matches!(event.kind, EventKind::ModSound { .. })).count()
            })
        };
        let tv = || PokeTarget::Node("tvRoot".into());
        assert_eq!(heard(session, tv())?, 0, "the condition does not hold yet");
        assert_eq!(heard(session, PokeTarget::Actor)?, 1, "a sound without one always plays");
        run_script("clicks:start")(session);
        session.step(30)?;
        assert_eq!(heard(session, tv())?, 1, "at once, though she has not moved on");
        Ok(())
    })
    .expect("session");
}
