//! A mod's reactions in the imported world.
use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Session, SessionConfig};

use super::rules_mod;

const UNBOX: &str = r#"data:extend {
  { type = "script", name = "unbox:open", run = function(a) a.emit("face", 0, 4, 2000); a.emit("stand", "2000t") end },
  { type = "reaction", name = "unbox:parcel", trigger = "shop-purchase", item = "greenCap", script = "unbox:open" },
}"#;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_purchase_is_reacted_to_when_the_shop_closes() {
    let scratch = openosaka_testkit::Scratch::new("reaction-purchase");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let source = rules_mod(&scratch.join("build"), "unbox", "reactions", UNBOX);
    modpack::add(&content, &mods, &source).expect("install the mod");
    let store = ContentStore::open_with_mods(&content, &mods).expect("open the content with the mod");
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
