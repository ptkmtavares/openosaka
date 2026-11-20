//! The modern secondary physics (collider world, dress solver, shared solver, modern hair, body skin) names no asset
//! of its own. This scan lists every string literal of their non-test code that looks like a name and asserts that the
//! set is exactly [`ALLOWED`]: a new name in that code fails here until it is read from the model data instead, or (for
//! an original-format name) added to the list on purpose.
//!
//! What it reads: each file up to its trailing test module. What it counts: a literal of at least [`MIN_NAME`]
//! characters with no whitespace, `{`, `}`, `:` or `%`, so `"OSAKA/koshi"` and `"TV"` count. What it skips: comments,
//! attribute lines (`#[cfg(feature = "...")]`), `'"'` characters, and literals that are sentences or format strings
//! (they have whitespace or braces: error messages). A name built at run time (`format!("{a}{b}")`) is invisible to it.

use std::fs;

use crate::support::{non_test_lines, root};

/// The sources scanned, below `crates/openosaka-scene/src/`.
const SOURCES: [&str; 16] = [
    "physics.rs",
    "physics/body_skin.rs",
    "physics/cloth.rs",
    "physics/cloth/derived.rs",
    "physics/cloth/modern.rs",
    "physics/colliders.rs",
    "physics/colliders/garment.rs",
    "physics/colliders/shapes.rs",
    "physics/colliders/volumes.rs",
    "physics/colliders/world.rs",
    "physics/hair.rs",
    "physics/helper_colliders.rs",
    "physics/links.rs",
    "physics/modern_hair.rs",
    "physics/prepared.rs",
    "physics/solver.rs",
];

/// The name-like literals the modern code may have: none. Every body bone, room mesh, body mesh and strand radius it
/// names comes from the models' physics descriptors (`openosaka_content::physics`), and the actor is the scene's own
/// actor index.
const ALLOWED: [&str; 0] = [];

/// Shortest literal that counts as a name.
const MIN_NAME: usize = 2;

/// The double-quoted literals of `code` (attributes, comments and escapes skipped) that look like a name.
fn names(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in code.lines().filter(|line| !line.trim_start().starts_with('#')) {
        let mut chars = line.chars().peekable();
        let mut literal: Option<String> = None;
        while let Some(c) = chars.next() {
            match (&mut literal, c) {
                (None, '/') if chars.peek() == Some(&'/') => break,
                (None, '\'') if chars.peek() == Some(&'"') => {
                    // A `'"'` char literal is not a string.
                    chars.next();
                    chars.next();
                }
                (None, '"') => literal = Some(String::new()),
                (Some(_), '"') => {
                    if let Some(text) = literal.take()
                        && text.chars().count() >= MIN_NAME
                        && !text.contains(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | ':' | '%'))
                    {
                        found.push(text);
                    }
                }
                (Some(text), '\\') => {
                    text.push(c);
                    if let Some(next) = chars.next() {
                        text.push(next);
                    }
                }
                (Some(text), c) => text.push(c),
                (None, _) => {}
            }
        }
    }
    found
}

#[test]
fn the_name_scan_sees_names_and_skips_sentences() {
    assert_eq!(names("const A: &str = \"TV\";\nconst B: &str = \"OSAKA/koshi\";"), ["TV", "OSAKA/koshi"]);
    assert!(names("const A: &str = \"two words\"; // \"commented\"").is_empty(), "sentences and comments do not count");
}

#[test]
fn modern_physics_names_no_assets() {
    let src = root().join("crates/openosaka-scene/src");
    let mut found: Vec<String> = SOURCES
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(src.join(path)).expect("scanned source is readable");
            let code: Vec<&str> = text.lines().take(non_test_lines(&text)).collect();
            names(&code.join("\n"))
        })
        .collect();
    found.sort();
    found.dedup();
    assert_eq!(found, ALLOWED, "the modern physics code names an asset: read it from the model data");
}
