//! Repository policy: the workspace-crate graph, the approved external dependencies and Cargo features, the
//! source-file size ratchet, typed errors in library signatures and the readers of the tier-2 test variables. Each
//! table records the current, approved state; a failure names the file and the fix.
#![expect(clippy::expect_used, clippy::panic, reason = "test helpers fail loudly")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use toml::{Table, Value};

/// The workspace crates each crate may depend on (`[dependencies]`, target-specific included; dev-dependencies excluded).
/// It mirrors the crate map of ARCHITECTURE.md.
const INTERNAL: &[(&str, &[&str])] = &[
    (
        "openosaka-app",
        &[
            "openosaka-config",
            "openosaka-content",
            "openosaka-import",
            "openosaka-render",
            "openosaka-runtime",
            "openosaka-scene",
            "openosaka-sim",
        ],
    ),
    ("openosaka-audio", &["openosaka-content"]),
    ("openosaka-config", &[]),
    ("openosaka-content", &["openosaka-core"]),
    ("openosaka-core", &[]),
    ("openosaka-formats", &["openosaka-core"]),
    ("openosaka-import", &["openosaka-content", "openosaka-core", "openosaka-formats", "openosaka-sim"]),
    ("openosaka-render", &["openosaka-config", "openosaka-content", "openosaka-core", "openosaka-scene"]),
    (
        "openosaka-runtime",
        &[
            "openosaka-audio",
            "openosaka-config",
            "openosaka-content",
            "openosaka-core",
            "openosaka-formats",
            "openosaka-scene",
            "openosaka-sim",
        ],
    ),
    ("openosaka-scene", &["openosaka-content", "openosaka-core"]),
    ("openosaka-sim", &["openosaka-content", "openosaka-core"]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &[]),
    (
        "openosaka-wallpaper",
        &["openosaka-config", "openosaka-content", "openosaka-render", "openosaka-runtime", "openosaka-scene"],
    ),
];

/// The external dependencies each crate may declare (normal, build and dev, target-specific included), approved by
/// the maintainer.
const EXTERNAL: &[(&str, &[&str])] = &[
    (
        "openosaka-app",
        &[
            "blake3",
            "clap",
            "clap_complete",
            "png",
            "rmcp",
            "schemars",
            "serde",
            "serde_json",
            "tokio",
            "toml",
            "winit",
            "x11rb",
            "zip",
        ],
    ),
    ("openosaka-audio", &["cpal", "rodio"]),
    ("openosaka-config", &["clap", "toml"]),
    ("openosaka-content", &["basisu", "blake3", "ktx2", "ogg", "opus", "serde", "serde_json", "toml", "zstd"]),
    ("openosaka-core", &[]),
    ("openosaka-formats", &[]),
    (
        "openosaka-import",
        &[
            "basis-universal",
            "basisu",
            "blake3",
            "ktx2",
            "ogg",
            "opus",
            "png",
            "rubato",
            "serde",
            "serde_json",
            "toml",
            "zip",
            "zstd",
        ],
    ),
    ("openosaka-render", &["wgpu"]),
    ("openosaka-runtime", &["blake3", "serde", "serde_json"]),
    ("openosaka-scene", &[]),
    ("openosaka-sim", &["serde_json"]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &["toml"]),
    ("openosaka-wallpaper", &["clap", "smithay-client-toolkit", "wayland-backend", "winit"]),
];

/// The Cargo features each crate defines, approved by the maintainer.
const FEATURES: &[(&str, &[&str])] = &[
    ("openosaka-app", &["audio", "debug", "default", "import", "mods", "wallpaper", "window"]),
    ("openosaka-audio", &[]),
    ("openosaka-config", &[]),
    ("openosaka-content", &[]),
    ("openosaka-core", &[]),
    ("openosaka-formats", &[]),
    ("openosaka-import", &["default", "mods"]),
    ("openosaka-render", &[]),
    ("openosaka-runtime", &["audio", "default"]),
    ("openosaka-scene", &[]),
    ("openosaka-sim", &[]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &[]),
    ("openosaka-wallpaper", &["audio", "default"]),
];

/// The crates whose `pub` signatures may report `String` or boxed errors: the binaries report to a person, and this
/// crate has no library code. Every other crate is a library and returns typed errors.
const NOT_LIBRARIES: &[&str] = &["openosaka-app", "openosaka-tidy", "openosaka-wallpaper"];

