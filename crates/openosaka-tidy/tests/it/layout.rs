//! The source layout (file size, module depth, lone-child directories) and the test layout (where tests live, how
//! tier-2 tests are marked). Each rule added after the code existed keeps a debt list of the files that broke it then:
//! the list only shrinks, and a file that follows the rule must leave it.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::support::{check_debt, fail_on, non_test_lines, relative, root, sources, tests_module_start};

/// A file past this size mixes concerns; split it into modules by concept. Counted separately for the code and for
/// its trailing test module.
const MAX_LINES: usize = 1000;

/// The deepest module path under `src/`: `src/a/b/c.rs`.
const MAX_DEPTH: usize = 3;

/// The tier-2 suites under `tests/it/`, by what their tests need.
const TIER2_SUITES: &[&str] = &["content", "original", "gpu", "fidelity"];

/// The variables only the comparisons with the original (`tests/it/fidelity/`) may read.
const FIDELITY_VARIABLES: &[&str] = &["OPENOSAKA_RUNTIME", "OPENOSAKA_REVERSE"];

/// Files whose tests were not yet in one of the two places when the rule was added.
const TEST_LAYOUT_DEBT: &[&str] = &[
    "crates/openosaka-app/src/simulate.rs",
    "crates/openosaka-app/src/simulate/tests.rs",
    "crates/openosaka-audio/src/lib.rs",
    "crates/openosaka-audio/tests/content.rs",
    "crates/openosaka-config/src/keys.rs",
    "crates/openosaka-config/src/keys/tests.rs",
    "crates/openosaka-config/src/lib.rs",
    "crates/openosaka-config/src/tests.rs",
    "crates/openosaka-content/src/physics.rs",
    "crates/openosaka-content/src/physics/tests.rs",
    "crates/openosaka-render/src/context.rs",
    "crates/openosaka-render/src/lib.rs",
    "crates/openosaka-render/src/tests.rs",
    "crates/openosaka-render/src/tests/outputs.rs",
    "crates/openosaka-render/src/tests/scale.rs",
    "crates/openosaka-runtime/src/persistence.rs",
    "crates/openosaka-runtime/src/persistence/tests.rs",
    "crates/openosaka-runtime/src/world.rs",
    "crates/openosaka-runtime/src/world/build.rs",
    "crates/openosaka-runtime/src/world/dress_audit.rs",
    "crates/openosaka-runtime/src/world/dress_audit/tests.rs",
    "crates/openosaka-runtime/src/world/tests.rs",
    "crates/openosaka-runtime/src/world/tests/audio.rs",
    "crates/openosaka-runtime/src/world/tests/background.rs",
    "crates/openosaka-runtime/src/world/tests/cadence.rs",
    "crates/openosaka-runtime/src/world/tests/carried.rs",
    "crates/openosaka-runtime/src/world/tests/frames.rs",
    "crates/openosaka-runtime/src/world/tests/hidden.rs",
    "crates/openosaka-runtime/src/world/tests/lifecycle.rs",
    "crates/openosaka-runtime/src/world/tests/relocation.rs",
    "crates/openosaka-runtime/src/world/tests/resolution.rs",
    "crates/openosaka-runtime/src/world/tests/secondary.rs",
    "crates/openosaka-runtime/src/world/tests/shop.rs",
    "crates/openosaka-runtime/src/world/tests/transitions.rs",
    "crates/openosaka-runtime/src/world/transition_audit.rs",
    "crates/openosaka-runtime/src/world/transition_audit/tests.rs",
    "crates/openosaka-scene/src/camera.rs",
    "crates/openosaka-scene/src/camera/tests.rs",
    "crates/openosaka-scene/src/lib.rs",
    "crates/openosaka-scene/src/scene.rs",
    "crates/openosaka-scene/src/scene/colliders.rs",
    "crates/openosaka-scene/src/scene/colliders/tests.rs",
    "crates/openosaka-scene/src/scene/tests.rs",
    "crates/openosaka-scene/src/scene/tv_overlay.rs",
    "crates/openosaka-scene/src/scene/tv_overlay/tests.rs",
    "crates/openosaka-scene/src/secondary.rs",
    "crates/openosaka-scene/src/secondary/cloth.rs",
    "crates/openosaka-scene/src/secondary/cloth/modern.rs",
    "crates/openosaka-scene/src/secondary/cloth/modern/tests.rs",
    "crates/openosaka-scene/src/secondary/cloth/tests.rs",
    "crates/openosaka-sim/src/shop.rs",
];

