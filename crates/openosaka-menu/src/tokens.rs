//! Design tokens of the menu: colours, type scale, sizes, shapes and motion.
//!
//! Transcribed from the menu design. Lengths are logical pixels of the 480-high interface (the view multiplies them by
//! its scale); durations are milliseconds; easings are CSS cubic-bezier control points.

use std::sync::{Arc, LazyLock};

use egui::Color32;

/// The colour with this `0xRRGGBB` value.
const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// One theme's colours. The field names are the design's colour names.
pub(crate) struct Palette {
    /// Text.
    pub(crate) ink: Color32,
    /// Secondary text.
    pub(crate) ink2: Color32,
    /// Tertiary text and placeholders.
    pub(crate) ink3: Color32,
    /// The paper of the panel and the cards.
    pub(crate) card: Color32,
    /// The lighter paper of fields and raised controls.
    pub(crate) card2: Color32,
    /// Quiet fills: tracks, disabled controls.
    pub(crate) subtle: Color32,
    /// Hairlines.
    pub(crate) line: Color32,
    /// The blue of the frame and the primary controls.
    pub(crate) frame: Color32,
    /// The darker blue of a pressed or nested frame.
    pub(crate) frame2: Color32,
    /// The outline of every shape.
    pub(crate) rim: Color32,
    /// The hard shadow.
    pub(crate) shadow: Color32,
    /// The red of marks without text: the bar of a selected row, a drop line.
    pub(crate) crimson: Color32,
    /// The red fill of the main and the confirming buttons.
    pub(crate) action: Color32,
    /// The same fill under the pointer.
    pub(crate) action2: Color32,
    /// Highlight yellow.
    pub(crate) gold: Color32,
    /// Text-safe yellow.
    pub(crate) gold2: Color32,
    /// Rose accent.
    pub(crate) rose: Color32,
    /// Green accent.
    pub(crate) sage: Color32,
    /// Wood accent.
    pub(crate) oak: Color32,
    /// Warning text.
    pub(crate) warn: Color32,
    /// Danger text.
    pub(crate) danger: Color32,
    /// Information text.
    pub(crate) info: Color32,
    /// The money figure.
    pub(crate) money: Color32,
    /// The plum of the ticket and the shelf.
    pub(crate) plum: Color32,
    /// The darker plum.
    pub(crate) plum2: Color32,
    /// The selected row.
    pub(crate) sel: Color32,
    /// The hovered row.
    pub(crate) hover: Color32,
    /// The scrim behind the panel.
    pub(crate) scrim: Color32,
    /// Text and outlines on the frame.
    pub(crate) on_frame: Color32,
    /// Text and icons on an idle tab.
    pub(crate) on_tab: Color32,
    /// An idle tab.
    pub(crate) tab_idle: Color32,
    /// The keyboard focus ring.
    pub(crate) focus: Color32,
    /// The toast's fill.
    pub(crate) toast: Color32,
    /// The toast's text.
    pub(crate) toast_ink: Color32,
    /// The toast's action, such as Undo.
    pub(crate) toast_link: Color32,
    /// The check mark of a toast.
    pub(crate) toast_ok: Color32,
    /// The information icon of a toast.
    pub(crate) toast_info: Color32,
    /// The count on a warning or wood fill.
    pub(crate) on_count: Color32,
    /// The fill of a warning note.
    pub(crate) warn_bg: Color32,
    /// The fill of a danger note.
    pub(crate) danger_bg: Color32,
    /// The fill of an information note.
    pub(crate) info_bg: Color32,
    /// The fill of a success note.
    pub(crate) ok_bg: Color32,
}

