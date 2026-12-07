//! The scene item table is loaded by the autonomous scene.

use openosaka_scene::scene::{autonomous_models, item_models};

#[test]
fn item_table_is_loaded_by_the_autonomous_scene() {
    assert_eq!(item_models().len(), 23, "the 23 004e550c receivers");
    for &(key, model, instance) in item_models() {
        assert!(autonomous_models().contains(&model), "{key}: {model} is not an autonomous model");
        assert_eq!(instance, format!("{key}_root").as_str(), "{model} element instance root");
    }
}
