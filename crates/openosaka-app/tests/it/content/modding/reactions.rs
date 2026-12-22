//! A mod's reactions in the imported world.
use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, PokeTarget, Session, SessionConfig};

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
        "tanabata",
        r#"data:extend {
  { type = "script", name = "tanabata:wish", run = function(a) a.emit("stand", "2000t") end },
  { type = "reaction", name = "tanabata:hat", trigger = "item-worn", item = "greenCap", script = "tanabata:wish",
    when = function(f) return f.month == 7 and f.day == 7 end },
}"#,
    );
    let wished = |date: &str, change: Option<&str>| {
        let mut config = SessionConfig::new(7);
        config.date = date.parse().expect("a date");
        Session::with(&store, &config, |session| {
            if let Some(date) = change {
                session.command(Command::SetDate(date.parse().expect("a date"))).expect("date");
            }
            session.command(Command::WearItem("greenCap".into())).expect("wear");
            for _ in 0..300 {
                session.step(10)?;
                if session.state().script.as_deref() == Some("tanabata:wish") {
                    return Ok(true);
                }
            }
            assert!(session.state().waiting_reactions.is_empty(), "the refused reaction was dropped");
            Ok(false)
        })
        .expect("session")
    };
    assert!(wished("2026-07-07", None));
    assert!(!wished("2026-07-08", None));
    assert!(wished("2026-07-06", Some("2026-07-07")), "a change of date counts from the next update");
}
