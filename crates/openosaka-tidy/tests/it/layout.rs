//! Source and test layout: file size, module depth and names, lone-child directories, test locations, `cfg(test)`
//! attributes and ignored-test reasons.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::scan::{masked, matching_brace};
use crate::support::{
    NEED_PHRASES, cfg_test_item, fail_on, ignore_reasons, non_test_lines, relative, root, sources, tests_module_start,
};

/// A file past this size mixes concerns; split it into modules by concept. Counted separately for the code and for
/// its trailing test module.
const MAX_LINES: usize = 1000;

/// The deepest module path under `src/`: `src/a/b/c.rs`.
const MAX_DEPTH: usize = 3;

/// The tier-2 suites under `tests/it/`, by what their tests need.
const TIER2_SUITES: &[&str] = &["content", "original", "gpu", "fidelity"];

/// The variables only the comparisons with the original (`tests/it/fidelity/`) may read.
const FIDELITY_VARIABLES: &[&str] = &["OPENOSAKA_RUNTIME", "OPENOSAKA_REVERSE"];

/// The crate whose tests alone may read the original game.
const IMPORTER_DIRECTORY: &str = "crates/openosaka-import/";

/// The ways a `needs` clause names a GPU: a test that needs one says which kind, after the article.
const GPU_NEEDS: &[&str] = &["a GPU adapter", "a Vulkan adapter", "a hardware Vulkan adapter"];

/// File and directory names that bundle unrelated things instead of saying what a module owns.
const VAGUE_NAMES: &[&str] = &["helper", "helpers", "misc", "util", "utils", "common"];

/// The parts of a source path: the crate directory, the target kind (`src`, `tests`) and the path below it.
fn parts(path: &str) -> (&str, Vec<&str>) {
    let mut parts = path.split('/').skip(2);
    let kind = parts.next().unwrap_or_default();
    (kind, parts.collect())
}

/// Whether a file keeps its tests outside the two places: the one trailing `#[cfg(test)] mod tests { .. }` of the
/// file that defines what it tests, or the crate's `tests/it/` binary. `#[cfg(test)]` on a non-module item (a test
/// seam such as a fault-injection hook) is allowed.
fn breaks_test_layout(path: &str, text: &str) -> bool {
    let (kind, below) = parts(path);
    match kind {
        "tests" => below.first() != Some(&"it") || below.len() < 2,
        "src" => {
            let (file, dirs) = below.split_last().map_or(("", &[][..]), |(file, dirs)| (*file, dirs));
            if file == "tests.rs" || dirs.contains(&"tests") {
                return true;
            }
            let code = masked(text);
            let lines: Vec<&str> = code.lines().collect();
            let test_modules = (0..lines.len())
                .filter(|index| {
                    cfg_test_item(&lines, *index).is_some_and(|item| {
                        ["mod ", "pub mod ", "pub(crate) mod ", "pub(super) mod "]
                            .iter()
                            .any(|start| item.starts_with(start))
                    })
                })
                .count();
            match (test_modules, tests_module_start(&lines)) {
                (0, _) => false,
                (1, Some(start)) => !module_runs_to_the_end(&code, &lines, start),
                _ => true,
            }
        }
        _ => false,
    }
}

/// Whether the `mod tests { .. }` attached to the `#[cfg(test)]` at line `start` of the masked `code` closes at the
/// end of the file.
fn module_runs_to_the_end(code: &str, lines: &[&str], start: usize) -> bool {
    let Some(opener) = lines[start..].iter().position(|line| line.trim_start().starts_with("mod tests {")) else {
        return false;
    };
    let line_start: usize = code.split_inclusive('\n').take(start + opener).map(str::len).sum();
    let Some(open) = code[line_start..].find('{').map(|offset| line_start + offset) else { return false };
    matching_brace(code, open).is_some_and(|close| code[close + 1..].trim().is_empty())
}

/// What a `needs` reason asks for: the tier-2 variables it names and whether it needs a GPU.
struct Needs {
    variables: BTreeSet<&'static str>,
    gpu: bool,
}

