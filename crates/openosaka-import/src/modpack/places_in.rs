//! The `places.toml` of a mod: the spots its files name, put as numbers into the declarations and shaders that use them.

use super::build::content_error;
use super::install::ModSource;
use super::reject;
use crate::Result;
use openosaka_content::{MAX_PLACES_BYTES, PLACES_FILE, Places};

/// The places of the mod whose files are `files`; none for a mod without the file.
pub(super) fn read(files: &[String], source: &mut ModSource) -> Result<Places> {
    if !files.iter().any(|rel| rel == PLACES_FILE) {
        return Ok(Places::default());
    }
    let bytes = source.read(PLACES_FILE)?;
    if bytes.len() > MAX_PLACES_BYTES {
        return Err(reject(format!("{PLACES_FILE}: the file exceeds {MAX_PLACES_BYTES} bytes")));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| reject(format!("{PLACES_FILE}: not UTF-8")))?;
    Places::parse(text).map_err(content_error)
}

/// The text of a `decor/<slug>.toml` with the place its `position` names, if it names one, as three numbers. A text that
/// is not TOML is left to the parser of the declaration.
pub(super) fn into_decoration(text: String, places: &Places) -> Result<String> {
    let Ok(mut declaration) = text.parse::<toml::Table>() else { return Ok(text) };
    let Some(toml::Value::String(name)) = declaration.get("position") else { return Ok(text) };
    let place = places.get(name).ok_or_else(|| reject(format!("position: {PLACES_FILE} names no place `{name}`")))?;
    let numbers = place.position.map(|value| toml::Value::Float(f64::from(value)));
    declaration.insert("position".to_owned(), toml::Value::Array(numbers.to_vec()));
    Ok(declaration.to_string())
}

/// The text of a shader followed by the constant `place_<name>`, a `vec3<f32>`, of each place it uses.
pub(super) fn into_shader(mut text: String, places: &Places) -> String {
    let used = |name: &str| {
        text.match_indices(name).any(|(at, _)| {
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            !text[..at].ends_with(word) && !text[at + name.len()..].starts_with(word)
        })
    };
    let constants: String = places
        .iter()
        .map(|(name, place)| (format!("place_{name}"), place.position))
        .filter(|(name, _)| used(name))
        .map(|(name, [x, y, z])| format!("\nconst {name} = vec3<f32>({x:?}, {y:?}, {z:?});"))
        .collect();
    if !constants.is_empty() {
        text.push_str(&constants);
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places::parse("[tree]\nposition = [-350, 0, 190.5]\n[tree_top]\nposition = [1, 2, 3]").unwrap()
    }

    #[test]
    fn a_shader_is_given_the_places_it_names_and_no_others() {
        let shaded = into_shader("let d = distance(p, place_tree);".to_owned(), &places());
        assert!(shaded.ends_with("\nconst place_tree = vec3<f32>(-350.0, 0.0, 190.5);\n"), "{shaded}");
        assert!(!shaded.contains("place_tree_top"), "{shaded}");
        let plain = "fn my_place_tree() {}";
        assert_eq!(into_shader(plain.to_owned(), &places()), plain);
    }

    #[test]
    fn a_decoration_stands_at_the_place_it_names() {
        let placed = into_decoration("position = \"tree\"\ncycle_ticks = 40".to_owned(), &places()).unwrap();
        let placed: toml::Table = placed.parse().unwrap();
        assert_eq!(placed["position"].as_array().unwrap()[2].as_float(), Some(190.5));
        assert_eq!(placed["cycle_ticks"].as_integer(), Some(40));
        let written = "# kept\nposition = [1.0, 2.0, 3.0]\n";
        assert_eq!(into_decoration(written.to_owned(), &places()).unwrap(), written);
        assert!(into_decoration("position = \"bush\"".to_owned(), &places()).is_err());
    }
}