/// The library files whose `pub fn` still return `String` or boxed errors, each with the phase that removes the entry
/// (the code leaves the crate there). Nothing else may be added: a new error is a typed enum.
const STRING_ERRORS: &[(&str, &str)] = &[(
    "crates/openosaka-runtime/src/world/audit.rs",
    "runtime-split: the transition and dress audits move to the app's debug module",
)];

/// Every source file over [`MAX_LINES`] with its line count when it was recorded: a ratchet that only goes down.
const LARGE: &[(&str, usize)] = &[
    ("crates/openosaka-app/tests/it/mods_end_to_end.rs", 1152),
    ("crates/openosaka-config/src/lib.rs", 1213),
    ("crates/openosaka-content/src/model.rs", 1282),
    ("crates/openosaka-content/src/physics.rs", 1138),
    ("crates/openosaka-import/src/modpack/model_in.rs", 1762),
    ("crates/openosaka-import/tests/it/mod_anim.rs", 1160),
    ("crates/openosaka-import/tests/it/mod_models.rs", 1465),
    ("crates/openosaka-runtime/src/persistence.rs", 1047),
    ("crates/openosaka-runtime/src/world/dress_audit.rs", 2883),
    ("crates/openosaka-runtime/src/world/session.rs", 1028),
    ("crates/openosaka-runtime/src/world/tests.rs", 1828),
    ("crates/openosaka-runtime/src/world/transition_audit.rs", 2580),
    ("crates/openosaka-runtime/src/world/visual.rs", 1227),
    ("crates/openosaka-runtime/tests/it/secondary_physics.rs", 1142),
    ("crates/openosaka-scene/src/camera.rs", 1423),
    ("crates/openosaka-scene/src/scene/autonomous.rs", 1006),
    ("crates/openosaka-scene/src/scene/colliders.rs", 1499),
    ("crates/openosaka-scene/src/scene/reference/replay.rs", 1153),
    ("crates/openosaka-scene/src/scene/tv_overlay.rs", 1366),
    ("crates/openosaka-scene/src/secondary.rs", 2107),
    ("crates/openosaka-sim/tests/it/action.rs", 1239),
];

/// A file past this size mixes concerns; split it into modules.
const MAX_LINES: usize = 1000;

/// The variables that point tier-2 tests at local data. A test reads them only through `openosaka-testkit`.
const FIXTURE_VARIABLES: &[&str] =
    &["OPENOSAKA_CONTENT", "OPENOSAKA_ORIGINAL", "OPENOSAKA_RUNTIME", "OPENOSAKA_REVERSE"];

/// The only files that read one of [`FIXTURE_VARIABLES`] themselves: the testkit, a debug tool of the app that
/// documents the variable in its own help text, and the test that exports the example mods to
/// `$OPENOSAKA_RUNTIME` when it is set and to the temp directory when it is not.
const FIXTURE_READERS: &[&str] = &[
    "crates/openosaka-app/src/debug/reference/sample.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end.rs",
    "crates/openosaka-testkit/src/fixtures.rs",
];

/// The kinds of dependency table a manifest may hold, at its top level or under `[target.'cfg(..)']`.
const DEPENDENCY_KINDS: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every workspace crate's parsed manifest, by package name.
fn manifests() -> BTreeMap<String, (PathBuf, Table)> {
    let crates = root().join("crates");
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(&crates).expect("crates/ is readable") {
        let manifest = entry.expect("crates/ entry").path().join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let text = fs::read_to_string(&manifest).expect("Cargo.toml is readable");
        let table: Table = text.parse().expect("Cargo.toml is valid TOML");
        let name = table["package"]["name"].as_str().expect("package.name is a string").to_string();
        out.insert(name, (manifest, table));
    }
    out
}

/// Each dependency table of a manifest with its kind: the top-level ones, then the target-specific ones.
fn dependency_tables(manifest: &Table) -> Vec<(&'static str, &Table)> {
    let targets = manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values().filter_map(Value::as_table));
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|holder| {
            DEPENDENCY_KINDS
                .iter()
                .filter_map(move |kind| holder.get(*kind).and_then(Value::as_table).map(|table| (*kind, table)))
        })
        .collect()
}

fn is_workspace_crate(name: &str) -> bool {
    name.starts_with("openosaka-")
}