/// The light theme (`color.light`).
pub(crate) const LIGHT: Palette = Palette {
    ink: hex(0x211C1A),
    ink2: hex(0x5E544E),
    ink3: hex(0x716860),
    card: hex(0xFFF7E2),
    card2: hex(0xFFFDF7),
    subtle: hex(0xEFE7D4),
    line: hex(0xD6CCB5),
    frame: hex(0x5C82CF),
    frame2: hex(0x4A6DB8),
    rim: hex(0x2A3248),
    shadow: hex(0x211C1A),
    crimson: hex(0xC4161C),
    action: hex(0xC4161C),
    action2: hex(0x941218),
    gold: hex(0xFFD22B),
    gold2: hex(0xD99B00),
    rose: hex(0xC04560),
    sage: hex(0x457051),
    oak: hex(0x8B6135),
    warn: hex(0xA45100),
    danger: hex(0xB81D24),
    info: hex(0x3963B3),
    money: hex(0xA83B39),
    plum: hex(0x45405F),
    plum2: hex(0x36324B),
    sel: hex(0xFDEBB8),
    hover: hex(0xF6EDD6),
    scrim: hex(0x181D2A),
    on_frame: hex(0x1A1614),
    on_tab: hex(0xFFF7E2),
    tab_idle: hex(0x4A6DB8),
    focus: hex(0x211C1A),
    toast: hex(0x211C1A),
    toast_ink: hex(0xFFF7E2),
    toast_link: hex(0xFFD22B),
    toast_ok: hex(0xFFD22B),
    toast_info: hex(0x7E9BDB),
    on_count: hex(0xFFF7E2),
    warn_bg: hex(0xFBE6CF),
    danger_bg: hex(0xF8DCD9),
    info_bg: hex(0xDDE6F6),
    ok_bg: hex(0xDCEBDD),
};

/// The dark theme (`color.dark`).
pub(crate) const DARK: Palette = Palette {
    ink: hex(0xF6F1E7),
    ink2: hex(0xB3AB9E),
    ink3: hex(0xA49E92),
    card: hex(0x1B202E),
    card2: hex(0x202636),
    subtle: hex(0x2A3145),
    line: hex(0x39425C),
    frame: hex(0x4B6DB5),
    frame2: hex(0x3B5797),
    rim: hex(0x0C0F17),
    shadow: hex(0x3A4F86),
    crimson: hex(0xE5484D),
    action: hex(0xC93E43),
    action2: hex(0xB92E34),
    gold: hex(0xFFD23F),
    gold2: hex(0xFFD23F),
    rose: hex(0xEE6E8A),
    sage: hex(0x77B388),
    oak: hex(0xD49B5E),
    warn: hex(0xFFA94D),
    danger: hex(0xFF5C62),
    info: hex(0x7398E6),
    money: hex(0xFFD23F),
    plum: hex(0x5A5578),
    plum2: hex(0x47435F),
    sel: hex(0x3A3524),
    hover: hex(0x252C3E),
    scrim: hex(0x05070C),
    on_frame: hex(0xFFFDF7),
    on_tab: hex(0xF6F1E7),
    tab_idle: hex(0x3B5797),
    focus: hex(0xFFD23F),
    toast: hex(0xF6F1E7),
    toast_ink: hex(0x211C1A),
    toast_link: hex(0x3B66B8),
    toast_ok: hex(0x4E7D5B),
    toast_info: hex(0x3B66B8),
    on_count: hex(0x211C1A),
    warn_bg: hex(0x3A2C1C),
    danger_bg: hex(0x3C1F22),
    info_bg: hex(0x1E2A44),
    ok_bg: hex(0x1E3127),
};

/// Colours that do not change with the theme (`color.fixed`).
pub(crate) mod fixed {
    use super::{Color32, hex};

    /// The badge star's fill.
    pub(crate) const STAR_FILL: Color32 = hex(0x7E9BDB);
    /// The star's inner keyline.
    pub(crate) const STAR_KEYLINE: Color32 = hex(0xFFF7E2);
    /// Paper: the shelf stickers' discs.
    pub(crate) const PAPER: Color32 = hex(0xFFF7E2);
    /// The star's facet highlight.
    pub(crate) const STAR_FACET: Color32 = hex(0xA9BDEB);
    /// The star's outline.
    pub(crate) const STAR_RIM: Color32 = hex(0x211C1A);
    /// The sparks around the badge.
    pub(crate) const SPARK: Color32 = hex(0xFFD22B);
    /// The text on the badge.
    pub(crate) const BADGE_TEXT: Color32 = hex(0xFFFDF7);
    /// Text on gold.
    pub(crate) const ON_GOLD: Color32 = hex(0x211C1A);
    /// The value hint on a chosen option: darker than any palette's tertiary ink.
    pub(crate) const HINT_ON_GOLD: Color32 = hex(0x5E544E);
}

/// The weight and face of a text style.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Face {
    /// M PLUS Rounded 1c Medium.
    Regular,
    /// M PLUS Rounded 1c Bold.
    Bold,
    /// M PLUS Rounded 1c ExtraBold.
    ExtraBold,
    /// M PLUS Rounded 1c Black.
    Black,
    /// M PLUS 1 Code Bold, the only code weight embedded.
    Code,
}

