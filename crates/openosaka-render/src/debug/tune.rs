//! Shader constants the debug tools may change without rebuilding the binary.
//!
//! A tunable is a `const NAME: f32 = value;` of the room shadow shader. Its value in the shader is the default, so the
//! shader stays the one place that holds it and its evidence; an override replaces the literal when the scene shader
//! is assembled, which happens when the scene pipelines are built. The overrides are process-wide because the shader
//! is assembled deep inside the pipeline build; only the debug tools set them, and only before an offscreen renderer
//! is built, so a window and a wallpaper always run the defaults.
use std::{
    fmt,
    sync::{Mutex, PoisonError},
};

use crate::shadow::SCENE_SHADOWS_SHADER;

/// A shader constant that can be tuned, and the range a value must lie in.
#[derive(Debug, Clone, Copy)]
pub struct Tunable {
    /// The constant's name in the shader.
    pub name: &'static str,
    /// The lowest accepted value.
    pub min: f32,
    /// The highest accepted value. Source: wide enough to reach every value tried so far plus a margin, narrow enough
    /// that a typo (`30` for `3.0`) is refused rather than drawn.
    pub max: f32,
}

/// Every tunable constant, in the order of the shader.
pub const TUNABLES: [Tunable; 8] = [
    Tunable { name: "BIAS_FLOOR", min: 0.0, max: 1.0 },
    Tunable { name: "BIAS_PER_DISTANCE", min: 0.0, max: 0.1 },
    Tunable { name: "GRAZING_BIAS", min: 0.0, max: 10.0 },
    Tunable { name: "MAX_SLOPE_BIAS", min: 0.0, max: 1.0 },
    Tunable { name: "FILTER_TEXELS", min: 0.0, max: 16.0 },
    Tunable { name: "RIGID_SPREAD", min: 0.0, max: 16.0 },
    Tunable { name: "TERMINATOR_FROM", min: -1.0, max: 1.0 },
    Tunable { name: "TERMINATOR_TO", min: -1.0, max: 1.0 },
];

/// Why a tuning was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum TuneError {
    /// No tunable has this name.
    Unknown(String),
    /// The value is not finite or lies outside the tunable's range.
    OutOfRange {
        /// The constant.
        name: &'static str,
        /// The refused value.
        value: f32,
        /// The tunable's range.
        range: (f32, f32),
    },
}

impl fmt::Display for TuneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => {
                let names: Vec<&str> = TUNABLES.iter().map(|tunable| tunable.name).collect();
                write!(f, "no tunable `{name}`; the tunables are {}", names.join(", "))
            }
            Self::OutOfRange { name, value, range } => {
                write!(f, "{name} = {value} is outside {} to {}", range.0, range.1)
            }
        }
    }
}

impl std::error::Error for TuneError {}

