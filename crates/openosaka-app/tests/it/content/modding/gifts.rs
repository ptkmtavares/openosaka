//! Items a mod's script gives, in the imported world.
use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Session, SessionConfig, Timing};

use super::catalog::{cushion_draws, cushion_meshes};
use super::rules_mod;

const PARCEL: &str = r#"data:extend {
  { type = "item", name = "zzCharm", class = "room", offered = false },
  { type = "item_model", name = "zzCharm", model = "CUSHION", element = "zzCharm_root" },
  { type = "script", name = "parcel:open", run = function(a)
      a.give("zzCharm")
      a.give("greenCap")
      a.wear("greenCap")
      a.give("greenCap")
      a.emit("stand", "200t")
    end },
}"#;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_script_gives_items_outside_the_shop_and_its_completion_count() {
    let scratch = openosaka_testkit::Scratch::new("gift-script");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = rules_mod(&scratch.join("build"), "parcel", "gifts", PARCEL);
    modpack::add(&content, &mods, &source).expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).expect("open the content with the mod");
    let charm = cushion_meshes(&store, "CUSHION");
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.step(10)?;
        assert_eq!(cushion_draws(session, &charm), 0, "she has not been given it yet");
        let before = session.state().completion_percent;
        session.command(Command::ForceScript { script: "parcel:open".into(), timing: Timing::Now }).expect("force");
        session.step(60)?;
        assert!(cushion_draws(session, &charm) > 0, "the gift is in the room without any offer");
        let state = session.state();
        assert!(state.items.contains(&"zzCharm"), "{:?}", state.items);
        assert!(state.worn.contains(&"greenCap"), "a second gift of an accessory must not take it off");
        // The bought-for-nothing cap counts; the charm the shop never sells does not.
        let priced = state.completion_percent - before;
        session.command(Command::RevokeItem("zzCharm".into())).expect("revoke");
        session.step(1)?;
        assert_eq!(session.state().completion_percent - before, priced);
        assert!(priced > 0.0);
        Ok(())
    })
    .expect("session");
}