impl Face {
    /// The egui family of this face. A named family shares one name: every text laid out asks for its family.
    pub(crate) fn family(self) -> egui::FontFamily {
        use crate::fonts::{BLACK, BOLD, EXTRA_BOLD};
        static NAMED: LazyLock<[Arc<str>; 3]> = LazyLock::new(|| [BOLD, EXTRA_BOLD, BLACK].map(Arc::from));
        let [bold, extra_bold, black] = &*NAMED;
        match self {
            Self::Regular => egui::FontFamily::Proportional,
            Self::Bold => egui::FontFamily::Name(Arc::clone(bold)),
            Self::ExtraBold => egui::FontFamily::Name(Arc::clone(extra_bold)),
            Self::Black => egui::FontFamily::Name(Arc::clone(black)),
            Self::Code => egui::FontFamily::Monospace,
        }
    }
}

/// One entry of the type scale (`type.*`).
pub(crate) struct TypeStyle {
    /// Size in logical pixels.
    pub(crate) size: f32,
    /// The face.
    pub(crate) face: Face,
    /// Line height as a multiple of the size; 0 for the face's own (`line-height: normal`).
    pub(crate) line: f32,
    /// Letter spacing in em; 0 for none.
    pub(crate) tracking: f32,
    /// Whether the text is set in capitals.
    pub(crate) upper: bool,
}

impl TypeStyle {
    /// A plain style without tracking or capitals.
    const fn new(size: f32, face: Face, line: f32) -> Self {
        Self { size, face, line, tracking: 0.0, upper: false }
    }
}