/// The values in force, replaced as a whole by [`set`].
static OVERRIDES: Mutex<Vec<(&'static str, f32)>> = Mutex::new(Vec::new());

/// Checks `values` and returns them keyed by the tunable's own name; a later pair replaces an earlier one.
fn checked(values: &[(String, f32)]) -> Result<Vec<(&'static str, f32)>, TuneError> {
    let mut checked: Vec<(&'static str, f32)> = Vec::new();
    for (name, value) in values {
        let tunable =
            TUNABLES.iter().find(|tunable| tunable.name == name).ok_or_else(|| TuneError::Unknown(name.clone()))?;
        if !value.is_finite() || !(tunable.min..=tunable.max).contains(value) {
            return Err(TuneError::OutOfRange { name: tunable.name, value: *value, range: (tunable.min, tunable.max) });
        }
        checked.retain(|(existing, _)| *existing != tunable.name);
        checked.push((tunable.name, *value));
    }
    Ok(checked)
}

/// Makes `values` the whole set of overrides, so an empty slice restores every default. Nothing changes when a value is
/// refused. The change reaches the scene pipelines built after it.
///
/// # Errors
///
/// A name that is not a [`TUNABLES`] entry, or a value that is not finite or outside its range.
pub fn set(values: &[(String, f32)]) -> Result<(), TuneError> {
    let checked = checked(values)?;
    *OVERRIDES.lock().unwrap_or_else(PoisonError::into_inner) = checked;
    Ok(())
}

/// The overrides in force.
pub fn current() -> Vec<(&'static str, f32)> {
    OVERRIDES.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The default of `name`: the literal its constant holds in the shader. `None` for a name that is not a tunable.
pub fn default_of(name: &str) -> Option<f32> {
    declared(SCENE_SHADOWS_SHADER, name).and_then(|(_, literal)| literal.parse().ok())
}

/// Where the declaration `const NAME: f32 = literal;` of `name` lies in `source` (the byte range of the literal), and
/// the literal.
fn declared<'a>(source: &'a str, name: &str) -> Option<(std::ops::Range<usize>, &'a str)> {
    let head = format!("const {name}: f32 = ");
    let start = source.find(&head)? + head.len();
    let end = start + source[start..].find(';')?;
    Some((start..end, &source[start..end]))
}

/// `source` with the overrides in force written into its constants.
pub(crate) fn apply(source: &str) -> String {
    apply_values(source, &current())
}

/// `source` with `values` written into its constants; a name `source` does not declare is skipped.
fn apply_values(source: &str, values: &[(&str, f32)]) -> String {
    let mut out = source.to_owned();
    for (name, value) in values {
        if let Some((range, _)) = declared(&out, name) {
            out.replace_range(range, &format!("{value:?}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tunable_is_a_constant_of_the_shader_with_a_default_inside_its_range() {
        for tunable in TUNABLES {
            let head = format!("const {}: f32 = ", tunable.name);
            assert_eq!(SCENE_SHADOWS_SHADER.matches(&head).count(), 1, "{} is declared once", tunable.name);
            let default = default_of(tunable.name).unwrap_or_else(|| panic!("{} has no literal default", tunable.name));
            assert!((tunable.min..=tunable.max).contains(&default), "{}: default {default}", tunable.name);
        }
        assert_eq!(default_of("NOT_A_CONSTANT"), None);
    }

    #[test]
    fn an_override_rewrites_its_own_constant_and_nothing_else() {
        let tuned = apply_values(SCENE_SHADOWS_SHADER, &[("RIGID_SPREAD", 5.5), ("BIAS_FLOOR", 0.0001)]);
        let changed: Vec<(&str, &str)> =
            SCENE_SHADOWS_SHADER.lines().zip(tuned.lines()).filter(|(before, after)| before != after).collect();
        assert_eq!(
            changed,
            [
                ("const BIAS_FLOOR: f32 = 0.04;", "const BIAS_FLOOR: f32 = 0.0001;"),
                ("const RIGID_SPREAD: f32 = 3.0;", "const RIGID_SPREAD: f32 = 5.5;"),
            ]
        );
        assert_eq!(SCENE_SHADOWS_SHADER.lines().count(), tuned.lines().count());
    }

    #[test]
    fn a_whole_number_override_is_still_a_float_literal() {
        let tuned = apply_values(SCENE_SHADOWS_SHADER, &[("FILTER_TEXELS", 4.0)]);
        assert!(tuned.contains("const FILTER_TEXELS: f32 = 4.0;"), "WGSL would read `4` as an integer");
    }

    #[test]
    fn values_are_checked_before_any_is_kept() {
        let refusals: [(&[(&str, f32)], &str); 4] = [
            (&[("RIGID_SPREAD", 3.0), ("NOPE", 1.0)], "no tunable `NOPE`"),
            (&[("RIGID_SPREAD", 99.0)], "RIGID_SPREAD = 99 is outside 0 to 16"),
            (&[("RIGID_SPREAD", f32::NAN)], "RIGID_SPREAD = NaN"),
            (&[("TERMINATOR_FROM", -1.5)], "TERMINATOR_FROM = -1.5"),
        ];
        for (values, expected) in refusals {
            let values: Vec<(String, f32)> = values.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect();
            let error = checked(&values).unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
        }
        let accepted = checked(&[("RIGID_SPREAD".into(), 1.0), ("RIGID_SPREAD".into(), 2.0)]).unwrap();
        assert_eq!(accepted, [("RIGID_SPREAD", 2.0)], "the later value replaces the earlier");
    }
}
