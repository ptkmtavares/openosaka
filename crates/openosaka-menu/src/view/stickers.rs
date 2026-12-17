//! The pictures of items, uploaded to the egui context when they arrive.

use std::{collections::HashMap, sync::Arc};

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};

use crate::host::StickerImage;

/// The textures of the item pictures the model holds. They live and die with the egui context.
#[derive(Default)]
pub(crate) struct Stickers {
    textures: HashMap<String, TextureHandle>,
}

impl Stickers {
    /// Uploads the pictures that arrived since the last frame.
    pub(crate) fn sync(&mut self, egui: &Context, images: &HashMap<String, Option<Arc<StickerImage>>>) {
        for (key, image) in images {
            let Some(image) = image else { continue };
            if !self.textures.contains_key(key) {
                let pixels = ColorImage::from_rgba_unmultiplied(image.size, &image.rgba);
                self.textures
                    .insert(key.clone(), egui.load_texture(format!("sticker-{key}"), pixels, TextureOptions::LINEAR));
            }
        }
    }

    /// The texture of an item's picture, when it has one.
    pub(crate) fn texture(&self, key: &str) -> Option<TextureId> {
        self.textures.get(key).map(TextureHandle::id)
    }
}
