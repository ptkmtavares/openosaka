//! The workspace-crate graph, the external dependencies and the Cargo features, against the approved tables.

use std::collections::BTreeSet;
use std::fs;

use toml::Value;

use crate::support::{dependency_tables, fail_on, is_workspace_crate, manifests, package_of, recorded, relative, root};

/// The workspace crates each crate may depend on (`[dependencies]` and `[build-dependencies]`, target-specific
/// included; dev-dependencies excluded). A test checks it against the crate map of ARCHITECTURE.md.
const INTERNAL: &[(&str, &[&str])] = &[
    (
        "openosaka-app",
        &[
            "openosaka-config",
            "openosaka-content",
            "openosaka-desktop",
            "openosaka-import",
            "openosaka-input",
            "openosaka-menu",
            "openosaka-render",
            "openosaka-rules",
            "openosaka-runtime",
            "openosaka-scene",
            "openosaka-sim",
        ],
    ),
    ("openosaka-audio", &["openosaka-content"]),
    ("openosaka-config", &["openosaka-core"]),
    ("openosaka-content", &["openosaka-core"]),
    ("openosaka-core", &[]),
    ("openosaka-desktop", &[]),
    ("openosaka-import", &["openosaka-content", "openosaka-core", "openosaka-rules", "openosaka-sim"]),
    ("openosaka-input", &["openosaka-config", "openosaka-render", "openosaka-runtime"]),
    ("openosaka-menu", &["openosaka-config", "openosaka-content"]),
    ("openosaka-render", &["openosaka-config", "openosaka-content", "openosaka-scene"]),
    (
        "openosaka-runtime",
        &[
            "openosaka-audio",
            "openosaka-config",
            "openosaka-content",
            "openosaka-core",
            "openosaka-rules",
            "openosaka-scene",
            "openosaka-sim",
        ],
    ),
    ("openosaka-rules", &["openosaka-content"]),
    ("openosaka-scene", &["openosaka-content", "openosaka-core", "openosaka-rules"]),
    ("openosaka-sim", &["openosaka-content", "openosaka-core", "openosaka-rules"]),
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

/// The workspace crates other than `openosaka-testkit` that each crate may use as a dev-dependency. Cargo allows a
/// dev-dependency cycle, so the edges are recorded: a crate that must stay free of platform types gains none silently.
const DEV_INTERNAL: &[(&str, &[&str])] = &[
    ("openosaka-app", &["openosaka-audio", "openosaka-import", "openosaka-scene"]),
    ("openosaka-import", &["openosaka-scene"]),
    ("openosaka-render", &["openosaka-rules"]),
    ("openosaka-runtime", &["openosaka-audio", "openosaka-import"]),
    ("openosaka-sim", &["openosaka-scene"]),
];

/// The dev-dependency every crate may have: the shared test fixtures.
const TESTKIT: &str = "openosaka-testkit";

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
            "tracing",
            "winit",
            "x11rb",
            "zip",
        ],
    ),
    ("openosaka-audio", &["cpal", "rodio", "tracing", "x11rb"]),
    ("openosaka-config", &["clap", "toml", "tracing"]),
    ("openosaka-content", &["basisu", "blake3", "ktx2", "ogg", "opus", "serde", "serde_json", "toml", "zstd"]),
    ("openosaka-core", &[]),
    ("openosaka-desktop", &["ksni", "notify", "png", "raw-window-handle", "rfd", "tracing", "tray-icon", "windows"]),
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
    ("openosaka-menu", &["arboard", "egui", "egui-winit", "toml", "winit"]),
    ("openosaka-render", &["egui-wgpu", "epaint", "tracing", "wgpu"]),
    ("openosaka-runtime", &["blake3", "serde", "serde_json", "tracing", "tracing-subscriber"]),
    ("openosaka-rules", &["mlua"]),
    ("openosaka-scene", &["serde_json"]),
    ("openosaka-sim", &["mlua", "serde_json"]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &["toml"]),
    (
        "openosaka-wallpaper",
        &["clap", "pulseaudio", "smithay-client-toolkit", "tracing", "wayland-backend", "windows", "winit", "x11rb"],
    ),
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
    ("openosaka-menu", &[]),
    ("openosaka-render", &[]),
    ("openosaka-runtime", &["audio", "default"]),
    ("openosaka-scene", &[]),
    ("openosaka-sim", &[]),
    ("openosaka-testkit", &[]),
    ("openosaka-tidy", &[]),
    ("openosaka-wallpaper", &["audio", "default"]),
];