/// Window and section titles.
pub(crate) const TITLE: TypeStyle = TypeStyle::new(17.0, Face::Black, 1.15);
/// The badge label.
pub(crate) const BADGE: TypeStyle = TypeStyle::new(13.5, Face::Black, 1.02);
/// Group headers.
pub(crate) const GROUP: TypeStyle = TypeStyle::new(12.5, Face::Black, 1.3);
/// Tabs.
pub(crate) const TAB: TypeStyle = TypeStyle::new(12.0, Face::ExtraBold, 1.0);
/// Row labels.
pub(crate) const LABEL: TypeStyle = TypeStyle::new(11.5, Face::Bold, 1.35);
/// Running text.
pub(crate) const BODY: TypeStyle = TypeStyle::new(11.5, Face::Regular, 1.5);
/// Buttons.
pub(crate) const BUTTON: TypeStyle = TypeStyle::new(11.0, Face::ExtraBold, 1.0);
/// Captions and hints.
pub(crate) const CAPTION: TypeStyle = TypeStyle::new(10.0, Face::Bold, 1.35);
/// Small capital labels in the code face.
pub(crate) const MICRO: TypeStyle = TypeStyle { size: 8.5, face: Face::Code, line: 1.2, tracking: 0.1, upper: true };
/// Code and paths.
pub(crate) const CODE: TypeStyle = TypeStyle::new(10.5, Face::Code, 1.5);
/// The number of a speed chip: 11 pixels in the code face, the face's own line height.
pub(crate) const CHIP: TypeStyle = TypeStyle::new(11.0, Face::Code, 0.0);
/// The cross that removes a speed chip: 12 pixels, Rounded Black.
pub(crate) const CHIP_REMOVE: TypeStyle = TypeStyle::new(12.0, Face::Black, 0.0);
/// Large tabular numbers.
pub(crate) const NUMBER: TypeStyle = TypeStyle::new(17.0, Face::Code, 1.1);
/// Chips of a fact: 9.5 pixels, Rounded ExtraBold.
pub(crate) const FACT: TypeStyle = TypeStyle::new(9.5, Face::ExtraBold, 1.3);
/// Notes, row values and group sub-lines: 10.5 pixels, Rounded Bold.
pub(crate) const NOTE: TypeStyle = TypeStyle::new(10.5, Face::Bold, 1.45);
/// Links and segmented buttons: 10.5 pixels, Rounded ExtraBold.
pub(crate) const LINK: TypeStyle = TypeStyle::new(10.5, Face::ExtraBold, 0.0);
/// Counts and value hints: 9.5 pixels in the code face.
pub(crate) const COUNT: TypeStyle = TypeStyle::new(9.5, Face::Code, 1.3);
/// The key cap of the search field: 9 pixels in the code face.
pub(crate) const KBD: TypeStyle = TypeStyle::new(9.0, Face::Code, 1.3);
/// Key caps of the footer hints: 11 pixels in the code face. The design's captures
/// show "Right click" 61 logical pixels wide, which is 11 characters of a half-em face at 11 pixels.
pub(crate) const HINT_KEY: TypeStyle = TypeStyle::new(11.0, Face::Code, 1.3);
/// The key binding button: 12 pixels in the code face.
pub(crate) const KEYCAP: TypeStyle = TypeStyle::new(12.0, Face::Code, 1.0);
/// The Japanese name beside a heading: 9.5 pixels, Rounded Bold.
pub(crate) const GROUP_JP: TypeStyle = TypeStyle::new(9.5, Face::Bold, 1.3);
/// The "next start" marker of a settings row: 8.5 pixels, Rounded ExtraBold.
pub(crate) const PENDING: TypeStyle = TypeStyle::new(8.5, Face::ExtraBold, 1.2);
/// An option pill's label: 11.5 pixels, Rounded ExtraBold.
pub(crate) const OPTION: TypeStyle = TypeStyle::new(11.5, Face::ExtraBold, 1.0);
/// Size of the text in a code field: 11.5 pixels.
pub(crate) const FIELD_CODE_SIZE: f32 = 11.5;
/// The label of a footer key hint: 9.5 pixels, Rounded Bold.
pub(crate) const HINT: TypeStyle = TypeStyle::new(9.5, Face::Bold, 1.0);
/// Size of the `+n` text on the sticker row's overflow bubble: 10 pixels.
pub(crate) const STICKER_MORE_SIZE: f32 = 10.0;
/// The name under a shelf tile: 10.5 pixels, Rounded ExtraBold.
pub(crate) const TILE_NAME: TypeStyle = TypeStyle::new(10.5, Face::ExtraBold, 1.2);
/// The text of a status pill: 9 pixels, Rounded ExtraBold.
pub(crate) const PILL_TEXT: TypeStyle = TypeStyle::new(9.0, Face::ExtraBold, 1.0);
/// A save card's name: 12.5 pixels, Rounded ExtraBold.
pub(crate) const SAVE_NAME: TypeStyle = TypeStyle::new(12.5, Face::ExtraBold, 1.3);
/// A save card's money: 12 pixels in the code face.
pub(crate) const SAVE_MONEY: TypeStyle = TypeStyle::new(12.0, Face::Code, 1.3);
/// The title of an empty list section: 12.5 pixels, Rounded ExtraBold.
pub(crate) const EMPTY_TITLE: TypeStyle = TypeStyle::new(12.5, Face::ExtraBold, 1.35);
/// A detail page's caption under its title: 10 pixels, the face's own line height.
pub(crate) const DETAIL_CAPTION: TypeStyle = TypeStyle::new(10.0, Face::Bold, 0.0);
/// The key and value of a detail page's facts: 10.5 pixels, the face's own line height.
pub(crate) const FACT_LINE: TypeStyle = TypeStyle::new(10.5, Face::Bold, 0.0);
/// A fact's value in the code face.
pub(crate) const FACT_CODE: TypeStyle = TypeStyle::new(10.5, Face::Code, 0.0);
/// A save card's meta line: 10 pixels, Rounded Bold, the face's own line height.
pub(crate) const SAVE_META: TypeStyle = TypeStyle::new(10.0, Face::Bold, 0.0);
/// Share of `line` the rule between list rows keeps (`color-mix(in srgb, var(--line) 55%, transparent)`).
pub(crate) const ROW_RULE: f32 = 0.55;
/// The title of the shelf: 15 pixels, Rounded Black.
pub(crate) const SHELF_TITLE: TypeStyle = TypeStyle::new(15.0, Face::Black, 1.15);
/// The line the shelf's caption sits in: the 11.5 pixel title block at a line height of 1.35, which the 10 pixel caption
/// does not outgrow.
pub(crate) const SHELF_CAPTION_LINE: f32 = 11.5 * 1.35;
/// A mod row's name: 11.5 pixels, Rounded ExtraBold.
pub(crate) const MOD_NAME: TypeStyle = TypeStyle::new(11.5, Face::ExtraBold, 1.3);

