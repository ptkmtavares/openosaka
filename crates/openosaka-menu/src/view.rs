//! The menu's drawing: the panel, the three pages and the painters they share.
//!
//! A page is a function that draws into a rectangle it is given and reports what the player did as [`Action`]s through
//! [`Ctx`]; it never changes the state. The frame collects the actions after drawing and reduces them, so the next frame
//! shows the result.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Id, Rect, Response};

use crate::model::{Action, State};
use crate::motion::Tweens;
use style::Style;

mod badge;
mod cursor;
mod events;
pub(crate) mod frame;
mod icons;
mod layout;
mod mods;
mod nav;
mod overlays;
mod rotation;
mod saves;
mod settings;
mod shapes;
mod shelf;
mod stickers;
mod style;
mod widgets;

/// What a page needs to draw and to answer.
pub(crate) struct Ctx<'a> {
    /// The state to show. Read only: a page asks for a change with [`Ctx::act`].
    pub(crate) state: &'a State,
    /// Colours, text size and motion setting.
    pub(crate) style: &'a Style,
    /// The running tweens, keyed by element id.
    pub(crate) tweens: &'a mut Tweens,
    /// The actions of this frame, in the order the player made them.
    pub(crate) out: &'a mut Vec<Action>,
    /// The rectangle of controls that other layers point at (a bubble's tail, a ticket's flight), by control id.
    pub(crate) anchors: &'a mut HashMap<Id, Rect>,
    /// The control that made the last action: a dialog that action opens is anchored to it.
    pub(crate) src: &'a mut Option<Id>,
    /// Set for this frame by the frame when the model asked to reveal the selected row (`Event::Reveal`). Pages read it,
    /// the frame clears it after drawing.
    pub(crate) reveal: bool,
    /// Set for this frame by the frame when the model asked the settings list to scroll to a group
    /// (`Event::ScrollToGroup`). Cleared after drawing.
    pub(crate) to_group: Option<crate::catalog::Group>,
    /// Set for this frame by the frame when the player pressed `/`: the page puts the keyboard focus in its search
    /// field. Cleared after drawing.
    pub(crate) focus_search: bool,
    /// The time of this frame.
    pub(crate) now: Instant,
    /// Set while a page draws the wallpaper's own control of a shared setting: the control reads the wallpaper's value
    /// (`State::wp`) and every action it makes is an edit of that value.
    pub(crate) wallpaper: bool,
    /// The rows and controls the keyboard moves through.
    pub(crate) nav: nav::Nav,
    /// The textures of the item pictures.
    pub(crate) stickers: &'a stickers::Stickers,
    /// The items this frame drew whose pictures the model has not asked for yet; the frame asks for them.
    pub(crate) wanted: Vec<String>,
    /// A page needs the graphics cards of this machine, which the state does not have yet.
    pub(crate) gpus: bool,
    /// A page needs the screens of this machine, which the state does not have yet.
    pub(crate) screens: bool,
    /// A page needs the sound output devices of this machine, which the state does not have yet.
    pub(crate) sound_devices: bool,
}

impl Ctx<'_> {
    /// Asks for `action` and remembers `response`'s control as its source.
    pub(crate) fn act(&mut self, response: &Response, action: Action) {
        self.anchors.insert(response.id, response.rect);
        *self.src = Some(response.id);
        self.push(action);
    }

    /// [`Ctx::act`] when `response` was clicked; returns whether it was.
    pub(crate) fn on_click(&mut self, response: &Response, action: impl FnOnce() -> Action) -> bool {
        self.target(response);
        let clicked = response.clicked();
        if clicked {
            self.act(response, action());
        }
        clicked
    }

    /// Asks for `action` that no control made (a key, a timer).
    pub(crate) fn push(&mut self, action: Action) {
        self.out.push(if self.wallpaper { Action::OnWallpaper(Box::new(action)) } else { action });
    }

    /// The value of the setting `name` this page shows: the shared one, or the wallpaper's own while the wallpaper's
    /// control is drawn.
    pub(crate) fn value(&self, name: &str) -> Option<&toml::Value> {
        let values = if self.wallpaper { &self.state.wp } else { &self.state.values };
        values.get(name).and_then(Option::as_ref)
    }

    /// What to print on the sticker of item `key`: its picture when it has one, else its class. An item whose picture
    /// the model has not asked for yet is asked for at the end of the frame.
    pub(crate) fn art(&mut self, key: &str, class: widgets::cards::StickerClass) -> widgets::cards::StickerArt {
        let picture = self.stickers.texture(key);
        if picture.is_none()
            && !self.state.stickers_asked.contains(key)
            && !self.wanted.iter().any(|wanted| wanted == key)
        {
            self.wanted.push(key.to_owned());
        }
        widgets::cards::StickerArt { class, picture }
    }

    /// Records where a control is, so a bubble or a flight can point at it without it being clicked.
    pub(crate) fn anchor(&mut self, response: &Response) {
        self.anchors.insert(response.id, response.rect);
    }
}
