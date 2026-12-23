//! What the shop shows for a candidate: the card texture and the clothing sprite the constructor pairs with each registry key, the
//! item handle clips and the display kind of a key.
use super::{CandidateDisplay, SceneError, TextureLoader};
use crate::{Catalog, ShopCardFace};
use openosaka_content::contract::{CARD_TEXTURE, PRICE_GLYPHS_TEXTURE};

/// The card of a candidate registry key, if it has one.
pub fn shop_card<'r>(catalog: &Catalog<'r>, key: &str) -> Option<&'r ShopCardFace> {
    catalog.shop_cards().iter().find(|(candidate, _)| *candidate == key).map(|(_, face)| *face)
}

/// Clothing sprite for a clothing receiver key, if its constructor passes one.
fn clothing_sprite<'r>(catalog: &Catalog<'r>, key: &str) -> Option<&'r str> {
    catalog.clothing_sprites().iter().find(|(candidate, _)| *candidate == key).map(|(_, sprite)| *sprite)
}

/// Candidate display kind for a registry key (`00426090`): the caller supplies the constructor-backed
/// `accessory_nodes()` OSAKA group for `004e5440` accessories; clothing uses its `clothR_*` sprite, and
/// `004e550c` item receivers use their `item_models` model under `*Handling`. A mod's bound accessory shows its model
/// as an item does.
pub fn candidate_display<'r>(
    catalog: &Catalog<'r>,
    key: &str,
    clothing: bool,
    accessory_node: Option<&'r str>,
) -> CandidateDisplay<'r> {
    if clothing {
        clothing_sprite(catalog, key).map_or(CandidateDisplay::Card, CandidateDisplay::Clothing)
    } else if let Some(node) = accessory_node {
        CandidateDisplay::Accessory(node)
    } else if let Some(bound) = catalog.bound_accessories().iter().find(|accessory| accessory.key == key) {
        CandidateDisplay::Item(bound.model)
    } else if let Some(&(_, model, _)) = catalog.item_models().iter().find(|(item, _, _)| *item == key) {
        CandidateDisplay::Item(model)
    } else {
        CandidateDisplay::Card
    }
}

/// Loads every shop texture: the cards that are images, the plate and price glyphs of the written cards and the clothing
/// sprites that exist in the content.
pub(crate) fn load_shop_textures(
    catalog: &Catalog<'_>,
    textures: &mut TextureLoader<'_, '_>,
) -> Result<(), SceneError> {
    textures.load(CARD_TEXTURE)?;
    textures.load(PRICE_GLYPHS_TEXTURE)?;
    for &(_, face) in catalog.shop_cards() {
        if let ShopCardFace::Image(texture) = face {
            textures.load(texture)?;
        }
    }
    for &(_, sprite) in catalog.clothing_sprites() {
        textures.load_present(sprite)?;
    }
    Ok(())
}
