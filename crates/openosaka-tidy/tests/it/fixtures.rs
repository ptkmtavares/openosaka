//! The tier-2 variables are read only through `openosaka-testkit`, the fidelity ones only by the fidelity suites, and a
//! test that reads one says so in its `#[ignore]`.

use crate::scan::{Kind, masked, spans, string_content};
use crate::support::{NEED_PHRASES, fail_on, ignore_reasons, root, sources};

/// The variables that point tier-2 tests at local data. A test reads them only through `openosaka-testkit`.
const FIXTURE_VARIABLES: &[&str] =
    &["OPENOSAKA_CONTENT", "OPENOSAKA_ORIGINAL", "OPENOSAKA_RUNTIME", "OPENOSAKA_REVERSE"];

/// The testkit and the app debug command that documents a fixture variable in its help.
const FIXTURE_READERS: &[&str] =
    &["crates/openosaka-app/src/debug/reference/sample.rs", "crates/openosaka-testkit/src/fixtures.rs"];

/// The `openosaka-testkit` fixture accessors and the variable each reads (`fixture_root` takes the variable as an
/// argument).
const ACCESSORS: &[(&str, Option<&str>)] = &[
    ("content", Some("OPENOSAKA_CONTENT")),
    ("original", Some("OPENOSAKA_ORIGINAL")),
    ("runtime", Some("OPENOSAKA_RUNTIME")),
    ("reverse", Some("OPENOSAKA_REVERSE")),
    ("fixture_root", None),
];

/// The accessors only the fidelity suites (`tests/it/fidelity/`) may call.
const FIDELITY_ACCESSORS: &[&str] = &["runtime", "reverse", "fixture_root"];

/// The importer's directory: its tests alone may call `original()`.
const IMPORTER_DIRECTORY: &str = "crates/openosaka-import/";

fn is_identifier_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the masked `code` calls `name` as a free function: `name(` not part of a longer name, path or method call.
fn calls(code: &str, name: &str) -> bool {
    code.match_indices(&format!("{name}(")).any(|(index, _)| {
        let before = code[..index].trim_end();
        !before.ends_with(is_identifier_char) && !before.ends_with([':', '.']) && !before.ends_with("fn")
    })
}

/// The variable of [`FIXTURE_VARIABLES`] that `text` reads from the environment: its name is a string literal and the
/// code calls `var` or `var_os` (the argument may be a constant).
fn reads_variable(text: &str) -> Option<&'static str> {
    let code = masked(text);
    if !calls(&code, "var") && !calls(&code, "var_os") && !code.contains("env::var(") && !code.contains("env::var_os(")
    {
        return None;
    }
    let literals: Vec<&str> =
        spans(text).into_iter().filter(|span| span.kind == Kind::Str).map(|span| string_content(span.text)).collect();
    FIXTURE_VARIABLES.iter().copied().find(|variable| literals.contains(variable))
}

/// The accessors of [`ACCESSORS`] that the masked `code` calls through `openosaka_testkit`, by path or by import.
fn testkit_calls(code: &str) -> Vec<&'static str> {
    let imported: Vec<&str> = code
        .match_indices("use openosaka_testkit::")
        .flat_map(|(index, _)| {
            code[index..].split(';').next().unwrap_or_default().split(|c: char| !is_identifier_char(c))
        })
        .collect();
    ACCESSORS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| {
            code.contains(&format!("openosaka_testkit::{name}(")) || (imported.contains(name) && calls(code, name))
        })
        .collect()
}