/// Left and right inset of the panel in the viewport.
pub(crate) const PANEL_INSET_X: f32 = 14.0;
/// Top inset of the panel (room for the badge).
pub(crate) const PANEL_INSET_TOP: f32 = 24.0;
/// Bottom inset of the panel.
pub(crate) const PANEL_INSET_BOTTOM: f32 = 12.0;
/// Horizontal padding inside the panel.
pub(crate) const PANEL_PAD_X: f32 = 8.0;
/// Top padding inside the panel.
pub(crate) const PANEL_PAD_TOP: f32 = 6.0;
/// Bottom padding inside the panel.
pub(crate) const PANEL_PAD_BOTTOM: f32 = 7.0;
/// Height of the head strip.
pub(crate) const HEAD: f32 = 32.0;
/// Height of the foot strip.
pub(crate) const FOOT: f32 = 34.0;
/// Gap between the panel's blocks.
pub(crate) const GAP: f32 = 6.0;
/// Width of the group rail.
pub(crate) const RAIL: f32 = 112.0;
/// Narrowest detail page.
pub(crate) const DETAIL_MIN: f32 = 252.0;
/// Widest detail page.
pub(crate) const DETAIL_MAX: f32 = 420.0;
/// Share of the width the detail page takes between its limits.
pub(crate) const DETAIL_SHARE: f32 = 0.40;
/// Narrowest detail page of the Saves and Mods tabs.
pub(crate) const DETAIL2_MIN: f32 = 268.0;
/// Widest detail page of the Saves and Mods tabs.
pub(crate) const DETAIL2_MAX: f32 = 460.0;
/// Share of the width the second detail page takes.
pub(crate) const DETAIL2_SHARE: f32 = 0.46;
/// Diameter of the badge.
pub(crate) const BADGE_SIZE: f32 = 82.0;
/// Horizontal offset of the badge from the panel's corner.
pub(crate) const BADGE_X: f32 = -16.0;
/// Vertical offset of the badge from the panel's corner.
pub(crate) const BADGE_Y: f32 = -20.0;
/// The badge's rest tilt in degrees.
pub(crate) const BADGE_TILT: f32 = -12.0;
/// Outer radius of the badge star.
pub(crate) const BADGE_STAR_R: f32 = 33.0;
/// Offset of the badge star's hard shadow, both axes.
pub(crate) const BADGE_SHADOW: f32 = 3.5;
/// Letter spacing of the badge label in em.
pub(crate) const BADGE_TRACKING: f32 = 0.02;
/// Inner radius of a star as a fraction of its outer radius.
pub(crate) const STAR_INNER: f32 = 0.56;
/// Height of a settings row.
pub(crate) const ROW: f32 = 27.0;
/// Height of a mod row.
pub(crate) const MOD_ROW: f32 = 30.0;
/// Height of a save row.
pub(crate) const SAVE_ROW: f32 = 51.0;
/// Height of a pill.
pub(crate) const PILL: f32 = 26.0;
/// Height of a button.
pub(crate) const BUTTON_H: f32 = 24.0;
/// Height of a foot button.
pub(crate) const FOOT_BUTTON: f32 = 26.0;
/// Height of a tab.
pub(crate) const TAB_H: f32 = 25.0;
/// Room a settings row keeps for its switch: the switch, 2 px more than the 8 px where a value ends (the switch sits 10 px
/// from the edge) and 4 px more between the switch and the "next start" mark than between a value and it.
pub(crate) const SWITCH_ROOM: f32 = 32.0;
/// Width of a mini switch.
pub(crate) const SWITCH_W: f32 = 26.0;
/// Height of a mini switch.
pub(crate) const SWITCH_H: f32 = 15.0;
/// Padding of the detail page.
pub(crate) const DETAIL_PAD: f32 = 14.0;
/// Padding of a toolbar.
pub(crate) const TOOLBAR_PAD: f32 = 8.0;
/// Width of a speech bubble.
pub(crate) const BUBBLE_W: f32 = 330.0;
/// Length of a bubble's tail.
pub(crate) const BUBBLE_TAIL: f32 = 19.0;
/// Width of a sheet.
pub(crate) const SHEET_W: f32 = 430.0;