/// The recorded entry of `name` in a crate table, or `None` when the crate is missing from it.
fn recorded<'a>(table: &'a [(&str, &[&'a str])], name: &str) -> Option<BTreeSet<&'a str>> {
    table.iter().find(|(crate_name, _)| *crate_name == name).map(|(_, names)| names.iter().copied().collect())
}

fn fail_on(failures: Vec<String>) {
    if !failures.is_empty() {
        panic!("{}", failures.join("\n"));
    }
}

/// The path of `path` below the workspace root, with `/` separators on every platform.
fn relative(path: &Path) -> String {
    let below = path.strip_prefix(root()).expect("path is below the workspace root");
    below.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("directory is readable") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn crates_depend_only_on_allowed_workspace_crates() {
    let mut failures = vec![];
    for (name, (manifest, table)) in &manifests() {
        let actual: BTreeSet<&str> = dependency_tables(table)
            .into_iter()
            .filter(|(kind, _)| *kind == "dependencies")
            .flat_map(|(_, deps)| deps.keys().map(String::as_str))
            .filter(|dep| is_workspace_crate(dep))
            .collect();
        let Some(allowed) = recorded(INTERNAL, name) else {
            failures.push(format!("{}: crate {name} is missing from INTERNAL; a new crate changes the architecture: update ARCHITECTURE.md's crate map and this table in the same commit", relative(manifest)));
            continue;
        };
        for added in actual.difference(&allowed) {
            failures.push(format!("{}: new edge {name} -> {added}; a new edge between workspace crates changes the architecture: update ARCHITECTURE.md's crate map and this table in the same commit", relative(manifest)));
        }
        for removed in allowed.difference(&actual) {
            failures.push(format!("{}: edge {name} -> {removed} is gone; update ARCHITECTURE.md's crate map and remove it from INTERNAL in the same commit", relative(manifest)));
        }
    }
    fail_on(failures);
}

#[test]
fn external_dependencies_are_approved() {
    let mut failures = vec![];
    for (name, (manifest, table)) in &manifests() {
        let mut actual = BTreeSet::new();
        for (kind, deps) in dependency_tables(table) {
            for (dep, spec) in deps.iter().filter(|(dep, _)| !is_workspace_crate(dep)) {
                actual.insert(dep.as_str());
                if spec.get("workspace").and_then(Value::as_bool) != Some(true) {
                    failures.push(format!("{}: [{kind}] {dep} must be `{{ workspace = true }}`; versions live only in the root [workspace.dependencies]", relative(manifest)));
                }
            }
        }
        let allowed = recorded(EXTERNAL, name).unwrap_or_default();
        for added in actual.difference(&allowed) {
            failures.push(format!("{}: {name} depends on {added}; new dependencies need maintainer approval (AGENTS.md, Dependencies); add it to EXTERNAL only with that approval", relative(manifest)));
        }
        for removed in allowed.difference(&actual) {
            failures.push(format!(
                "{}: {name} no longer depends on {removed}; remove it from EXTERNAL",
                relative(manifest)
            ));
        }
    }
    fail_on(failures);
}

#[test]
fn features_are_approved() {
    let mut failures = vec![];
    for (name, (manifest, table)) in &manifests() {
        let actual: BTreeSet<&str> = table
            .get("features")
            .and_then(Value::as_table)
            .map(|features| features.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let allowed = recorded(FEATURES, name).unwrap_or_default();
        for added in actual.difference(&allowed) {
            failures.push(format!("{}: feature {name}/{added}; a new Cargo feature needs maintainer approval; optional behavior is runtime configuration unless it removes a heavy or platform dependency", relative(manifest)));
        }
        for removed in allowed.difference(&actual) {
            failures.push(format!("{}: feature {name}/{removed} is gone; remove it from FEATURES", relative(manifest)));
        }
    }
    fail_on(failures);
}

#[test]
fn source_files_stay_small() {
    let mut files = vec![];
    rust_files(&root().join("crates"), &mut files);
    let mut failures = vec![];
    for file in files {
        let path = relative(&file);
        let lines = fs::read_to_string(&file).expect("source file is readable").lines().count();
        match LARGE.iter().find(|(large, _)| *large == path) {
            Some(&(_, recorded)) if lines <= MAX_LINES => failures.push(format!("{path}: {lines} lines (recorded {recorded}), within {MAX_LINES}: remove it from LARGE")),
            Some(&(_, recorded)) if lines > recorded => failures.push(format!("{path}: {lines} lines, LARGE records {recorded}; split the file, or lower/raise its LARGE entry deliberately in the same commit")),
            Some(_) => {}
            None if lines > MAX_LINES => failures.push(format!("{path}: {lines} lines, over {MAX_LINES}; split the file, or lower/raise its LARGE entry deliberately in the same commit")),
            None => {}
        }
    }
    for (path, _) in LARGE {
        if !root().join(path).is_file() {
            failures.push(format!("{path}: listed in LARGE but missing; remove it from LARGE"));
        }
    }
    fail_on(failures);
}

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

/// The return type of the `fn` signature `signature` (`pub fn name<..>(..) -> Ret`), or `None` when it returns `()`.
/// The parameter list is the first parenthesis group outside the generics.
fn return_type(signature: &str) -> Option<&str> {
    let bytes = signature.as_bytes();
    let (mut angle, mut paren) = (0_usize, 0_usize);
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'<' => angle += 1,
            b'>' if index > 0 && bytes[index - 1] != b'-' => angle = angle.saturating_sub(1),
            b'(' if angle == 0 => paren += 1,
            b')' if angle == 0 => {
                paren = paren.saturating_sub(1);
                if paren == 0 {
                    let rest = signature[index + 1..].trim_start().strip_prefix("->")?;
                    return Some(rest.split(" where ").next().unwrap_or(rest).trim());
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether a returned type reports its error as text or as a trait object.
fn is_untyped_error(returned: &str) -> bool {
    returned.contains("Box<dyn Error")
        || returned.contains("Box<dyn std::error::Error")
        || returned.contains("Box<dyn core::error::Error")
        || (returned.contains("Result<") && returned.ends_with(", String>"))
}

/// The `pub fn` signatures, `pub type` aliases and `pub struct XError(pub String)` newtypes of `text` that report an
/// error as a `String` or a `Box<dyn Error>`, as `(line, signature)`.
fn untyped_errors(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = vec![];
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim_start();
        if line.starts_with("pub struct ") && line.contains("Error(pub String)") {
            found.push((index + 1, line.to_owned()));
            continue;
        }
        let is_fn =
            ["pub fn ", "pub const fn ", "pub unsafe fn ", "pub async fn "].iter().any(|start| line.starts_with(start));
        if !is_fn && !line.starts_with("pub type ") {
            continue;
        }
        // The signature ends at its body or its semicolon.
        let mut signature = String::new();
        for part in &lines[index..] {
            signature.push_str(part.trim());
            signature.push(' ');
            if part.contains('{') || part.trim_end().ends_with(';') {
                break;
            }
        }
        let signature = signature.split(['{', ';']).next().unwrap_or_default().trim();
        let returned =
            if is_fn { return_type(signature) } else { signature.split_once('=').map(|(_, alias)| alias.trim()) };
        if returned.is_some_and(is_untyped_error) {
            found.push((index + 1, signature.to_owned()));
        }
    }
    found
}

#[test]
fn library_errors_are_typed() {
    let mut failures = vec![];
    for (name, (manifest, _)) in &manifests() {
        if NOT_LIBRARIES.contains(&name.as_str()) {
            continue;
        }
        let mut files = vec![];
        rust_files(&manifest.parent().expect("a manifest has a directory").join("src"), &mut files);
        for file in files {
            let path = relative(&file);
            let found = untyped_errors(&fs::read_to_string(&file).expect("source file is readable"));
            let listed = STRING_ERRORS.iter().any(|(entry, _)| *entry == path);
            if found.is_empty() && listed {
                failures.push(format!("{path}: listed in STRING_ERRORS but no longer returns a String or a boxed error; remove it from STRING_ERRORS"));
            } else if !listed {
                failures.extend(found.iter().map(|(line, signature)| format!("{path}:{line}: `{signature}` reports its error as a String or a Box<dyn Error>; return a typed error enum with a hand-written Display and Error (skill openosaka-code), or list the file in STRING_ERRORS with the phase that removes it")));
            }
        }
    }
    for (path, _) in STRING_ERRORS {
        if !root().join(path).is_file() {
            failures.push(format!("{path}: listed in STRING_ERRORS but missing; remove it from STRING_ERRORS"));
        }
    }
    fail_on(failures);
}
