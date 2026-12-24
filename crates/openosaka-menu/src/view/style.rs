//! Shared palette and typography for menu painters.
use crate::tokens::{Palette, TypeStyle};
use egui::{
    Color32, FontId, Galley, RichText,
    text::{LayoutJob, TextFormat},
};
use std::{sync::Arc, time::Instant};
/// Semantic colour of a note or toast.
#[derive(Clone, Copy)]
pub(crate) enum Tone {
    /// Information.
    Info,
    /// Warning.
    Warn,
    /// Error.
    Danger,
    /// Success.
    Ok,
}
/// Theme and text scale shared by one drawing frame.
pub(crate) struct Style {
    /// Active light or dark palette.
    pub(crate) palette: &'static Palette,
    /// Text size multiplier.
    pub(crate) text: f32,
    /// Whether nonessential movement is disabled.
    pub(crate) reduced_motion: bool,
    /// Current frame time.
    pub(crate) now: Instant,
}
impl Style {
    /// Font face and scaled size for a type token.
    pub(crate) fn font(&self, ty: &TypeStyle) -> FontId {
        FontId::new(ty.size * self.text, ty.face.family())
    }
    /// Rich text using the token's font and uppercase rule.
    pub(crate) fn rich(&self, text: &str, ty: &TypeStyle, colour: Color32) -> RichText {
        let text = if ty.upper { text.to_uppercase() } else { text.to_owned() };
        RichText::new(text).font(self.font(ty)).color(colour)
    }
    /// Text format including the token's tracking and line height.
    pub(crate) fn format(&self, ty: &TypeStyle, colour: Color32) -> TextFormat {
        TextFormat {
            font_id: self.font(ty),
            color: colour,
            extra_letter_spacing: ty.tracking * ty.size * self.text,
            line_height: (ty.line > 0.0).then_some(ty.line * ty.size * self.text),
            ..Default::default()
        }
    }
    /// Lay out text with the token's uppercase and tracking rules.
    pub(crate) fn galley(&self, ui: &egui::Ui, text: &str, ty: &TypeStyle, colour: Color32, width: f32) -> Arc<Galley> {
        self.layout(ui.ctx(), text, ty, colour, width)
    }
    /// [`Style::galley`] outside a `Ui`, as for measuring what an area will hold.
    pub(crate) fn layout(
        &self,
        egui: &egui::Context,
        text: &str,
        ty: &TypeStyle,
        colour: Color32,
        width: f32,
    ) -> Arc<Galley> {
        let text = if ty.upper { text.to_uppercase() } else { text.to_owned() };
        let mut job = LayoutJob::single_section(text, self.format(ty, colour));
        job.wrap.max_width = width;
        egui.fonts_mut(|fonts| fonts.layout_job(job))
    }
    /// Lays out one line, replacing text beyond `width` with an ellipsis.
    pub(crate) fn ellipsis(
        &self,
        ui: &egui::Ui,
        text: &str,
        ty: &TypeStyle,
        colour: Color32,
        width: f32,
    ) -> Arc<Galley> {
        let mut job = LayoutJob::single_section(text.to_owned(), self.format(ty, colour));
        job.wrap.max_width = width.max(0.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    }
    /// Foreground and background colours for a semantic tone.
    pub(crate) fn tone(&self, tone: Tone) -> (Color32, Color32) {
        let p = self.palette;
        match tone {
            Tone::Info => (p.info, p.info_bg),
            Tone::Warn => (p.warn, p.warn_bg),
            Tone::Danger => (p.danger, p.danger_bg),
            Tone::Ok => (p.sage, p.ok_bg),
        }
    }
}
