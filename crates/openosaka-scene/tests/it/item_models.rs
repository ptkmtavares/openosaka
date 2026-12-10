//! The scene item table is loaded by the autonomous scene.

use crate::support::builtin_catalog;

#[test]
fn item_table_is_loaded_by_the_autonomous_scene() {
    let catalog = builtin_catalog();
    assert_eq!(catalog.item_models().len(), 23, "the 23 004e550c receivers");
    for &(key, model, instance) in catalog.item_models() {
        assert!(catalog.autonomous_models().contains(&model), "{key}: {model} is not an autonomous model");
        assert_eq!(instance, format!("{key}_root").as_str(), "{model} element instance root");
    }
}
