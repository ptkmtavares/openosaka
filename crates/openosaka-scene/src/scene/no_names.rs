//! The modern secondary physics (collider world, dress solver, shared solver, modern hair, body skin) names no asset
//! of its own. This scan lists every string literal of their non-test code that looks like a name and asserts that the set is
//! exactly [`ALLOWED`]: a new name in that code fails here until it is read from the model data instead, or (for an
//! original-format name) added to the list on purpose.
//!
//! What it reads: each file up to the `#[cfg(test)]` that opens its `mod tests` (a test-only item elsewhere in the file is
//! scanned like code). What it counts: a literal of at least [`MIN_NAME`] (2) characters with no whitespace, `{`, `}`, `:` or
//! `%`, so `"OSAKA/koshi"` and `"TV"` count. What it skips: comments, attribute lines (`#[cfg(feature = "...")]`), `'"'`
//! characters, and literals that are sentences or format strings (they have whitespace or braces: error messages). A name
//! built at run time (`format!("{a}{b}")`) is invisible to it.

/// The sources scanned.
const SOURCES: [&str; 16] = [
    include_str!("colliders.rs"),
    include_str!("colliders/garment.rs"),
    include_str!("colliders/shapes.rs"),
    include_str!("colliders/volumes.rs"),
    include_str!("colliders/world.rs"),
    include_str!("../secondary.rs"),
    include_str!("../secondary/cloth.rs"),
    include_str!("../secondary/cloth/derived.rs"),
    include_str!("../secondary/cloth/modern.rs"),
    include_str!("../secondary/hair.rs"),
    include_str!("../secondary/helpers.rs"),
    include_str!("../secondary/links.rs"),
    include_str!("../secondary/prepared.rs"),
    include_str!("../secondary_solver.rs"),
    include_str!("modern_hair.rs"),
    include_str!("body_skin.rs"),
];

/// The name-like literals the modern code may have: none. Every body bone, room mesh, body mesh and strand radius it used to
/// name now comes from the models' physics descriptors (`openosaka_content::physics`) and the actor is the scene's own actor index.
/// Baseline: 32 literals.
const ALLOWED: [&str; 0] = [];

/// Shortest literal that counts as a name.
const MIN_NAME: usize = 2;

/// The marker of the tests module of a source file.
const TESTS_MODULE: &str = "#[cfg(test)]\nmod tests";

/// The double-quoted literals of `source` before its tests module (attributes, comments and escapes skipped) that look like a name.
fn names(source: &str) -> Vec<String> {
    let code = source.split(TESTS_MODULE).next().unwrap_or(source);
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
fn each_source_has_at_most_one_tests_module_and_the_scan_cuts_there() {
    for source in SOURCES {
        assert!(source.matches(TESTS_MODULE).count() <= 1, "two tests modules: the scan would skip real code");
    }
    assert!(
        names("const A: &str = \"TV\";\nconst B: &str = \"OSAKA/koshi\";").len() == 2,
        "short and qualified names count"
    );
    assert!(names("const A: &str = \"two words\"; // \"commented\"").is_empty(), "sentences and comments do not");
}

#[test]
fn the_modern_code_names_only_the_allowed_assets() {
    let mut found: Vec<String> = SOURCES.iter().flat_map(|text| names(text)).collect();
    found.sort();
    found.dedup();
    let mut allowed: Vec<String> = ALLOWED.iter().map(|name| (*name).to_string()).collect();
    allowed.sort();
    assert_eq!(found, allowed, "the modern physics code names an asset: read it from the model data");
}
