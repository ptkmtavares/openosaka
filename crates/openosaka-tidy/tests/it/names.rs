//! The modern secondary physics (collider world, dress solver, shared solver, modern hair, body skin) names no asset
//! of its own. This scan lists every string literal of their non-test code that looks like a name and asserts that the
//! set is exactly [`ALLOWED`]: a new name in that code fails here until it is read from the model data instead, or (for
//! an original-format name) added to the list on purpose.
//!
//! What it reads: each file up to its trailing test module, scanned as a whole, so literals that span lines and raw
//! strings (`r#"..."#`) count like any other. What it counts: a literal of at least [`MIN_NAME`] characters with no
//! whitespace, `{`, `}`, `:` or `%`, so `"OSAKA/koshi"` and `"TV"` count. What it skips: comments (line and block),
//! attribute lines (`#[cfg(feature = "...")]`), character literals such as `'"'`, and literals that are sentences or
//! format strings (they have whitespace or braces: error messages). A name built at run time (`format!("{a}{b}")`) is
//! invisible to it.

use crate::scan::{Kind, spans, string_content};
use crate::support::{non_test_lines, sources};

/// The scene source directory the modern physics lives in, below the workspace root.
const SCENE_SOURCE: &str = "crates/openosaka-scene/src/";

/// Frozen original cloth is not modern physics.
const EXCLUDED: &[&str] = &["physics/cloth/source.rs"];

/// The name-like literals the modern code may have: none. Every body bone, room mesh, body mesh and strand radius it
/// names comes from the models' physics descriptors (`openosaka_content::physics`), and the actor is the scene's own
/// actor index.
const ALLOWED: [&str; 0] = [];

/// Shortest literal that counts as a name.
const MIN_NAME: usize = 2;

/// The string literals of `code` (attributes and comments skipped) that look like a name.
fn names(code: &str) -> Vec<String> {
    spans(code)
        .into_iter()
        .filter(|span| span.kind == Kind::Str)
        .filter(|span| {
            let line_start = code[..span.start].rfind('\n').map_or(0, |newline| newline + 1);
            !code[line_start..].trim_start().starts_with('#')
        })
        .map(|span| string_content(span.text))
        .filter(|text| {
            text.chars().count() >= MIN_NAME
                && !text.contains(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | ':' | '%'))
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_name_scan_sees_names_and_skips_sentences() {
    assert_eq!(names("const A: &str = \"TV\";\nconst B: &str = \"OSAKA/koshi\";"), ["TV", "OSAKA/koshi"]);
    assert!(names("const A: &str = \"two words\"; // \"commented\"").is_empty(), "sentences and comments do not count");
    assert_eq!(names("let a = \"first\nsecond\"; let b = \"tail\";"), ["tail"], "a multi-line literal is one sentence");
    assert_eq!(names("let a = r#\"raw \"x\" y\"#; let b = \"koshi\";"), ["koshi"], "a raw string is one literal");
    assert_eq!(names("let a = r#\"koshi\"#; let b = b\"ear\";"), ["koshi", "ear"], "raw and byte strings count");
    assert_eq!(names("/* \"commented\"\n\"still\" */ let a = \"bone\";"), ["bone"], "a block comment spans lines");
    assert_eq!(names("let q = '\"'; let a = \"bone\";"), ["bone"], "a quote character starts no literal");
    assert!(names("#[cfg(feature = \"gpu\")]\nfn f() {}").is_empty(), "attribute lines do not count");
}

#[test]
fn modern_physics_names_no_assets() {
    let modern = |path: &str| {
        path.strip_prefix(SCENE_SOURCE).is_some_and(|below| below == "physics.rs" || below.starts_with("physics/"))
    };
    for path in EXCLUDED {
        assert!(
            sources().iter().any(|(source, _)| source == &format!("{SCENE_SOURCE}{path}")),
            "excluded physics source is missing: {path}"
        );
    }
    let mut found: Vec<String> = sources()
        .iter()
        .filter(|(path, _)| {
            modern(path) && !EXCLUDED.iter().any(|excluded| *path == format!("{SCENE_SOURCE}{excluded}"))
        })
        .flat_map(|(_, text)| {
            let code: Vec<&str> = text.lines().take(non_test_lines(text)).collect();
            names(&code.join("\n"))
        })
        .collect();
    found.sort();
    found.dedup();
    assert_eq!(found, ALLOWED, "the modern physics code names an asset: read it from the model data");
}
