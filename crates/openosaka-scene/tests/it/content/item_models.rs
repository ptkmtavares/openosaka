//! Static item-model roots and rest transforms of the imported content.

use crate::support::{builtin_catalog, item_assets};
use openosaka_scene::scene::SceneAssets;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_item_model_root_is_named_key_root_with_identity_rest_trs() {
    let (source, names) = item_assets();
    let catalog = builtin_catalog();
    let assets = SceneAssets::resolve(source, &catalog, &names).unwrap();
    for &(key, model, _) in catalog.item_models() {
        let asset = assets.assets.iter().find(|asset| asset.name == model).unwrap();
        let root = &asset.model.transforms[asset.model.roots[0]];
        assert_eq!(root.name, format!("{key}Root"), "{model} root transform");
        assert_eq!(root.scalars, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "{model} rest TRS");
    }
}
