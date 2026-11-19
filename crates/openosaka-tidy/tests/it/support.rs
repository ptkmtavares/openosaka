//! What every policy test shares: the workspace root, the manifests, the source files, the debt lists and the failure
//! report.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

/// The kinds of dependency table a manifest may hold, at its top level or under `[target.'cfg(..)']`.
const DEPENDENCY_KINDS: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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

pub(crate) fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("directory is readable") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust file under `crates/` with its path below the root and its text, sorted by path.
pub(crate) fn sources() -> Vec<(String, String)> {
    let mut files = vec![];
    rust_files(&root().join("crates"), &mut files);
    let mut sources: Vec<(String, String)> =
        files.iter().map(|file| (relative(file), fs::read_to_string(file).expect("source file is readable"))).collect();
    sources.sort();
    sources
}

/// The index of the `#[cfg(test)]` line that opens the trailing `mod tests` of `lines` (other attributes, such as
/// `#[cfg(unix)]`, may sit between them), or `None` when the file has no such module.
pub(crate) fn tests_module_start(lines: &[&str]) -> Option<usize> {
    lines.iter().enumerate().find_map(|(index, line)| {
        let opens = *line == "#[cfg(test)]"
            && lines[index + 1..]
                .iter()
                .find(|next| !next.starts_with("#["))
                .is_some_and(|next| next.starts_with("mod tests {"));
        opens.then_some(index)
    })
}

/// The lines of `text` that count toward the size limit: those before the trailing test module.
pub(crate) fn non_test_lines(text: &str) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    tests_module_start(&lines).unwrap_or(lines.len())
}

/// Compares the files that break a rule with the rule's debt list (the files that broke it when the rule was added):
/// a new offender fails with `fix`, and a listed file that follows the rule now must leave the list.
pub(crate) fn check_debt(list: &str, debt: &[&str], offenders: &BTreeSet<String>, fix: &str) {
    let mut failures = vec![];
    if !debt.is_sorted() {
        failures.push(format!("{list} is not sorted; keep it sorted so a diff shows what changed"));
    }
    for offender in offenders.iter().filter(|offender| !debt.contains(&offender.as_str())) {
        failures.push(format!("{offender}: {fix}"));
    }
    for listed in debt.iter().filter(|listed| !offenders.contains(**listed)) {
        failures
            .push(format!("{listed}: listed in {list} but follows the rule now (or is gone); remove it from {list}"));
    }
    fail_on(failures);
}