#[test]
fn toolchain_minor_matches_workspace_rust_version() {
    let read = |name: &str| -> Value {
        toml::from_str(&fs::read_to_string(root().join(name)).expect("read workspace configuration"))
            .expect("parse TOML")
    };
    let toolchain = read("rust-toolchain.toml");
    let workspace = read("Cargo.toml");
    let channel = toolchain["toolchain"]["channel"].as_str().expect("toolchain channel");
    let minimum = workspace["workspace"]["package"]["rust-version"].as_str().expect("workspace rust-version");
    let (minor, patch) = channel.rsplit_once('.').expect("toolchain channel must include a patch version");
    assert!(patch.parse::<u32>().is_ok(), "toolchain patch version must be numeric: {channel}");
    assert_eq!(minor, minimum, "update rust-version when the pinned toolchain changes");
}

#[test]
fn crates_depend_only_on_allowed_workspace_crates() {
    let mut failures = vec![];
    for (name, (manifest, table)) in &manifests() {
        let actual: BTreeSet<&str> = dependency_tables(table)
            .into_iter()
            .filter(|(kind, _)| *kind != "dev-dependencies")
            .flat_map(|(_, deps)| deps.iter().map(|(key, spec)| package_of(key, spec)))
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
        for (_, deps) in dependency_tables(table) {
            actual.extend(deps.iter().map(|(key, spec)| package_of(key, spec)).filter(|dep| !is_workspace_crate(dep)));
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
fn dev_dependencies_between_workspace_crates_are_approved() {
    let mut failures = vec![];
    for (name, (manifest, table)) in &manifests() {
        let actual: BTreeSet<&str> = dependency_tables(table)
            .into_iter()
            .filter(|(kind, _)| *kind == "dev-dependencies")
            .flat_map(|(_, deps)| deps.iter().map(|(key, spec)| package_of(key, spec)))
            .filter(|dep| is_workspace_crate(dep) && *dep != TESTKIT)
            .collect();
        let allowed = recorded(DEV_INTERNAL, name).unwrap_or_default();
        for added in actual.difference(&allowed) {
            failures.push(format!("{}: new dev-dependency {name} -> {added}; a test-only edge can bypass the layering (no platform or GPU types in core, content, sim, scene): add it to DEV_INTERNAL only with maintainer approval", relative(manifest)));
        }
        for removed in allowed.difference(&actual) {
            failures.push(format!(
                "{}: dev-dependency {name} -> {removed} is gone; remove it from DEV_INTERNAL",
                relative(manifest)
            ));
        }
    }
    fail_on(failures);
}

#[test]
fn every_dependency_is_inherited_from_the_workspace() {
    let mut failures = vec![];
    for (manifest, table) in manifests().values() {
        for (kind, deps) in dependency_tables(table) {
            for (dep, spec) in deps {
                if spec.get("workspace").and_then(Value::as_bool) != Some(true) {
                    failures.push(format!("{}: [{kind}] {dep} must be `{{ workspace = true }}`; versions and paths live only in the root [workspace.dependencies]", relative(manifest)));
                }
            }
        }
    }
    fail_on(failures);
}

#[test]
fn every_crate_directory_is_a_workspace_member() {
    let root_manifest: toml::Table = fs::read_to_string(root().join("Cargo.toml"))
        .expect("the root Cargo.toml is readable")
        .parse()
        .expect("the root Cargo.toml is valid TOML");
    let members: Vec<&str> = root_manifest["workspace"]["members"]
        .as_array()
        .expect("workspace.members is an array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut failures = vec![];
    if members != ["crates/*"] {
        failures.push(format!("Cargo.toml: workspace.members is {members:?}; the policy checks read crates/*/Cargo.toml, so the members are exactly [\"crates/*\"]"));
    }
    for entry in fs::read_dir(root().join("crates")).expect("crates/ is readable") {
        let path = entry.expect("crates/ entry").path();
        if path.is_dir() && !path.join("Cargo.toml").is_file() {
            failures.push(format!(
                "{}: a directory under crates/ without a Cargo.toml is no crate the policy checks can see",
                relative(&path)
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

/// One arrow of the crate map in ARCHITECTURE.md: `from --> to` or `from -. feature .-> to`, crate names in full.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    from: String,
    to: String,
    feature: Option<String>,
}

/// The arrows of the first `graph TD` Mermaid block of `architecture`; `a --> b & c` is two arrows.
fn architecture_edges(architecture: &str) -> Vec<Edge> {
    let block = architecture
        .split("```mermaid")
        .skip(1)
        .filter_map(|block| block.split("```").next())
        .find(|block| block.trim_start().starts_with("graph TD"))
        .expect("ARCHITECTURE.md has a `graph TD` crate map");
    let full = |name: &str| format!("openosaka-{}", name.trim());
    let mut edges = vec![];
    for line in block.lines().skip_while(|line| !line.trim_start().starts_with("graph TD")).skip(1) {
        let line = line.trim();
        let (from, feature, targets) = if let Some((from, targets)) = line.split_once(" --> ") {
            (from, None, targets)
        } else if let Some((left, targets)) = line.split_once(" .-> ") {
            let (from, feature) = left.split_once(" -. ").expect("a dotted arrow reads `a -. feature .-> b`");
            (from, Some(feature.trim().to_owned()), targets)
        } else {
            assert!(line.is_empty(), "ARCHITECTURE.md crate map: unreadable line `{line}`");
            continue;
        };
        for to in targets.split('&') {
            edges.push(Edge { from: full(from), to: full(to), feature: feature.clone() });
        }
    }
    edges
}

fn feature_enables_dependency(features: &Value, feature: &str, dependency: &str) -> bool {
    features.get(feature).and_then(Value::as_array).is_some_and(|list| {
        list.iter().filter_map(Value::as_str).any(|item| {
            item.strip_prefix("dep:") == Some(dependency)
                || item.split_once('/').is_some_and(|(name, _)| name == dependency)
        })
    })
}

#[test]
fn the_architecture_crate_map_matches_the_graph_table() {
    let architecture = fs::read_to_string(root().join("ARCHITECTURE.md")).expect("ARCHITECTURE.md is readable");
    let edges = architecture_edges(&architecture);
    let drawn: BTreeSet<(&str, &str)> = edges.iter().map(|edge| (edge.from.as_str(), edge.to.as_str())).collect();
    let table: BTreeSet<(&str, &str)> =
        INTERNAL.iter().flat_map(|(from, tos)| tos.iter().map(move |to| (*from, *to))).collect();
    let mut failures = vec![];
    for (from, to) in drawn.difference(&table) {
        failures.push(format!("ARCHITECTURE.md draws {from} -> {to} but INTERNAL in tests/it/graph.rs does not allow it; change both in the same commit"));
    }
    for (from, to) in table.difference(&drawn) {
        failures.push(format!("INTERNAL allows {from} -> {to} but the crate map in ARCHITECTURE.md does not draw it; change both in the same commit"));
    }
    let manifests = manifests();
    for edge in &edges {
        let Some((manifest, table)) = manifests.get(&edge.from) else {
            failures.push(format!("ARCHITECTURE.md draws the unknown crate {}", edge.from));
            continue;
        };
        let spec = dependency_tables(table)
            .into_iter()
            .filter(|(kind, _)| *kind != "dev-dependencies")
            .flat_map(|(_, deps)| deps.iter())
            .find(|(key, spec)| package_of(key, spec) == edge.to);
        let Some((key, spec)) = spec else { continue };
        let optional = spec.get("optional").and_then(Value::as_bool) == Some(true);
        match &edge.feature {
            None if optional => failures.push(format!(
                "{}: {} -> {} is optional but drawn as a solid arrow; draw it `-. feature .->`",
                relative(manifest),
                edge.from,
                edge.to
            )),
            Some(feature) if !optional => failures.push(format!(
                "{}: {} -> {} is drawn as gated by `{feature}` but the dependency is not optional",
                relative(manifest),
                edge.from,
                edge.to
            )),
            Some(feature) => {
                let enables =
                    table.get("features").is_some_and(|features| feature_enables_dependency(features, feature, key));
                if !enables {
                    failures.push(format!("{}: feature `{feature}` does not enable {} (`dep:{key}` or `{key}/feature`), but the crate map says it gates the edge", relative(manifest), edge.to));
                }
            }
            None => {}
        }
    }
    fail_on(failures);
}

#[test]
fn the_crate_map_reader_reads_both_arrows() {
    let map = "```mermaid\ngraph TD\n    a --> b & c\n    a -. window .-> d\n```\n";
    let edge = |from: &str, to: &str, feature: Option<&str>| Edge {
        from: format!("openosaka-{from}"),
        to: format!("openosaka-{to}"),
        feature: feature.map(str::to_owned),
    };
    assert_eq!(architecture_edges(map), [edge("a", "b", None), edge("a", "c", None), edge("a", "d", Some("window"))]);
}

#[test]
fn dependency_feature_references_enable_only_the_named_dependency() {
    let features: Value = toml::from_str(
        r#"
        direct = ["dep:desktop"]
        strong = ["desktop/dialogs"]
        weak = ["desktop?/dialogs"]
        other = ["other/dialogs"]
        "#,
    )
    .expect("valid feature fixture");
    for (feature, expected) in
        [("direct", true), ("strong", true), ("weak", false), ("other", false), ("missing", false)]
    {
        assert_eq!(feature_enables_dependency(&features, feature, "desktop"), expected, "{feature}");
    }
}
