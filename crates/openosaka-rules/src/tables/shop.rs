//! The TV shop's and the ending scene's timing.

use super::TableDefs;
use crate::read::{only_fields, required_floats, required_number, required_text, required_whole};
use crate::vm::ScriptError;
use mlua::Table;

/// The TV shop's clips, timing and money dial.
#[derive(Debug, Clone)]
pub struct ShopTuning {
    /// The clip group of the normal offer pose (source member `TSU_HANTV`).
    pub normal_clip: String,
    /// The clip group of the open frame at `t = 0` (member `TSU_HANTVENDING`).
    pub ending_clip: String,
    /// The sale-board clip group (member `TVANIMATETEXTURE`).
    pub animate_clip: String,
    /// Money units per millisecond the displayed balance approaches the wallet at.
    pub countdown_rate: f32,
    /// Milliseconds before the completed or expired offer closes.
    pub close_after_ms: f32,
    /// What the item spin gains per shop update.
    pub spin_step: f32,
    /// Rate assigned to each dial wheel when it is loaded.
    pub dial_initial_rate: f32,
    /// Scale of a wheel's elapsed time into the easing phase.
    pub dial_ease_rate: f32,
    /// Phase at which a wheel reaches its target without easing.
    pub dial_ease_limit: f32,
    /// Initial amplitude of a wheel's eased offset.
    pub dial_ease_base: f32,
    /// Decrease of that amplitude per phase unit.
    pub dial_ease_curve_rate: f32,
    /// Angular scale of the easing cosine.
    pub dial_ease_angle: f32,
}

/// The ending scene's clip, timers, counters and smoke particles.
#[derive(Debug, Clone)]
pub struct EndingTuning {
    /// The end-roll clip group.
    pub roll_group: String,
    /// The roll's animation speed (`animParam`).
    pub roll_speed: f32,
    /// The camera distance Init sets.
    pub camera_distance: f32,
    /// How long Init lasts, in milliseconds.
    pub init_duration_ms: f32,
    /// The eye override Init writes.
    pub camera_eye: [f32; 3],
    /// When FadeOut's mask starts, in milliseconds.
    pub fade_out_mask_start_ms: f32,
    /// When FadeOut's mask ends.
    pub fade_out_mask_end_ms: f32,
    /// When FadeOut ends.
    pub fade_out_end_ms: f32,
    /// When FadeIn's mask starts.
    pub fade_in_mask_start_ms: f32,
    /// When FadeIn's mask ends, and FadeIn with it.
    pub fade_in_mask_end_ms: f32,
    /// The EndRoll update from which the scene freezes.
    pub freeze_from_roll_update: u32,
    /// The Exit update that finishes the scene.
    pub exit_last_update: u32,
    /// Start of the smoke emission segment.
    pub emission_start: [f32; 3],
    /// End of the smoke emission segment.
    pub emission_end: [f32; 3],
    /// Puff size while a particle has not started.
    pub hidden_size: f32,
}

fn declared_twice(what: &str) -> ScriptError {
    ScriptError::invalid(format!("{what} is declared twice"))
}

/// A number field as binary32: finite in `f64` and still finite after the cast.
fn single(prototype: &Table, field: &str, what: &str) -> Result<f32, ScriptError> {
    let value = required_number(prototype, field, what)? as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ScriptError::invalid(format!("{what}: `{field}` does not fit binary32")))
    }
}

/// A `single` that must be above zero.
fn positive(prototype: &Table, field: &str, what: &str) -> Result<f32, ScriptError> {
    let value = single(prototype, field, what)?;
    if value > 0.0 { Ok(value) } else { Err(ScriptError::invalid(format!("{what}: `{field}` must be above zero"))) }
}

/// A list of `N` numbers as binary32, each finite.
fn singles<const N: usize>(prototype: &Table, field: &str, what: &str) -> Result<[f32; N], ScriptError> {
    let list = required_floats::<N>(prototype, field, what)?;
    if list.iter().all(|value| value.is_finite()) {
        Ok(list)
    } else {
        Err(ScriptError::invalid(format!("{what}: `{field}` does not fit binary32")))
    }
}