/// What is wrong with how a file reads tier-2 data through the testkit.
fn accessor_problems(path: &str, text: &str) -> Vec<String> {
    let code = masked(text);
    let reasons = ignore_reasons(text);
    let mut problems = vec![];
    for name in testkit_calls(&code) {
        if FIDELITY_ACCESSORS.contains(&name) && !path.contains("/tests/it/fidelity/") {
            problems.push(format!("calls {name}(), which only tests/it/fidelity/ may: OPENOSAKA_RUNTIME and OPENOSAKA_REVERSE belong to the comparisons with the original"));
        }
        if name == "original" && !path.starts_with(IMPORTER_DIRECTORY) {
            problems.push("calls original(), which only the importer's tests may".to_owned());
        }
        let variable = ACCESSORS.iter().find(|(accessor, _)| *accessor == name).and_then(|(_, variable)| *variable);
        let phrase = NEED_PHRASES.iter().find(|(_, named)| Some(*named) == variable).map(|(phrase, _)| *phrase);
        if let Some(phrase) = phrase
            && code.contains("#[test]")
            && !reasons.iter().any(|reason| reason.contains(phrase))
        {
            problems.push(format!("calls {name}() but no `#[ignore]` of the file says `needs {phrase}`"));
        }
    }
    problems
}

#[test]
fn fixture_variables_are_read_through_the_testkit() {
    let mut failures = vec![];
    for (path, text) in sources() {
        let reads = reads_variable(text);
        match (reads, FIXTURE_READERS.contains(&path.as_str())) {
            (Some(variable), false) => failures.push(format!("{path}: reads {variable} itself; read the tier-2 variables through openosaka-testkit (content(), original(), runtime(), reverse(), fixture_root()) so a missing one fails naming it in one place")),
            (None, true) => failures.push(format!("{path}: listed in FIXTURE_READERS but no longer reads a tier-2 variable; remove it from FIXTURE_READERS")),
            _ => {}
        }
    }
    for path in FIXTURE_READERS {
        if !root().join(path).is_file() {
            failures.push(format!("{path}: listed in FIXTURE_READERS but missing; remove it from FIXTURE_READERS"));
        }
    }
    fail_on(failures);
}

#[test]
fn testkit_accessors_match_their_suites_and_ignore_reasons() {
    fail_on(
        sources()
            .iter()
            .filter(|(path, _)| !path.starts_with("crates/openosaka-testkit/"))
            .flat_map(|(path, text)| {
                accessor_problems(path, text).into_iter().map(move |problem| format!("{path}: {problem}"))
            })
            .collect(),
    );
}

#[test]
fn the_accessor_scan_sees_calls_and_skips_lookalikes() {
    let test = |ignore: &str, call: &str| {
        format!("use openosaka_testkit::{{{call}}};\n{ignore}\n#[test]\nfn t() {{ {call}(); }}\n")
    };
    let ignored = "#[ignore = \"needs imported content (OPENOSAKA_CONTENT)\"]";
    assert!(accessor_problems("crates/a/tests/it/content/x.rs", &test(ignored, "content")).is_empty());
    assert!(!accessor_problems("crates/a/tests/it/content/x.rs", &test("", "content")).is_empty(), "no ignore");
    assert!(
        !accessor_problems("crates/a/tests/it/content/x.rs", &test(ignored, "runtime")).is_empty(),
        "no phrase, wrong suite"
    );
    assert!(
        accessor_problems("crates/a/tests/it/content/x.rs", "fn t() { VisualOptions::original(); original(); }")
            .is_empty()
    );
    assert!(!accessor_problems("crates/a/src/x.rs", "fn t() { openosaka_testkit::reverse(); }").is_empty());
    assert!(!accessor_problems("crates/a/tests/it/x.rs", "fn t() { openosaka_testkit::original(); }").is_empty());
    assert_eq!(
        reads_variable("const V: &str = \"OPENOSAKA_RUNTIME\";\nfn f() { std::env::var(V); }"),
        Some("OPENOSAKA_RUNTIME")
    );
    assert_eq!(reads_variable("fn f() { env::var_os(\"OPENOSAKA_CONTENT\"); }"), Some("OPENOSAKA_CONTENT"));
    assert_eq!(reads_variable("fn f() { cmd.env_remove(\"OPENOSAKA_ORIGINAL\"); }"), None);
    assert_eq!(reads_variable("// env::var(\"OPENOSAKA_CONTENT\")"), None);
}
