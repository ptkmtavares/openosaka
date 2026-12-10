//! The registry names a session command accepts: listed without any imported content.

use openosaka_rules::Ruleset;
use openosaka_runtime::session::{ActionKind, actions, items};
use openosaka_sim::Tables;

#[test]
fn the_registry_names_a_command_accepts_are_listed() {
    let tables = Tables::of(Ruleset::builtin());
    let actions = actions(&tables);
    assert_eq!(actions.iter().find(|action| action.name == "walk").map(|action| action.kind), Some(ActionKind::Walk));
    assert_eq!(actions.iter().find(|action| action.name == "wait").map(|action| action.kind), Some(ActionKind::Wait));
    assert_eq!(actions.iter().find(|action| action.name == "stand").map(|action| action.kind), Some(ActionKind::Clip));
    assert!(actions.iter().filter(|action| action.kind == ActionKind::Clip).count() > 100);
    let items = items(&tables);
    assert!(items.iter().any(|item| item.key == "ending" && item.ending));
    assert!(items.iter().any(|item| item.key == "greenCap" && item.wearable && item.price > 0));
    assert!(items.windows(2).all(|pair| pair[0].key < pair[1].key), "sorted by key");
}