/// Corner radius of the panel.
pub(crate) const RADIUS_PANEL: f32 = 16.0;
/// Corner radius of a card.
pub(crate) const RADIUS_CARD: f32 = 11.0;
/// Corner radius of a field.
pub(crate) const RADIUS_FIELD: f32 = 8.0;
/// Corner radius of a bubble.
pub(crate) const RADIUS_BUBBLE: f32 = 16.0;
/// Corner radius of a sheet.
pub(crate) const RADIUS_SHEET: f32 = 12.0;
/// Corner radius of a chip.
pub(crate) const RADIUS_CHIP: f32 = 10.0;

/// Outline of the panel and the big shapes (2.5 pixels, in the rim colour).
pub(crate) const STROKE_RIM: f32 = 2.5;
/// The thin border of chips, counts and rules .
pub(crate) const STROKE_THIN: f32 = 1.5;
/// Outline of a control.
pub(crate) const STROKE_CONTROL: f32 = 2.0;
/// A hairline.
pub(crate) const STROKE_HAIR: f32 = 1.0;

/// Offset of the panel's hard shadow, both axes.
pub(crate) const SHADOW_PANEL: f32 = 5.0;
/// Offset of the bubble's and the sheet's hard shadow, both axes.
pub(crate) const SHADOW_FLOAT: f32 = 4.0;
/// How far a lip hangs below its control.
pub(crate) const LIP_Y: f32 = 3.0;
/// How much a lip grows around its control.
pub(crate) const LIP_SPREAD: f32 = 0.75;
/// How far a pressed control sinks onto its lip.
pub(crate) const LIP_PRESSED_Y: f32 = 1.0;

/// Halftone dot spacing.
pub(crate) const HALFTONE_PITCH: f32 = 7.0;
/// Halftone opacity.
pub(crate) const HALFTONE_OPACITY: f32 = 0.14;

/// CSS cubic-bezier control points `[x1, y1, x2, y2]`.
pub(crate) type Ease = [f32; 4];
/// Quadratic ease-out.
pub(crate) const OUT_QUAD: Ease = [0.5, 1.0, 0.89, 1.0];
/// Gentle ease-out.
pub(crate) const OUT: Ease = [0.0, 0.0, 0.58, 1.0];
/// Overshoot.
pub(crate) const BACK: Ease = [0.3, 1.4, 0.5, 1.0];
/// Strong overshoot.
pub(crate) const BACK_STRONG: Ease = [0.3, 1.6, 0.5, 1.0];
/// Soft overshoot.
pub(crate) const BACK_SOFT: Ease = [0.3, 1.2, 0.5, 1.0];
/// A flight: slow start, long glide.
pub(crate) const TRAVEL: Ease = [0.4, 0.0, 0.3, 1.0];

/// A timed tween: duration and easing.
pub(crate) struct Timing {
    /// Duration in milliseconds.
    pub(crate) ms: u32,
    /// Easing.
    pub(crate) ease: Ease,
}

