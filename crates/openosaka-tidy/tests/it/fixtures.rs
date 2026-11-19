//! The tier-2 variables are read only through `openosaka-testkit`.

use std::fs;

use crate::support::{fail_on, relative, root, rust_files};

/// The variables that point tier-2 tests at local data. A test reads them only through `openosaka-testkit`.
const FIXTURE_VARIABLES: &[&str] =
    &["OPENOSAKA_CONTENT", "OPENOSAKA_ORIGINAL", "OPENOSAKA_RUNTIME", "OPENOSAKA_REVERSE"];

/// The only files that read one of [`FIXTURE_VARIABLES`] themselves: the testkit, a debug tool of the app that
/// documents the variable in its own help text, and the test that exports the example mods to
/// `$OPENOSAKA_RUNTIME` when it is set and to the temp directory when it is not.
const FIXTURE_READERS: &[&str] = &[
    "crates/openosaka-app/src/debug/reference/sample.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end/examples.rs",
    "crates/openosaka-testkit/src/fixtures.rs",
];

#[test]
fn fixture_variables_are_read_through_the_testkit() {
    let mut files = vec![];
    rust_files(&root().join("crates"), &mut files);
    let mut failures = vec![];
    for file in files {
        let path = relative(&file);
        let text = fs::read_to_string(&file).expect("source file is readable");
        let reads = FIXTURE_VARIABLES.iter().find(|variable| {
            ["var_os", "var"].iter().any(|function| text.contains(&format!("{function}(\"{variable}\")")))
        });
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
