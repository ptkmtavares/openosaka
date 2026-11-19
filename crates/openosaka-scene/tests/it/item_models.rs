//! The scene item table is loaded by the autonomous scene.

use openosaka_scene::scene::{AUTONOMOUS_MODELS, ITEM_MODELS};

#[test]
fn item_table_is_loaded_by_the_autonomous_scene() {
    assert_eq!(ITEM_MODELS.len(), 23, "the 23 004e550c receivers");
    for &(key, model, instance) in ITEM_MODELS {
        assert!(AUTONOMOUS_MODELS.contains(&model), "{key}: {model} is not an autonomous model");
        assert_eq!(instance, format!("{key}_root").as_str(), "{model} element instance root");
    }
}