/// Files deeper than [`MAX_DEPTH`] when the rule was added.
const DEPTH_DEBT: &[&str] = &[
    "crates/openosaka-scene/src/scene/reference/replay/callbacks.rs",
    "crates/openosaka-scene/src/scene/reference/replay/calls.rs",
    "crates/openosaka-scene/src/scene/reference/replay/prepared.rs",
    "crates/openosaka-scene/src/secondary/cloth/modern/tests.rs",
];

/// Directories holding a single file that fits in its parent when the rule was added.
const LONE_CHILD_DEBT: &[&str] = &[
    "crates/openosaka-app/src/cli",
    "crates/openosaka-scene/src/secondary/cloth/modern",
    "crates/openosaka-sim/src/actor",
];

/// Files whose `#[ignore]` reasons or suites did not follow the tier-2 rules when the rule was added.
const IGNORE_DEBT: &[&str] = &[
    "crates/openosaka-app/tests/it/cli.rs",
    "crates/openosaka-app/tests/it/ending_click.rs",
    "crates/openosaka-app/tests/it/mcp.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end/examples.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end/fallback.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end/hair.rs",
    "crates/openosaka-app/tests/it/mods_end_to_end/physics.rs",
    "crates/openosaka-app/tests/it/replay.rs",
    "crates/openosaka-app/tests/it/sim_original/appearance.rs",
    "crates/openosaka-app/tests/it/sim_original/audio_events.rs",
    "crates/openosaka-app/tests/it/sim_original/controller.rs",
    "crates/openosaka-app/tests/it/sim_original/ending.rs",
    "crates/openosaka-app/tests/it/sim_original/ending_tv.rs",
    "crates/openosaka-app/tests/it/sim_original/persistence.rs",
    "crates/openosaka-app/tests/it/sim_original/shopping.rs",
    "crates/openosaka-app/tests/it/sim_original/simulation.rs",
    "crates/openosaka-app/tests/it/sim_original/sound_cues.rs",
    "crates/openosaka-audio/tests/content.rs",
    "crates/openosaka-content/tests/it/patch.rs",
    "crates/openosaka-content/tests/it/store.rs",
    "crates/openosaka-import/tests/it/anim.rs",
    "crates/openosaka-import/tests/it/content_anim.rs",
    "crates/openosaka-import/tests/it/content_model.rs",
    "crates/openosaka-import/tests/it/content_sound.rs",
    "crates/openosaka-import/tests/it/content_texture.rs",
    "crates/openosaka-import/tests/it/game.rs",
    "crates/openosaka-import/tests/it/legacy_save.rs",
    "crates/openosaka-import/tests/it/mod_anim/build.rs",
    "crates/openosaka-import/tests/it/mod_inputs.rs",
    "crates/openosaka-import/tests/it/mod_models/files.rs",
    "crates/openosaka-import/tests/it/mod_models/garments.rs",
    "crates/openosaka-import/tests/it/mod_models/normalisation.rs",
    "crates/openosaka-import/tests/it/model.rs",
    "crates/openosaka-import/tests/it/modpack.rs",
    "crates/openosaka-import/tests/it/sound.rs",
    "crates/openosaka-import/tests/it/sound_pack.rs",
    "crates/openosaka-import/tests/it/texture.rs",
    "crates/openosaka-import/tests/it/ui.rs",
    "crates/openosaka-render/src/tests.rs",
    "crates/openosaka-render/src/tests/outputs.rs",
    "crates/openosaka-render/src/tests/scale.rs",
    "crates/openosaka-runtime/src/world/profile.rs",
    "crates/openosaka-runtime/src/world/tests/audio.rs",
    "crates/openosaka-runtime/src/world/tests/background.rs",
    "crates/openosaka-runtime/src/world/tests/cadence.rs",
    "crates/openosaka-runtime/src/world/tests/carried.rs",
    "crates/openosaka-runtime/src/world/tests/frames.rs",
    "crates/openosaka-runtime/src/world/tests/hidden.rs",
    "crates/openosaka-runtime/src/world/tests/lifecycle.rs",
    "crates/openosaka-runtime/src/world/tests/relocation.rs",
    "crates/openosaka-runtime/src/world/tests/resolution.rs",
    "crates/openosaka-runtime/src/world/tests/secondary.rs",
    "crates/openosaka-runtime/src/world/tests/transitions.rs",
    "crates/openosaka-runtime/tests/it/content_cutover_parity.rs",
    "crates/openosaka-runtime/tests/it/presented_frames.rs",
    "crates/openosaka-runtime/tests/it/secondary_physics/contacts.rs",
    "crates/openosaka-runtime/tests/it/secondary_physics/contract.rs",
    "crates/openosaka-runtime/tests/it/secondary_physics/fit.rs",
    "crates/openosaka-runtime/tests/it/secondary_physics/motion.rs",
    "crates/openosaka-runtime/tests/it/secondary_physics/skin.rs",
    "crates/openosaka-runtime/tests/it/session.rs",
    "crates/openosaka-runtime/tests/it/session_debug.rs",
    "crates/openosaka-runtime/tests/it/visual_physics.rs",
    "crates/openosaka-scene/src/scene/setup_derivation.rs",
    "crates/openosaka-scene/src/scene/tv_overlay/tests.rs",
    "crates/openosaka-scene/tests/it/autonomous_scene.rs",
    "crates/openosaka-scene/tests/it/camera_manual.rs",
    "crates/openosaka-scene/tests/it/camera_oracle.rs",
    "crates/openosaka-scene/tests/it/content_assets.rs",
    "crates/openosaka-scene/tests/it/item_models.rs",
    "crates/openosaka-scene/tests/it/reference_inputs.rs",
    "crates/openosaka-sim/tests/it/action/gadgets.rs",
    "crates/openosaka-sim/tests/it/action/home.rs",
    "crates/openosaka-sim/tests/it/action/kitchen.rs",
    "crates/openosaka-sim/tests/it/action/sleep.rs",
    "crates/openosaka-sim/tests/it/blend_pose.rs",
    "crates/openosaka-sim/tests/it/callbacks.rs",
    "crates/openosaka-sim/tests/it/continuation.rs",
    "crates/openosaka-sim/tests/it/controller_idle.rs",
    "crates/openosaka-sim/tests/it/ending_draws.rs",
    "crates/openosaka-sim/tests/it/root.rs",
    "crates/openosaka-sim/tests/it/setter.rs",
    "crates/openosaka-sim/tests/it/setup_environment.rs",
    "crates/openosaka-sim/tests/it/setup_lighting.rs",
    "crates/openosaka-sim/tests/it/shopping.rs",
    "crates/openosaka-sim/tests/it/simulation.rs",
    "crates/openosaka-sim/tests/it/tv_overlay.rs",
    "crates/openosaka-sim/tests/it/walk_chain.rs",
    "crates/openosaka-sim/tests/it/walk_loop.rs",
];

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
            let lines: Vec<&str> = text.lines().collect();
            let test_modules = lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.trim() == "#[cfg(test)]")
                .filter(|(index, _)| {
                    lines[index + 1..].iter().find(|next| !next.trim_start().starts_with("#[")).is_some_and(|next| {
                        let item = next.trim_start();
                        ["mod ", "pub mod ", "pub(crate) mod ", "pub(super) mod "]
                            .iter()
                            .any(|start| item.starts_with(start))
                    })
                })
                .count();
            match (test_modules, tests_module_start(&lines)) {
                (0, _) => false,
                (1, Some(start)) => {
                    // The module runs to the end of the file: its body is indented and its `}` is the last line.
                    let body: Vec<&str> = lines[start..]
                        .iter()
                        .skip_while(|line| !line.starts_with("mod tests {"))
                        .skip(1)
                        .copied()
                        .filter(|line| !line.trim().is_empty())
                        .collect();
                    let Some((last, inside)) = body.split_last() else { return true };
                    *last != "}" || inside.iter().any(|line| !line.starts_with(char::is_whitespace))
                }
                _ => true,
            }
        }
        _ => false,
    }
}

