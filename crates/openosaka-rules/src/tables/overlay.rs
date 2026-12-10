//! The overlay scenes' constants and the settings menu's layout: the light every overlay draw carries, the room's light
//! owner, the menu's hit rectangles, number layout and node tables.

use super::TableDefs;
use crate::read::{only_fields, required_floats, required_number, required_strings, required_text, required_whole};
use crate::registry;
use crate::vm::ScriptError;
use mlua::Table;

/// Stars of the menu: three resolutions, three shapes and four settings with two values each.
const STARS: usize = 16;
/// Digit glyph nodes of the menu: `0` to `9`.
const DIGITS: usize = 10;
/// The name of the room's light owner, the scene root the point light hangs under. Source: `00452d30`.
const LIGHT_OWNER: &str = "renderPntLightTransRoom";

/// The constants every overlay draw carries.
#[derive(Debug, Clone, Copy)]
pub struct OverlayLightDef {
    /// Ambient colour of the overlay draws. Source: vertex constant `c74` (`vs_c74_c84`), measured.
    pub ambient: [f32; 4],
    /// Diffuse colour of the overlay draws. Source: vertex constant `c75` (`vs_c74_c84`), measured.
    pub diffuse: [f32; 4],
    /// World light direction. Source: vertex constant `c84.xyz` (`vs_c74_c84`), measured.
    pub direction: [f32; 3],
    /// Fixed point the speech balloon's tip is projected from, in world units. Source: `00466780`.
    pub balloon_anchor: [f32; 3],
}

/// The light-point transform owner of the room. Source: `00452d30`.
#[derive(Debug, Clone)]
pub struct LightOwnerDef {
    /// The transform's name.
    pub transform: String,
    /// Its root scalars: translation, rotation and scale.
    pub root_scalars: [f32; 9],
}

/// A setting value a menu star sets when chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSettingDef {
    /// Canvas size, 0 to 2.
    Resolution(u8),
    /// Window shape, 0 to 2.
    Shape(u8),
    /// Window position fixed.
    Fix(bool),
    /// Window kept above other windows.
    Topmost(bool),
    /// Automatic camera.
    Camera(bool),
    /// Hirahira effect.
    Hirahira(bool),
    /// Audio.
    Sound(bool),
}

/// A button of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuButtonDef {
    /// Opens the initialize dialog.
    Initialize,
    /// Opens the quit dialog.
    Quit,
    /// Closes the menu.
    Decide,
}

/// A confirmation dialog of the panel, named by its opener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuDialogDef {
    /// Confirm quitting.
    Quit,
    /// Confirm resetting the progression.
    Initialize,
}

/// A setting star: its node and where it sits.
#[derive(Debug, Clone)]
pub struct StarDef {
    /// The star's node.
    pub node: String,
    /// The value it sets.
    pub setting: MenuSettingDef,
    /// Node translation, model X then Z.
    pub centre: [f32; 2],
}

/// A button of the panel with its two nodes.
#[derive(Debug, Clone)]
pub struct ButtonDef {
    /// Which button.
    pub target: MenuButtonDef,
    /// The node drawn without the pointer in the rectangle.
    pub normal: String,
    /// The node drawn with the pointer in the rectangle.
    pub over: String,
    /// Node translation, model X then Z.
    pub centre: [f32; 2],
}

/// A confirmation dialog.
#[derive(Debug, Clone)]
pub struct DialogDef {
    /// The dialog.
    pub opener: MenuDialogDef,
    /// The frame node.
    pub frame: String,
    /// The dialog node's X and Z.
    pub centre: [f32; 2],
    /// The cancel button's off and over nodes.
    pub cancel: [String; 2],
    /// The OK button's off and over nodes.
    pub ok: [String; 2],
}

