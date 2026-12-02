//! The workspace-crate graph, the external dependencies and the Cargo features, against the approved tables.

use std::collections::BTreeSet;

use toml::Value;

use crate::support::{dependency_tables, fail_on, is_workspace_crate, manifests, recorded, relative};

/// The workspace crates each crate may depend on (`[dependencies]`, target-specific included; dev-dependencies excluded).
/// It mirrors the crate map of ARCHITECTURE.md.
const INTERNAL: &[(&str, &[&str])] = &[
    (
        "openosaka-app",
        &[
            "openosaka-config",
            "openosaka-content",
            "openosaka-desktop",
            "openosaka-import",
            "openosaka-input",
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
    ("openosaka-desktop", &[]),
    ("openosaka-import", &["openosaka-content", "openosaka-core", "openosaka-sim"]),
    ("openosaka-input", &["openosaka-config", "openosaka-render", "openosaka-runtime"]),
    ("openosaka-render", &["openosaka-config", "openosaka-content", "openosaka-core", "openosaka-scene"]),
    (
        "openosaka-runtime",
        &[
            "openosaka-audio",
            "openosaka-config",
            "openosaka-content",
            "openosaka-core",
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
        &[
            "openosaka-config",
            "openosaka-content",
            "openosaka-desktop",
            "openosaka-input",
            "openosaka-render",
            "openosaka-runtime",
            "openosaka-scene",
        ],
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
    ("openosaka-audio", &["cpal", "rodio", "x11rb"]),
    ("openosaka-config", &["clap", "toml"]),
    ("openosaka-content", &["basisu", "blake3", "ktx2", "ogg", "opus", "serde", "serde_json", "toml", "zstd"]),
    ("openosaka-core", &[]),
    ("openosaka-desktop", &["ksni", "png", "rfd", "tray-icon"]),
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
            "proptest",
            "rubato",
            "serde",
            "serde_json",
            "toml",
            "zip",
            "zstd",
        ],
    ),
    ("openosaka-input", &[]),
    ("openosaka-render", &["wgpu"]),
    ("openosaka-runtime", &["blake3", "serde", "serde_json"]),
    ("openosaka-scene", &[]),
    ("openosaka-sim", &["serde_json"]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &["toml"]),
    ("openosaka-wallpaper", &["clap", "smithay-client-toolkit", "wayland-backend", "winit", "x11rb"]),
];

/// The Cargo features each crate defines, approved by the maintainer.
const FEATURES: &[(&str, &[&str])] = &[
    ("openosaka-app", &["audio", "debug", "default", "import", "mods", "wallpaper", "window", "wizard"]),
    ("openosaka-audio", &[]),
    ("openosaka-config", &[]),
    ("openosaka-content", &[]),
    ("openosaka-core", &[]),
    ("openosaka-desktop", &["dialogs"]),
    ("openosaka-import", &["default", "mods"]),
    ("openosaka-input", &[]),
    ("openosaka-render", &[]),
    ("openosaka-runtime", &["audio", "default"]),
    ("openosaka-scene", &[]),
    ("openosaka-sim", &[]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &[]),
    ("openosaka-wallpaper", &["audio", "default"]),
];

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
fn workspace_lints_are_inherited() {
    let mut failures = vec![];
    for (manifest, table) in manifests().values() {
        if table.get("lints").and_then(|lints| lints.get("workspace")).and_then(Value::as_bool) != Some(true) {
            failures.push(format!("{}: inherit workspace lints with `[lints] workspace = true`", relative(manifest)));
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