/// The needs of `reason` (`needs <clause> and <clause>; free comment`), or what is wrong with it. Each clause is one of
/// the documented phrases or a GPU.
fn needs(reason: &str) -> Result<Needs, String> {
    let Some(rest) = reason.strip_prefix("needs ") else {
        return Err(format!("`{reason}` does not start with `needs `"));
    };
    let mut found = Needs { variables: BTreeSet::new(), gpu: false };
    let clauses = rest.split(';').next().unwrap_or_default().split(" and ").flat_map(|part| part.split(", "));
    for clause in clauses {
        if let Some((_, variable)) = NEED_PHRASES.iter().find(|(phrase, _)| *phrase == clause) {
            found.variables.insert(variable);
        } else if GPU_NEEDS.iter().any(|gpu| clause.starts_with(gpu)) {
            found.gpu = true;
        } else {
            return Err(format!(
                "`{reason}` has the clause `{clause}`, which is neither a documented phrase nor a GPU"
            ));
        }
    }
    Ok(found)
}

/// What is wrong with the `#[ignore]` reasons of a file: an undocumented clause, a fidelity variable outside
/// `tests/it/fidelity/`, the original game outside the importer, an ignored test in `tests/it/` outside the tier-2
/// suites, or a suite whose tests do not name what the suite is for.
fn ignore_problems(path: &str, text: &str) -> Vec<String> {
    let (kind, below) = parts(path);
    let suite = (kind == "tests" && below.len() > 2).then(|| below[1]);
    let mut problems = vec![];
    for reason in ignore_reasons(text) {
        let found = match needs(reason) {
            Ok(found) => found,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        if found.variables.iter().any(|variable| FIDELITY_VARIABLES.contains(variable)) && suite != Some("fidelity") {
            problems.push(format!("`{reason}` reads a fidelity variable outside tests/it/fidelity/"));
        }
        if found.variables.contains("OPENOSAKA_ORIGINAL") && !path.starts_with(IMPORTER_DIRECTORY) {
            problems.push(format!("`{reason}` reads the original game outside the importer's tests"));
        }
        if kind == "tests" && !suite.is_some_and(|suite| TIER2_SUITES.contains(&suite)) {
            problems.push(format!(
                "`{reason}` is an ignored test in tests/it/ outside content/, original/, gpu/ and fidelity/"
            ));
        }
        let fits = match suite {
            Some("content") => found.variables.contains("OPENOSAKA_CONTENT"),
            Some("original") => found.variables.contains("OPENOSAKA_ORIGINAL"),
            Some("gpu") => found.variables.is_empty() && found.gpu,
            _ => true,
        };
        if !fits {
            problems.push(format!("`{reason}` does not name what the suite {} is for", suite.unwrap_or_default()));
        }
    }
    problems
}

/// The 1-based lines of `text` whose `#[cfg(..)]` predicate mixes `test` with another term (`any(.., test)`,
/// `all(test, ..)`); `cfg(test)` and `cfg(not(test))` stand alone.
fn mixed_test_cfgs(text: &str) -> Vec<usize> {
    let code = masked(text);
    code.lines()
        .enumerate()
        .filter(|(_, line)| {
            let line = line.trim();
            let Some(predicate) = line.strip_prefix("#[cfg(").or_else(|| line.strip_prefix("#![cfg(")) else {
                return false;
            };
            let predicate = predicate.rsplit_once(")]").map_or(predicate, |(predicate, _)| predicate);
            predicate.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == "test")
                && !matches!(predicate, "test" | "not(test)")
        })
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn source_files_stay_small() {
    let mut failures = vec![];
    for (path, text) in sources() {
        let code = non_test_lines(text);
        let tests = text.lines().count() - code;
        if code > MAX_LINES {
            failures.push(format!("{path}: {code} lines of code, over {MAX_LINES}; a file past this size mixes concerns: split it into modules by concept"));
        }
        if tests > MAX_LINES {
            failures.push(format!("{path}: a test module of {tests} lines, over {MAX_LINES}; move the tests that need only the `pub` API to tests/it/, or merge near-duplicates into a table"));
        }
    }
    fail_on(failures);
}

#[test]
fn tests_live_in_two_places() {
    fail_on(
        sources()
            .iter()
            .filter(|(path, text)| breaks_test_layout(path, text))
            .map(|(path, _)| format!("{path}: keep tests in the trailing `#[cfg(test)] mod tests` or in tests/it/"))
            .collect(),
    );
}

#[test]
fn test_cfg_is_its_own_attribute() {
    let mut failures = vec![];
    for (path, text) in sources() {
        for line in mixed_test_cfgs(text) {
            failures.push(format!("{path}:{line}: `cfg` mixes `test` with another term; Clippy's test exemptions do not see it: write `#[cfg(test)]` and the other condition as two attributes"));
        }
    }
    fail_on(failures);
}

#[test]
fn modules_are_at_most_three_deep() {
    fail_on(
        sources()
            .iter()
            .filter(|(path, _)| {
                let (kind, below) = parts(path);
                kind == "src" && below.len() > MAX_DEPTH
            })
            .map(|(path, _)| format!("{path}: deeper than src/a/b/c.rs; group by concept at a higher level"))
            .collect(),
    );
}

#[test]
fn modules_are_named_for_what_they_own() {
    let mut failures = vec![];
    for (path, _) in sources() {
        let (_, below) = parts(path);
        for part in &below {
            let name = part.strip_suffix(".rs").unwrap_or(part);
            let numbered = name
                .strip_prefix("part")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()));
            if numbered || VAGUE_NAMES.contains(&name) {
                failures.push(format!("{path}: `{name}` says nothing about what the module owns; name it for its concept, never helpers, misc, common or part2"));
            }
        }
    }
    fail_on(failures);
}