/// The panel's measurements, in model units.
#[derive(Debug, Clone)]
pub struct MenuLayoutDef {
    /// Width of the authored layout. Source: `0042a8b0`.
    pub reference_width: f32,
    /// Half-size of a star's hit rectangle. Source: `0042a950`.
    pub star_half: [f32; 2],
    /// Half-size of a panel button's hit rectangle. Source: `0042a950`.
    pub button_half: [f32; 2],
    /// Half-size of a dialog button's hit rectangle. Source: `0042a950`.
    pub dialog_button_half: [f32; 2],
    /// The dialog cancel button's translation relative to its dialog. Source: the `InitializecancelOVER` node.
    pub dialog_cancel: [f32; 2],
    /// The dialog OK button's translation relative to its dialog. Source: the `InitializeokOVER` node.
    pub dialog_ok: [f32; 2],
    /// Right edge and row of the balance digits. Source: `0042b460`.
    pub money_right: [f32; 2],
    /// Right edge and row of the progress digits. Source: `0042b460`.
    pub percent_right: [f32; 2],
    /// Position of the yen sign node. Source: `0042b460`.
    pub yen_at: [f32; 2],
    /// Position of the percent sign node. Source: `0042b460`.
    pub percent_sign_at: [f32; 2],
    /// Advance of a digit glyph. Source: `0042b460`.
    pub digit_advance: f32,
    /// Advance of the point and comma glyphs. Source: `0042b460`.
    pub punctuation_advance: f32,
    /// The largest balance the menu prints (the source clamps to it). Source: the menu's number layout, `0042b460`.
    pub balance_max: u32,
    /// The glyph nodes of the digits `0` to `9`. Source: the `CONFIGMENU` group nodes `n0`..`n9`.
    pub digit_nodes: Vec<String>,
    /// The glyph node of the point. Source: the `CONFIGMENU` node `nConma`.
    pub point_node: String,
    /// The glyph node of the comma. Source: the `CONFIGMENU` node `nKanma`.
    pub comma_node: String,
}

/// What the overlay scenes declared.
#[derive(Debug, Default, Clone)]
pub struct OverlayDefs {
    /// The constants of the overlay draws.
    pub light: Option<OverlayLightDef>,
    /// The room's light owner.
    pub light_owner: Option<LightOwnerDef>,
    /// The panel's measurements.
    pub menu: Option<MenuLayoutDef>,
    /// The setting stars, in node order.
    pub stars: Vec<StarDef>,
    /// The panel buttons, left to right.
    pub buttons: Vec<ButtonDef>,
    /// The confirmation dialogs.
    pub dialogs: Vec<DialogDef>,
}

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

fn finite_vectors(what: &str, vectors: &[&[f32]]) -> Result<(), ScriptError> {
    if vectors.iter().any(|vector| vector.iter().any(|lane| !lane.is_finite())) {
        return Err(ScriptError::invalid(format!("{what}: a number is not finite")));
    }
    Ok(())
}

pub(super) fn declare_overlay_light(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("overlay_light"), what)?;
    let light = OverlayLightDef {
        ambient: required_floats(prototype, "ambient", what)?,
        diffuse: required_floats(prototype, "diffuse", what)?,
        direction: required_floats(prototype, "direction", what)?,
        balloon_anchor: required_floats(prototype, "balloon_anchor", what)?,
    };
    finite_vectors(what, &[&light.ambient, &light.diffuse, &light.direction, &light.balloon_anchor])?;
    if defs.overlay.light.replace(light).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

pub(super) fn declare_light_owner(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &registry::accepted("light_owner"), what)?;
    if name != LIGHT_OWNER {
        return Err(ScriptError::invalid(format!("{what}: the light owner is named `{LIGHT_OWNER}`")));
    }
    let root_scalars = required_floats(prototype, "root_scalars", what)?;
    finite_vectors(what, &[&root_scalars])?;
    if root_scalars[6..].iter().any(|scale| *scale <= 0.0) {
        return Err(ScriptError::invalid(format!("{what}: the scale of the root must be above zero")));
    }
    let owner = LightOwnerDef { transform: name.to_owned(), root_scalars };
    if defs.overlay.light_owner.replace(owner).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