/// The reason of an `#[ignore]` line (`#[ignore = "reason"]`), `Some("")` for a bare `#[ignore]`, `None` for any other
/// line.
fn ignore_reason(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("#[ignore")?;
    Some(rest.split_once('"').and_then(|(_, reason)| reason.rsplit_once('"')).map_or("", |(reason, _)| reason))
}

/// Whether a file marks a tier-2 test against the rules: a reason that does not start with `needs `, a fidelity
/// variable outside `tests/it/fidelity/`, or an ignored test in `tests/it/` outside the tier-2 suites.
fn breaks_ignore_rules(path: &str, text: &str) -> bool {
    let (kind, below) = parts(path);
    let suite = (kind == "tests" && below.len() > 2).then(|| below[1]);
    text.lines().filter_map(ignore_reason).any(|reason| {
        !reason.starts_with("needs ")
            || (FIDELITY_VARIABLES.iter().any(|variable| reason.contains(variable)) && suite != Some("fidelity"))
            || (kind == "tests" && !suite.is_some_and(|suite| TIER2_SUITES.contains(&suite)))
    })
}

#[test]
fn source_files_stay_small() {
    let mut failures = vec![];
    for (path, text) in sources() {
        let code = non_test_lines(&text);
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
    let offenders =
        sources().into_iter().filter(|(path, text)| breaks_test_layout(path, text)).map(|(path, _)| path).collect();
    check_debt(
        "TEST_LAYOUT_DEBT",
        TEST_LAYOUT_DEBT,
        &offenders,
        "a test lives in the one trailing `#[cfg(test)] mod tests { .. }` of the file that defines the private item it needs, or in the crate's tests/it/ when the `pub` API suffices; no tests.rs, no tests/ directory under src/, no other test module, no loose tests/*.rs",
    );
}

#[test]
fn modules_are_at_most_three_deep() {
    let offenders = sources()
        .into_iter()
        .filter(|(path, _)| {
            let (kind, below) = parts(path);
            kind == "src" && below.len() > MAX_DEPTH
        })
        .map(|(path, _)| path)
        .collect();
    check_debt("DEPTH_DEBT", DEPTH_DEBT, &offenders, "deeper than src/a/b/c.rs; group by concept at a higher level");
}

/// Every directory below `dir`, recursively.
fn directories(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).expect("directory is readable") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            out.push(path.clone());
            directories(&path, out);
        }
    }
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
    let lines = |path: &Path| non_test_lines(&fs::read_to_string(path).expect("source file is readable"));
    let offenders: BTreeSet<String> = dirs
        .iter()
        .filter(|dir| {
            let entries: Vec<_> = fs::read_dir(dir).expect("directory is readable").map(|entry| entry.expect("directory entry").path()).collect();
            let parent = dir.with_extension("rs");
            matches!(entries.as_slice(), [child] if child.is_file() && child.extension().is_some_and(|extension| extension == "rs") && parent.is_file() && lines(&parent) + lines(child) <= MAX_LINES)
        })
        .map(|dir| relative(dir))
        .collect();
    check_debt(
        "LONE_CHILD_DEBT",
        LONE_CHILD_DEBT,
        &offenders,
        "a directory with one file that fits in its parent file; merge the two",
    );
}

