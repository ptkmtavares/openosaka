//! The pictures of items, uploaded to the egui context when they arrive.

use std::collections::HashMap;

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};

use crate::model::State;

/// The textures of the item pictures the model holds. They live and die with the egui context.
#[derive(Default)]
pub(crate) struct Stickers {
    textures: HashMap<String, TextureHandle>,
    /// `interface.item_stickers` as it was when the textures were asked for, `None` before the first frame of a context.
    shipped: Option<bool>,
}

impl Stickers {
    /// Uploads the pictures that arrived since the last frame and drops their pixels. In a new context, and when
    /// `interface.item_stickers` changed, every picture is asked for again.
    pub(crate) fn sync(&mut self, egui: &Context, state: &mut State) {
        let shipped = Some(state.shipped_stickers());
        if self.shipped != shipped {
            self.shipped = shipped;
            self.textures.clear();
            state.stickers_asked.clear();
            state.sticker_images.clear();
        }
        for image in std::mem::take(&mut state.sticker_images) {
            let pixels = ColorImage::from_rgba_unmultiplied(image.size, &image.rgba);
            let texture = egui.load_texture(format!("sticker-{}", image.key), pixels, TextureOptions::LINEAR);
            self.textures.insert(image.key, texture);
        }
    }

    /// The texture of an item's picture, when it has one.
    pub(crate) fn texture(&self, key: &str) -> Option<TextureId> {
        self.textures.get(key).map(TextureHandle::id)
    }
}