/// Every directory below `dir`, recursively; a symlink is not followed.
fn directories(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("directory is readable") {
        let entry = entry.expect("directory entry");
        if entry.file_type().expect("directory entry type").is_dir() {
            let path = entry.path();
            out.push(path.clone());
            directories(&path, out);
        }
    }
}

/// The `(parent file, child file)` of a directory whose only entry is a Rust file that fits, with the parent
/// (`dir.rs`), under the size limit, or `None` when `dir` is not such a lone-child directory.
fn lone_child_fits(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut entries = fs::read_dir(dir).expect("directory is readable");
    let child = entries.next()?.expect("directory entry").path();
    if entries.next().is_some() {
        return None;
    }
    if !child.is_file() || child.extension().is_none_or(|extension| extension != "rs") {
        return None;
    }
    let parent = dir.with_extension("rs");
    if !parent.is_file() {
        return None;
    }
    let lines = |path: &Path| non_test_lines(&fs::read_to_string(path).expect("source file is readable"));
    (lines(&parent) + lines(&child) <= MAX_LINES).then_some((parent, child))
}

#[test]
fn no_lone_child_directories() {
    let mut dirs = vec![];
    for entry in fs::read_dir(root().join("crates")).expect("crates/ is readable") {
        let src = entry.expect("crates/ entry").path().join("src");
        if src.is_dir() {
            directories(&src, &mut dirs);
        }
    }
    fail_on(
        dirs.iter()
            .filter_map(|dir| lone_child_fits(dir))
            .map(|(parent, child)| {
                format!(
                    "{}: its only file {} fits in {}; merge the two",
                    relative(child.parent().expect("a file has a directory")),
                    relative(&child),
                    relative(&parent)
                )
            })
            .collect(),
    );
}

#[test]
fn ignore_reasons_name_their_needs() {
    fail_on(
        sources()
            .iter()
            .flat_map(|(path, text)| ignore_problems(path, text).into_iter().map(move |problem| format!("{path}: {problem}; a tier-2 test is `#[ignore = \"needs ...\"]` with the documented phrases for every variable it reads, and lives under content/, original/, gpu/ or fidelity/ when in tests/it/")))
            .collect(),
    );
}