/// Panel slide in and out; the original's quadratic ease-out over 100 ms, and input waits for it.
pub(crate) const PANEL_SLIDE: Timing = Timing { ms: 100, ease: OUT_QUAD };
/// The panel starts this many of its own widths to the left.
pub(crate) const PANEL_SLIDE_FROM_X: f32 = -1.1;
/// The badge's turn on a tab change.
pub(crate) const BADGE_TURN: Timing = Timing { ms: 320, ease: BACK };
/// Start angle of the badge turn in degrees.
pub(crate) const BADGE_TURN_FROM_DEG: f32 = -72.0;
/// Start scale of the badge turn.
pub(crate) const BADGE_TURN_FROM_SCALE: f32 = 0.8;
/// The badge label's pop.
pub(crate) const BADGE_LABEL: Timing = Timing { ms: 320, ease: BACK };
/// Start scale of the badge label.
pub(crate) const BADGE_LABEL_FROM_SCALE: f32 = 0.6;
/// Fraction of the label pop over which it fades in.
pub(crate) const BADGE_LABEL_FADE_UNTIL: f32 = 0.6;
/// A spark's orbit.
pub(crate) const SPARK_ORBIT: Timing = Timing { ms: 460, ease: BACK };
/// Start angle of a spark's orbit in degrees.
pub(crate) const SPARK_ORBIT_FROM_DEG: f32 = -110.0;
/// The two sparks' start delays in milliseconds.
pub(crate) const SPARK_DELAYS: [u32; 2] = [40, 110];
/// How far a spark turns on its own, in degrees.
pub(crate) const SPARK_SPIN_DEG: f32 = 144.0;
/// Start scale of a spark.
pub(crate) const SPARK_FROM_SCALE: f32 = 0.3;
/// A stamp landing.
pub(crate) const STAMP: Timing = Timing { ms: 220, ease: BACK_STRONG };
/// Start scale of a stamp.
pub(crate) const STAMP_FROM_SCALE: f32 = 2.1;
/// Start angle of a stamp in degrees.
pub(crate) const STAMP_FROM_DEG: f32 = -40.0;
/// The ring that marks an applied value.
pub(crate) const APPLIED: Timing = Timing { ms: 600, ease: OUT };
/// Final radius growth of the applied ring.
pub(crate) const APPLIED_RING: f32 = 7.0;
/// The ticket flying to the foot.
pub(crate) const FLY: Timing = Timing { ms: 520, ease: TRAVEL };
/// How high the flying ticket rises.
pub(crate) const FLY_LIFT: f32 = 40.0;
/// Mid-flight angle of the ticket in degrees.
pub(crate) const FLY_MID_DEG: f32 = -6.0;
/// End scale of the flying ticket.
pub(crate) const FLY_END_SCALE: f32 = 0.6;
/// The ticket's bump when it counts one more.
pub(crate) const BUMP: Timing = Timing { ms: 350, ease: BACK_STRONG };
/// Peak scale of the bump.
pub(crate) const BUMP_PEAK_SCALE: f32 = 1.12;
/// Peak angle of the bump in degrees.
pub(crate) const BUMP_PEAK_DEG: f32 = -3.0;
/// A page fading in.
pub(crate) const FADE_IN: Timing = Timing { ms: 140, ease: OUT };
/// How far a fading page rises into place.
pub(crate) const FADE_IN_FROM_Y: f32 = 3.0;
/// A sheet rising in.
pub(crate) const SHEET_IN: Timing = Timing { ms: 160, ease: BACK_SOFT };
/// How far below its place a sheet starts.
pub(crate) const SHEET_IN_FROM_Y: f32 = 12.0;
/// A bubble popping out of its tail tip.
pub(crate) const BUBBLE_IN: Timing = Timing { ms: 180, ease: BACK };
/// Start scale of a bubble.
pub(crate) const BUBBLE_IN_FROM_SCALE: f32 = 0.85;
/// Start angle of a bubble in degrees.
pub(crate) const BUBBLE_IN_FROM_DEG: f32 = -2.0;
/// A toast dropping in.
pub(crate) const TOAST_IN: Timing = Timing { ms: 200, ease: BACK };
/// How far above its place a toast starts.
pub(crate) const TOAST_IN_FROM_Y: f32 = -8.0;
/// How long a toast stays, in milliseconds.
pub(crate) const TOAST_LIFE_MS: u32 = 3000;
/// How long a toast with an undo stays, in milliseconds.
pub(crate) const TOAST_LIFE_UNDO_MS: u32 = 6000;
/// A row's flash after a jump to it.
pub(crate) const ROW_FLASH: Timing = Timing { ms: 700, ease: OUT };
/// The mini switch's knob.
pub(crate) const SWITCH_KNOB: Timing = Timing { ms: 120, ease: OUT };
/// Peek: the panel fades to nearly nothing while held.
pub(crate) const PEEK: Timing = Timing { ms: 150, ease: OUT };
/// The panel's opacity while peeking.
pub(crate) const PEEK_OPACITY: f32 = 0.06;
/// A shelf sticker's hover lift.
pub(crate) const STICKER_HOVER: Timing = Timing { ms: 260, ease: BACK_STRONG };
/// How far a hovered sticker lifts.
pub(crate) const STICKER_LIFT: f32 = 3.0;
/// Angle of a hovered sticker in degrees.
pub(crate) const STICKER_DEG: f32 = 7.0;
/// Scale of a hovered sticker.
pub(crate) const STICKER_SCALE: f32 = 1.12;
/// The shelf opening.
pub(crate) const SHELF_IN: Timing = Timing { ms: 180, ease: BACK_SOFT };
/// Start scale of the shelf.
pub(crate) const SHELF_IN_FROM_SCALE: f32 = 0.96;