#[test]
fn ignore_reasons_name_their_needs() {
    let offenders =
        sources().into_iter().filter(|(path, text)| breaks_ignore_rules(path, text)).map(|(path, _)| path).collect();
    check_debt(
        "IGNORE_DEBT",
        IGNORE_DEBT,
        &offenders,
        "a tier-2 test is `#[ignore = \"needs ...\"]` naming every variable it reads; OPENOSAKA_RUNTIME and OPENOSAKA_REVERSE only under tests/it/fidelity/; an ignored test in tests/it/ lives under content/, original/, gpu/ or fidelity/",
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
    assert!(breaks_test_layout("crates/a/src/x/tests.rs", ""));
    assert!(breaks_test_layout("crates/a/tests/loose.rs", ""));
    assert!(!breaks_test_layout("crates/a/tests/it/main.rs", ""));

    let ignored = |reason: &str| format!("#[test]\n#[ignore = \"{reason}\"]\nfn t() {{}}\n");
    assert!(!breaks_ignore_rules(
        "crates/a/tests/it/content/x.rs",
        &ignored("needs imported content (OPENOSAKA_CONTENT)")
    ));
    assert!(breaks_ignore_rules("crates/a/tests/it/x.rs", &ignored("needs imported content (OPENOSAKA_CONTENT)")));
    assert!(breaks_ignore_rules(
        "crates/a/tests/it/content/x.rs",
        &ignored("needs local fixtures (OPENOSAKA_RUNTIME)")
    ));
    assert!(!breaks_ignore_rules(
        "crates/a/tests/it/fidelity/x.rs",
        &ignored("needs local fixtures (OPENOSAKA_RUNTIME)")
    ));
    assert!(breaks_ignore_rules("crates/a/src/lib.rs", "#[ignore]\nfn t() {}\n"));
    assert!(breaks_ignore_rules("crates/a/src/lib.rs", &ignored("bench: slow")));
}