pub(super) fn declare_shop(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(
        prototype,
        &[
            "type",
            "name",
            "normal_clip",
            "ending_clip",
            "animate_clip",
            "countdown_rate",
            "close_after_ms",
            "spin_step",
            "dial_initial_rate",
            "dial_ease_rate",
            "dial_ease_limit",
            "dial_ease_base",
            "dial_ease_curve_rate",
            "dial_ease_angle",
        ],
        what,
    )?;
    let shop = ShopTuning {
        normal_clip: required_text(prototype, "normal_clip", what)?,
        ending_clip: required_text(prototype, "ending_clip", what)?,
        animate_clip: required_text(prototype, "animate_clip", what)?,
        // A countdown that does not move the balance never ends the payment, and the offer never closes.
        countdown_rate: positive(prototype, "countdown_rate", what)?,
        close_after_ms: single(prototype, "close_after_ms", what)?,
        spin_step: single(prototype, "spin_step", what)?,
        dial_initial_rate: single(prototype, "dial_initial_rate", what)?,
        dial_ease_rate: positive(prototype, "dial_ease_rate", what)?,
        dial_ease_limit: single(prototype, "dial_ease_limit", what)?,
        dial_ease_base: single(prototype, "dial_ease_base", what)?,
        dial_ease_curve_rate: single(prototype, "dial_ease_curve_rate", what)?,
        dial_ease_angle: single(prototype, "dial_ease_angle", what)?,
    };
    if shop.close_after_ms < 0.0 {
        return Err(ScriptError::invalid(format!("{what}: `close_after_ms` is negative")));
    }
    if defs.shop.replace(shop).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}

pub(super) fn declare_ending(defs: &mut TableDefs, prototype: &Table, what: &str) -> Result<(), ScriptError> {
    only_fields(
        prototype,
        &[
            "type",
            "name",
            "roll_group",
            "roll_speed",
            "camera_distance",
            "init_duration_ms",
            "camera_eye",
            "fade_out_mask_start_ms",
            "fade_out_mask_end_ms",
            "fade_out_end_ms",
            "fade_in_mask_start_ms",
            "fade_in_mask_end_ms",
            "freeze_from_roll_update",
            "exit_last_update",
            "emission_start",
            "emission_end",
            "hidden_size",
        ],
        what,
    )?;
    let count = |field: &str| required_whole(prototype, field, u32::MAX, what);
    let ending = EndingTuning {
        roll_group: required_text(prototype, "roll_group", what)?,
        // A roll that does not advance never ends the credits.
        roll_speed: positive(prototype, "roll_speed", what)?,
        camera_distance: single(prototype, "camera_distance", what)?,
        init_duration_ms: single(prototype, "init_duration_ms", what)?,
        camera_eye: singles(prototype, "camera_eye", what)?,
        fade_out_mask_start_ms: single(prototype, "fade_out_mask_start_ms", what)?,
        fade_out_mask_end_ms: single(prototype, "fade_out_mask_end_ms", what)?,
        fade_out_end_ms: single(prototype, "fade_out_end_ms", what)?,
        fade_in_mask_start_ms: single(prototype, "fade_in_mask_start_ms", what)?,
        fade_in_mask_end_ms: single(prototype, "fade_in_mask_end_ms", what)?,
        freeze_from_roll_update: count("freeze_from_roll_update")?,
        exit_last_update: count("exit_last_update")?,
        emission_start: singles(prototype, "emission_start", what)?,
        emission_end: singles(prototype, "emission_end", what)?,
        hidden_size: single(prototype, "hidden_size", what)?,
    };
    // A fade ramps from its start to its end: equal bounds would divide by zero.
    if ending.fade_out_mask_start_ms >= ending.fade_out_mask_end_ms {
        return Err(ScriptError::invalid(format!("{what}: the fade-out mask must end after it starts")));
    }
    if ending.fade_in_mask_start_ms >= ending.fade_in_mask_end_ms {
        return Err(ScriptError::invalid(format!("{what}: the fade-in mask must end after it starts")));
    }
    if defs.ending.replace(ending).is_some() {
        return Err(declared_twice(what));
    }
    Ok(())
}
