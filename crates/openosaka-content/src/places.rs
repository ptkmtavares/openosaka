//! `places.toml`: the spots of the room a mod gives a name, so that its rules, clips, decorations and shaders share one
//! set of coordinates.
//!
//! ```toml
//! [tree]
//! position = [-350, 0, 190]
//! heading = 60
//! ```
//!
//! `mod build` puts the numbers in the clips, decorations and shaders that name a place; the rules read the table `places`.

use crate::{ContentError, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

/// The file at the root of a mod.
pub const PLACES_FILE: &str = "places.toml";
/// Most bytes the file has.
pub const MAX_PLACES_BYTES: usize = 64 * 1024;
/// Most places one mod names.
const MAX_PLACES: usize = 128;
/// Longest name of a place.
const MAX_NAME: usize = 32;
/// Bounds a coordinate in room units, as for a decoration.
const MAX_POSITION: f32 = 10_000.0;
/// Bounds a heading in degrees: a full turn either way.
const MAX_HEADING: f32 = 360.0;

/// A named spot of the room.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Its `x`, `y` and `z` in room units; the floor is at `y` 0.
    pub position: [f32; 3],
    /// The way something there faces, in degrees about the vertical: 0 looks along `z`, 90 along `x`.
    #[serde(default)]
    pub heading: f32,
}

impl Place {
    /// The values a rule or a clip file reads, by name.
    pub fn fields(&self) -> [(&'static str, f32); 4] {
        let [x, y, z] = self.position;
        [("x", x), ("y", y), ("z", z), ("heading", self.heading)]
    }
}

/// The places of one mod by name; empty for a mod that names none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places(BTreeMap<String, Place>);

impl Places {
    /// Parses `places.toml`.
    ///
    /// # Errors
    ///
    /// The text is no list of places, holds too many, or a name or a number is out of bounds.
    pub fn parse(text: &str) -> Result<Self> {
        let refuse = |message: String| Err(ContentError::Contract(format!("{PLACES_FILE}: {message}")));
        if text.len() > MAX_PLACES_BYTES {
            return refuse(format!("the file exceeds {MAX_PLACES_BYTES} bytes"));
        }
        let places: BTreeMap<String, Place> =
            toml::from_str(text).map_err(|error| ContentError::Format(format!("{PLACES_FILE}: {error}")))?;
        if places.len() > MAX_PLACES {
            return refuse(format!("{} places, and at most {MAX_PLACES} are allowed", places.len()));
        }
        for (name, place) in &places {
            let word = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !word || name.len() > MAX_NAME || !name.starts_with(|c: char| c.is_ascii_lowercase()) {
                return refuse(format!(
                    "`{name}` is no name for a place: a lowercase letter, then up to {} more, digits or `_`",
                    MAX_NAME - 1
                ));
            }
            if place.position.iter().any(|v| !v.is_finite() || v.abs() > MAX_POSITION) {
                return refuse(format!("`{name}`: `position` is three numbers within ±{MAX_POSITION}"));
            }
            if !place.heading.is_finite() || place.heading.abs() > MAX_HEADING {
                return refuse(format!("`{name}`: `heading` is within ±{MAX_HEADING} degrees"));
            }
        }
        Ok(Self(places))
    }

    /// The place `name`.
    pub fn get(&self, name: &str) -> Option<&Place> {
        self.0.get(name)
    }

    /// The number `<place>.<x|y|z|heading>` names.
    pub fn number(&self, path: &str) -> Option<f32> {
        let (place, wanted) = path.split_once('.')?;
        self.get(place)?.fields().into_iter().find_map(|(field, value)| (field == wanted).then_some(value))
    }

    /// Every place with its name, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Place)> {
        self.0.iter().map(|(name, place)| (name.as_str(), place))
    }

    /// Whether the mod names no place.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_of_a_place_is_read_by_its_path() {
        let places = Places::parse("[tree]\nposition = [-350, 0, 190.5]\nheading = 60\n").unwrap();
        for (path, value) in [
            ("tree.x", Some(-350.0)),
            ("tree.z", Some(190.5)),
            ("tree.heading", Some(60.0)),
            ("tree.w", None),
            ("bush.x", None),
            ("tree", None),
        ] {
            assert_eq!(places.number(path), value, "{path}");
        }
    }

    #[test]
    fn a_file_out_of_bounds_is_refused() {
        for (case, text) in [
            ("a capital", "[Tree]\nposition = [0, 0, 0]"),
            ("a digit first", "[1st]\nposition = [0, 0, 0]"),
            ("two numbers", "[tree]\nposition = [0, 0]"),
            ("far away", "[tree]\nposition = [0, 0, 20000]"),
            ("not a number", "[tree]\nposition = [0, nan, 0]"),
            ("two turns", "[tree]\nposition = [0, 0, 0]\nheading = 720"),
            ("an unknown field", "[tree]\nposition = [0, 0, 0]\nsize = 3"),
        ] {
            assert!(Places::parse(text).is_err(), "{case}");
        }
    }
}