pub(super) fn declare_menu_layout(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(
        prototype,
        &[
            "type",
            "name",
            "reference_width",
            "star_half",
            "button_half",
            "dialog_button_half",
            "dialog_cancel",
            "dialog_ok",
            "money_right",
            "percent_right",
            "yen_at",
            "percent_sign_at",
            "digit_advance",
            "punctuation_advance",
            "balance_max",
            "digit_nodes",
            "point_node",
            "comma_node",
        ],
        what,
    )?;
    let layout = MenuLayoutDef {
        reference_width: required_number(prototype, "reference_width", what)? as f32,
        star_half: required_floats(prototype, "star_half", what)?,
        button_half: required_floats(prototype, "button_half", what)?,
        dialog_button_half: required_floats(prototype, "dialog_button_half", what)?,
        dialog_cancel: required_floats(prototype, "dialog_cancel", what)?,
        dialog_ok: required_floats(prototype, "dialog_ok", what)?,
        money_right: required_floats(prototype, "money_right", what)?,
        percent_right: required_floats(prototype, "percent_right", what)?,
        yen_at: required_floats(prototype, "yen_at", what)?,
        percent_sign_at: required_floats(prototype, "percent_sign_at", what)?,
        digit_advance: required_number(prototype, "digit_advance", what)? as f32,
        punctuation_advance: required_number(prototype, "punctuation_advance", what)? as f32,
        balance_max: required_whole(prototype, "balance_max", u32::MAX, what)?,
        digit_nodes: required_strings(prototype, "digit_nodes", what)?,
        point_node: required_text(prototype, "point_node", what)?,
        comma_node: required_text(prototype, "comma_node", what)?,
    };
    finite_vectors(
        what,
        &[
            &[layout.reference_width, layout.digit_advance, layout.punctuation_advance],
            &layout.star_half,
            &layout.button_half,
            &layout.dialog_button_half,
            &layout.dialog_cancel,
            &layout.dialog_ok,
            &layout.money_right,
            &layout.percent_right,
            &layout.yen_at,
            &layout.percent_sign_at,
        ],
    )?;
    if layout.reference_width <= 0.0 {
        return Err(ScriptError::invalid(format!("{what}: `reference_width` must be above zero")));
    }
    if layout.digit_nodes.len() != DIGITS {
        return Err(ScriptError::invalid(format!("{what}: `digit_nodes` names the {DIGITS} digit glyphs")));
    }
    if defs.overlay.menu.replace(layout).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

fn centre(prototype: &Table, what: &str) -> Result<[f32; 2], ScriptError> {
    let centre = required_floats(prototype, "centre", what)?;
    finite_vectors(what, &[&centre])?;
    Ok(centre)
}

pub(super) fn declare_menu_star(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "setting", "value", "centre"], what)?;
    let setting = required_text(prototype, "setting", what)?;
    let index = || required_whole(prototype, "value", 2, what).map(|value| value as u8);
    let flag = || crate::read::required_flag(prototype, "value", what);
    let setting = match setting.as_str() {
        "resolution" => MenuSettingDef::Resolution(index()?),
        "shape" => MenuSettingDef::Shape(index()?),
        "fix" => MenuSettingDef::Fix(flag()?),
        "topmost" => MenuSettingDef::Topmost(flag()?),
        "camera" => MenuSettingDef::Camera(flag()?),
        "hirahira" => MenuSettingDef::Hirahira(flag()?),
        "sound" => MenuSettingDef::Sound(flag()?),
        _ => {
            return Err(ScriptError::invalid(format!(
                "{what}: the setting `{setting}` is not one of resolution, shape, fix, topmost, camera, hirahira, sound"
            )));
        }
    };
    if defs.overlay.stars.iter().any(|star| star.node == name || star.setting == setting) {
        return Err(declared_twice(what));
    }
    defs.overlay.stars.push(StarDef { node: name.to_owned(), setting, centre: centre(prototype, what)? });
    Ok(())
}