/// The badge toy: tapping the badge spins it (the design's badge toy). Angles in degrees, speeds in degrees per second.
pub(crate) mod toy {
    /// Speed added by a tap.
    pub(crate) const IMPULSE: f32 = 540.0;
    /// Taps closer than this, in milliseconds, build a combo.
    pub(crate) const COMBO_WINDOW_MS: u32 = 450;
    /// Impulse multiplier gained per combo step.
    pub(crate) const COMBO_STEP: f32 = 0.35;
    /// The combo stops growing here.
    pub(crate) const COMBO_MAX: u32 = 8;
    /// The fastest the badge spins.
    pub(crate) const MAX_SPEED: f32 = 3600.0;
    /// Friction, per second.
    pub(crate) const FRICTION: f32 = 1.2;
    /// Below this speed the badge starts to settle onto a rest point.
    pub(crate) const SETTLE_BELOW: f32 = 120.0;
    /// Settling rate, per second.
    pub(crate) const SETTLE_RATE: f32 = 10.0;
    /// Spacing of the rest points in degrees.
    pub(crate) const STEP: f32 = 72.0;
    /// Share of a pointer fling's speed that is kept.
    pub(crate) const FLING: f32 = 0.3;
    /// Sparks of a burst without a combo.
    pub(crate) const BURST_BASE: u32 = 4;
    /// Sparks a burst gains per combo step.
    pub(crate) const BURST_PER_COMBO: u32 = 1;
    /// Most sparks in a burst.
    pub(crate) const BURST_MAX: u32 = 11;
    /// How far a spark flies, min and max.
    pub(crate) const BURST_DISTANCE: [f32; 2] = [20.0, 42.0];
    /// How long a spark lives in milliseconds, min and max.
    pub(crate) const BURST_MS: [u32; 2] = [420, 680];
    /// A spark's radius, min and max.
    pub(crate) const BURST_RADIUS: [f32; 2] = [2.2, 4.6];
    /// Easing of a spark's first flight, out fast.
    pub(crate) const BURST_OUT: super::Ease = [0.2, 0.8, 0.3, 1.0];
    /// Easing of a spark's last quarter: CSS `ease-in`.
    pub(crate) const BURST_FALL: super::Ease = [0.42, 0.0, 1.0, 1.0];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_blue_is_the_brand_blue() {
        assert_eq!(LIGHT.frame, Color32::from_rgb(0x5C, 0x82, 0xCF));
        assert_eq!(DARK.frame, Color32::from_rgb(0x4B, 0x6D, 0xB5));
    }

    /// WCAG 2 contrast ratio of two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let luminance = |colour: Color32| {
            let linear = egui::Rgba::from(colour);
            0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b()
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_every_fill_it_is_drawn_on() {
        for (theme, p) in [("light", &LIGHT), ("dark", &DARK)] {
            let rows = [p.card, p.card2, p.sel, p.hover];
            let check = |name: &str, text: Color32, fills: &[Color32]| {
                for fill in fills {
                    let ratio = contrast(text, *fill);
                    assert!(ratio >= 4.5, "{theme}: {name} on {fill:?} is {ratio:.2}:1");
                }
            };
            for (name, text) in [("ink", p.ink), ("ink2", p.ink2)] {
                check(name, text, &rows);
                check(name, text, &[p.subtle]);
            }
            for (name, text) in [("ink3", p.ink3), ("oak", p.oak), ("money", p.money)] {
                check(name, text, &rows);
            }
            check("rose", p.rose, &[p.card, p.card2]);
            check("sage", p.sage, &[p.card, p.card2, p.ok_bg]);
            check("info", p.info, &[p.card, p.card2, p.hover, p.info_bg]);
            check("warn", p.warn, &[p.warn_bg]);
            check("danger", p.danger, &[p.card2, p.hover, p.danger_bg]);
            check("button label", fixed::PAPER, &[p.action, p.action2, p.plum, p.plum2]);
            check("on_frame", p.on_frame, &[p.frame]);
            check("on_tab", p.on_tab, &[p.tab_idle, p.frame2]);
            check("on_count", p.on_count, &[p.warn, p.oak]);
            check("toast", p.toast_ink, &[p.toast]);
            check("toast_link", p.toast_link, &[p.toast]);
            check("on gold", fixed::ON_GOLD, &[p.gold]);
            check("hint on gold", fixed::HINT_ON_GOLD, &[p.gold]);
        }
    }

    #[test]
    fn every_face_has_a_family() {
        for face in [Face::Regular, Face::Bold, Face::ExtraBold, Face::Black, Face::Code] {
            assert!(crate::fonts::definitions().families.contains_key(&face.family()), "{face:?}");
        }
    }
}
