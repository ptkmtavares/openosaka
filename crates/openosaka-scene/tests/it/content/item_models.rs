//! Static item-model roots and rest transforms of the imported content.

use crate::support::item_assets;
use openosaka_scene::scene::{SceneAssets, item_models};

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn every_item_model_root_is_named_key_root_with_identity_rest_trs() {
    let (source, names) = item_assets();
    let assets = SceneAssets::resolve(source, &names).unwrap();
    for &(key, model, _) in item_models() {
        let asset = assets.assets.iter().find(|asset| asset.name == model).unwrap();
        let root = &asset.model.transforms[asset.model.roots[0]];
        assert_eq!(root.name, format!("{key}Root"), "{model} root transform");
        assert_eq!(root.scalars, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "{model} rest TRS");
    }
}