pub(super) fn declare_menu_button(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "normal", "over", "centre"], what)?;
    let target = match name {
        "initialize" => MenuButtonDef::Initialize,
        "quit" => MenuButtonDef::Quit,
        "decide" => MenuButtonDef::Decide,
        _ => return Err(ScriptError::invalid(format!("{what}: the buttons are initialize, quit and decide"))),
    };
    if defs.overlay.buttons.iter().any(|button| button.target == target) {
        return Err(declared_twice(what));
    }
    defs.overlay.buttons.push(ButtonDef {
        target,
        normal: required_text(prototype, "normal", what)?,
        over: required_text(prototype, "over", what)?,
        centre: centre(prototype, what)?,
    });
    Ok(())
}

fn node_pair(prototype: &Table, field: &str, what: &str) -> Result<[String; 2], ScriptError> {
    <[String; 2]>::try_from(required_strings(prototype, field, what)?)
        .map_err(|_| ScriptError::invalid(format!("{what}: `{field}` is the off and over node names")))
}

pub(super) fn declare_menu_dialog(
    defs: &mut TableDefs,
    prototype: &Table,
    name: &str,
    what: &str,
) -> Result<(), ScriptError> {
    only_fields(prototype, &["type", "name", "frame", "centre", "cancel", "ok"], what)?;
    let opener = match name {
        "quit" => MenuDialogDef::Quit,
        "initialize" => MenuDialogDef::Initialize,
        _ => return Err(ScriptError::invalid(format!("{what}: the dialogs are quit and initialize"))),
    };
    let dialog = DialogDef {
        opener,
        frame: required_text(prototype, "frame", what)?,
        centre: centre(prototype, what)?,
        cancel: node_pair(prototype, "cancel", what)?,
        ok: node_pair(prototype, "ok", what)?,
    };
    if defs.overlay.dialogs.iter().any(|declared| declared.opener == opener) {
        return Err(declared_twice(what));
    }
    defs.overlay.dialogs.push(dialog);
    Ok(())
}

impl TableDefs {
    /// Fails on overlay scenes without the constants, the light owner, the panel's layout, its sixteen stars, its three
    /// buttons or its two dialogs.
    pub(super) fn check_overlay(&self) -> Result<(), ScriptError> {
        let overlay = &self.overlay;
        let missing = |what: &str| Err(ScriptError::invalid(format!("{what} is missing")));
        if overlay.light.is_none() {
            return missing("the overlay light");
        }
        if overlay.light_owner.is_none() {
            return missing("the light owner");
        }
        if overlay.menu.is_none() {
            return missing("the menu layout");
        }
        for (what, found, wanted) in [
            ("menu stars", overlay.stars.len(), STARS),
            ("menu buttons", overlay.buttons.len(), 3),
            ("menu dialogs", overlay.dialogs.len(), 2),
        ] {
            if found != wanted {
                return Err(ScriptError::invalid(format!("{found} {what}, the menu has {wanted}")));
            }
        }
        Ok(())
    }

    /// The constants of the overlay draws; `check` refused the tables without them.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the overlay light")]
    pub fn overlay_light(&self) -> OverlayLightDef {
        self.overlay.light.expect("`check` found the overlay light")
    }

    /// The room's light owner; `check` refused the tables without it.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the light owner")]
    pub fn light_owner(&self) -> &LightOwnerDef {
        self.overlay.light_owner.as_ref().expect("`check` found the light owner")
    }

    /// The menu's measurements; `check` refused the tables without them.
    #[expect(clippy::expect_used, reason = "`check` refused the tables without the menu layout")]
    pub fn menu(&self) -> &MenuLayoutDef {
        self.overlay.menu.as_ref().expect("`check` found the menu layout")
    }
}
