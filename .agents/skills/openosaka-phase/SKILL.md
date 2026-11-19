---
name: openosaka-phase
description: Use when executing a re-architecture phase.
---

# Running a re-architecture phase

The workspace is rebuilt incrementally, crate by crate, with gameplay preserved and the tree green after every commit.
Each phase has its own plan; this is how to execute one.

## Steps

1. Read `knowledge/rearchitecture/roadmap.md` (the order and goal of every phase) and the phase plan in
   `knowledge/rearchitecture/`. The roadmap is local-only; if it is missing, ask the maintainer for the plan.
   Done when you can name the phase's branch, its commits in order and its verification.
2. Create the branch named after what the phase does, never a number. Branch from `main`, or from the previous phase's
   branch when the phases are stacked and the maintainer has not merged it yet:

   ```sh
   git switch -c rearch/<topic> main        # or: git switch -c rearch/<topic> rearch/<previous>
   ```

3. Execute the plan one logical step per commit. Before each commit the tree is green:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   cargo nextest run --workspace --locked
   bash .github/scripts/features.sh        # when a feature or a cfg(feature) gate changes
   ```

   When `cfg(windows)` code changes, also run Clippy for `x86_64-pc-windows-msvc` with cargo-xwin. Commit subjects
   follow Conventional Commits (`refactor(scene): ...`); the body says why and how it was verified.
   Never write machine-specific details (hardware models, device or output names, paths) in a message: it is
   published.
4. Keep the machine checks true as you go:
   - a file past 1000 lines of code, a module past three levels, a directory with one file: split or merge by concept
     (`crates/openosaka-tidy/tests/it/layout.rs`);
   - a debt list in tidy (`TEST_LAYOUT_DEBT`, `DEPTH_DEBT`, `LONE_CHILD_DEBT`, `IGNORE_DEBT`): when a change makes a
     listed file follow the rule, remove it from the list in the same commit; never add to a list;
   - a crate gaining or losing an internal edge: update `INTERNAL` (`tests/it/graph.rs`) and ARCHITECTURE.md's crate
     map in the same commit;
   - a crate's ownership changing: update ARCHITECTURE.md (it describes what exists; `## Direction` is the target).
5. Gameplay is preserved. A step that would change gameplay stops the phase: ask the maintainer for approval first. A
   structural phase proves it with the equivalence guard of `skill://openosaka-game-logic` (traces and captures
   identical, allocation counts unchanged) before the first commit and after every commit.
6. Finish with a summary to the maintainer: the commits (`git log --oneline main..HEAD`), the verification you ran,
   what the plan deferred and why. Done when the summary lists every planned step as committed or explicitly
   deferred. Never push or merge into `main` without explicit authorization.