#[test]
fn the_layout_rules_see_what_they_forbid() {
    let tests = "fn f() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n}\n";
    assert!(!breaks_test_layout("crates/a/src/lib.rs", tests));
    assert!(breaks_test_layout("crates/a/src/lib.rs", &format!("{tests}#[cfg(test)]\nmod more;\n")));
    assert!(breaks_test_layout("crates/a/src/lib.rs", "#[cfg(test)]\nmod tests;\n"));
    assert!(breaks_test_layout("crates/a/src/lib.rs", "#[cfg(test)]\nmod tests {\n}\nfn after() {}\n"));
    assert!(!breaks_test_layout("crates/a/src/lib.rs", "#[cfg(test)]\nfn seam() {}\n"));
    assert!(
        !breaks_test_layout(
            "crates/a/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    const WGSL: &str = \"\nfn main() {\n}\n\";\n    const RAW: &str = r#\"\n}\n\"#;\n}\n"
        ),
        "lines of a literal at column 0 are not code"
    );
    assert!(
        breaks_test_layout(
            "crates/a/src/lib.rs",
            "#[cfg(test)]\nmod tests {\n    const A: &str = \"}\";\n}\nfn after() {}\n"
        ),
        "a quoted brace does not close the module"
    );
    assert!(breaks_test_layout("crates/a/src/x/tests.rs", ""));
    assert!(breaks_test_layout("crates/a/tests/loose.rs", ""));
    assert!(!breaks_test_layout("crates/a/tests/it/main.rs", ""));

    let ignored = |reason: &str| format!("#[test]\n#[ignore = \"{reason}\"]\nfn t() {{}}\n");
    let content = "needs imported content (OPENOSAKA_CONTENT)";
    let runtime = "needs local fixtures (OPENOSAKA_RUNTIME)";
    for (path, reason, breaks) in [
        ("crates/a/tests/it/content/x.rs", content, false),
        ("crates/a/tests/it/x.rs", content, true),
        ("crates/a/tests/it/content/x.rs", runtime, true),
        ("crates/a/tests/it/fidelity/x.rs", runtime, false),
        ("crates/a/tests/it/fidelity/x.rs", "needs local fixtures (OPENOSAKA_REVERSE); heavy replay", false),
        ("crates/a/tests/it/fidelity/x.rs", "needs imported content (OPENOSAKA_CONTENT)", false),
        ("crates/a/tests/it/content/x.rs", "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter", false),
        ("crates/a/tests/it/content/x.rs", "needs imported content (OPENOSAKA_CONTENT) and a thing", true),
        ("crates/a/tests/it/content/x.rs", "needs a GPU", true),
        ("crates/a/tests/it/content/x.rs", "needs imported content", true),
        ("crates/a/tests/it/gpu/x.rs", "needs a GPU adapter (any will do)", false),
        ("crates/a/tests/it/gpu/x.rs", "needs a Vulkan adapter and imported content (OPENOSAKA_CONTENT)", true),
        ("crates/a/tests/it/original/x.rs", "needs the original game (OPENOSAKA_ORIGINAL)", true),
        ("crates/openosaka-import/tests/it/original/x.rs", "needs the original game (OPENOSAKA_ORIGINAL)", false),
        ("crates/a/src/lib.rs", "bench: slow", true),
    ] {
        assert_eq!(!ignore_problems(path, &ignored(reason)).is_empty(), breaks, "{path}: {reason}");
    }
    assert!(ignore_problems("crates/a/src/lib.rs", &ignored(content)).is_empty());
    assert!(!ignore_problems("crates/a/src/lib.rs", "#[ignore]\nfn t() {}\n").is_empty());

    assert_eq!(mixed_test_cfgs("#[cfg(test)]\n#[cfg(not(test))]\n#[cfg(feature = \"test\")]\n"), Vec::<usize>::new());
    assert_eq!(
        mixed_test_cfgs("#[cfg(any(windows, test))]\n#[cfg(all(test, unix))]\n    #[cfg(any(a, test))]\n"),
        [1, 2, 3]
    );
}
