//! Shared workspace, manifest, source scanning and diagnostic functions for policy tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use toml::{Table, Value};

use crate::scan::masked;

/// The kinds of dependency table a manifest may hold, at its top level or under `[target.'cfg(..)']`.
const DEPENDENCY_KINDS: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

/// What a tier-2 `#[ignore = "needs ..."]` clause says for each variable, as the contract words it.
pub(crate) const NEED_PHRASES: &[(&str, &str)] = &[
    ("imported content (OPENOSAKA_CONTENT)", "OPENOSAKA_CONTENT"),
    ("the original game (OPENOSAKA_ORIGINAL)", "OPENOSAKA_ORIGINAL"),
    ("local fixtures (OPENOSAKA_RUNTIME)", "OPENOSAKA_RUNTIME"),
    ("local fixtures (OPENOSAKA_REVERSE)", "OPENOSAKA_REVERSE"),
];

/// The workspace root, canonical so every path below it shares its prefix.
pub(crate) fn root() -> &'static Path {
    static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the workspace root exists")
    });
    &ROOT
}

/// Every workspace crate's parsed manifest, by package name.
pub(crate) fn manifests() -> BTreeMap<String, (PathBuf, Table)> {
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
pub(crate) fn dependency_tables(manifest: &Table) -> Vec<(&'static str, &Table)> {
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

/// The package a dependency entry names: its `package = ".."` rename when it has one, else its key.
pub(crate) fn package_of<'a>(key: &'a str, spec: &'a Value) -> &'a str {
    spec.get("package").and_then(Value::as_str).unwrap_or(key)
}

pub(crate) fn is_workspace_crate(name: &str) -> bool {
    name.starts_with("openosaka-")
}

/// The recorded entry of `name` in a crate table, or `None` when the crate is missing from it.
pub(crate) fn recorded<'a>(table: &'a [(&str, &[&'a str])], name: &str) -> Option<BTreeSet<&'a str>> {
    table.iter().find(|(crate_name, _)| *crate_name == name).map(|(_, names)| names.iter().copied().collect())
}

pub(crate) fn fail_on(failures: Vec<String>) {
    if !failures.is_empty() {
        panic!("{}", failures.join("\n"));
    }
}

/// The path of `path` below the workspace root, with `/` separators on every platform.
pub(crate) fn relative(path: &Path) -> String {
    let below = path.strip_prefix(root()).expect("path is below the workspace root");
    below.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Appends every Rust file below `dir` to `out`. A symlink is not followed, and a `target` directory is not entered.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("directory is readable") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        let kind = entry.file_type().expect("directory entry type");
        if kind.is_dir() && entry.file_name() != "target" {
            rust_files(&path, out);
        } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust file under `crates/` with its path below the root and its text, sorted by path; read once per run.
pub(crate) fn sources() -> &'static [(String, String)] {
    static SOURCES: LazyLock<Vec<(String, String)>> = LazyLock::new(|| {
        let mut files = vec![];
        rust_files(&root().join("crates"), &mut files);
        let mut sources: Vec<(String, String)> = files
            .iter()
            .map(|file| (relative(file), fs::read_to_string(file).expect("source file is readable")))
            .collect();
        sources.sort();
        sources
    });
    &SOURCES
}

/// The item line a `#[cfg(test)]` at `lines[index]` is attached to (other attributes may sit between them), or `None`
/// when that line is not `#[cfg(test)]`.
pub(crate) fn cfg_test_item<'a>(lines: &[&'a str], index: usize) -> Option<&'a str> {
    (lines[index].trim() == "#[cfg(test)]")
        .then(|| lines[index + 1..].iter().find(|next| !next.trim_start().starts_with("#[")).copied())
        .flatten()
        .map(str::trim_start)
}

/// The index of the `#[cfg(test)]` line that opens the trailing `mod tests` of the masked `lines`, or `None` when the
/// file has no such module.
pub(crate) fn tests_module_start(lines: &[&str]) -> Option<usize> {
    (0..lines.len()).find(|index| cfg_test_item(lines, *index).is_some_and(|item| item.starts_with("mod tests {")))
}

/// The lines of `text` that count toward the size limit: those before the trailing test module.
pub(crate) fn non_test_lines(text: &str) -> usize {
    let masked = masked(text);
    let lines: Vec<&str> = masked.lines().collect();
    tests_module_start(&lines).unwrap_or(lines.len())
}

/// The reason of every `#[ignore]` of `text` (`#[ignore = "reason"]`; `""` for a bare `#[ignore]`), in order.
pub(crate) fn ignore_reasons(text: &str) -> Vec<&str> {
    let masked = masked(text);
    masked
        .lines()
        .zip(text.lines())
        .filter(|(code, _)| code.trim_start().starts_with("#[ignore"))
        .map(|(_, line)| {
            line.split_once('"').and_then(|(_, reason)| reason.rsplit_once('"')).map_or("", |(reason, _)| reason)
        })
        .collect()
}
