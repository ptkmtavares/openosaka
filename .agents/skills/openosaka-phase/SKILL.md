---
name: openosaka-phase
description: Use when planning or executing a workspace re-architecture phase, changing crate ownership or carrying out a multi-commit structural migration.
---

# Running a re-architecture phase

Re-architecture is a means to improve a concrete design, not a deliverable in itself. Rebuild incrementally, preserve original gameplay and keep every commit building and passing its own crates' tests. A good phase leaves fewer assumptions, clearer ownership and more confidence in future changes.

## Establish scope and baseline

1. Read `AGENTS.md`, `ARCHITECTURE.md`, `knowledge/rearchitecture/roadmap.md` and the phase plan in `knowledge/rearchitecture/`. The roadmap is local-only; if missing, ask the maintainer for the plan. Identify the branch, ordered commits, constraints, verification and acceptance criteria before editing.
2. Inspect current code, callers, tests and actual crate graph. Check branch/status and existing changes; do not discard or overwrite unrelated work. Establish the known baseline, including failures that already exist. For original-layer structural changes, record the immutable release baseline from `skill://openosaka-game-logic` before editing.
3. Identify the concrete friction: duplicated semantics, awkward ownership, costly repeated work, untestable behavior, dependency direction or a platform boundary. State the target invariant and the simplest sufficient end state. Do not introduce layers, traits, generic frameworks or crates merely to achieve symmetry or a diagram.
4. Create the topic branch named after its purpose, not a phase number. Branch from `main`, or the previous phase branch if stacked and not merged:

   ```sh
   git switch -c rearch/<topic> main
   # or: git switch -c rearch/<topic> rearch/<previous>
   ```

   Reuse the planned branch if it exists and is appropriate. Do not reset it or silently change the base.

## Design the migration

- Organize by stable concepts and ownership. Keep interfaces narrow, implementations cohesive and dependency direction deliberate. A new crate needs a concrete boundary; a new public abstraction needs real clients or a demonstrable design constraint. See `skill://openosaka-code` and `skill://openosaka-deps`.
- Prefer small vertical steps that establish a complete invariant: move an owner and its callers together; extract a validated representation and use it; separate preparation from execution without leaving both authoritative. Do not create intermediate abstraction layers that have no planned removal.
- Separate behavior changes, structural moves, dependency updates and optimizations into reviewable logical changes where possible. A structural change is not a license to fix gameplay. If the plan requires a player-visible original-layer change, stop that part and obtain evidence and explicit approval first.
- Prefer immediate migration of internal callers over aliases and compatibility shims. If a transitional path is necessary for a green commit or a genuine external contract, document its scope and removal condition. Keep migration history in commits/knowledge, not permanent source comments.
- Adapt implementation details to discoveries in the code, but do not silently alter approved scope or acceptance criteria. If the phase's central premise is wrong, surface the evidence and request a revised plan instead of pursuing the original steps mechanically.

## Execute one logical step per commit

Read the relevant code, implement the focused change, update affected behavior tests and documentation, then verify. Do not mix drive-by formatting or unrelated cleanup into the step. Keep each commit independently understandable.

Before each commit run, for the crates it changes and the ones that use a changed interface:

```sh
cargo clippy -p <crate> --all-targets --locked -- -D warnings
cargo nextest run -p <crate> --locked
```

On the last commit of the series run the full gate:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
```

Also run:

- `bash .github/scripts/features.sh` when a feature or `cfg(feature)` gate changes;
- Clippy for `x86_64-pc-windows-msvc` with cargo-xwin when `cfg(windows)` code changes;
- dependency checks from `skill://openosaka-deps` when the dependency graph changes;
- the relevant tier-2/fidelity tests when resources are available, and targeted checks for unsafe, format or platform changes as appropriate.

For an original-layer structural phase, run the equivalence guard before the first commit and after every commit, comparing against the immutable pre-phase baseline. Traces/captures must be identical, allocations unchanged and performance within noise unless an approved step explicitly changes the performance contract. Use the same workloads and investigate the first divergence. A successful build is not evidence of fidelity.

Do not commit a step as verified when a mandatory check fails or cannot be run. Fix the problem or leave the step uncommitted and report the blocker; only the maintainer can authorize a deviation. The checks of one commit do not replace the full gate at the end of the series: fix what it finds before handing over.

## Keep the architecture true

- `crates/openosaka-tidy/tests/it/layout.rs` enforces 1000 lines before trailing tests (tests have their own cap), maximum three components under `src/` and the single-file directory rule. Split by concept, not by arbitrary line count.
- A crate gaining/losing an internal edge updates `INTERNAL` in `crates/openosaka-tidy/tests/it/graph.rs` and the crate map in `ARCHITECTURE.md` in the same commit. Ownership changes update the relevant code map as well. External graph changes follow the approval procedure in `skill://openosaka-deps`.
- Do not weaken lints, graph/layout constraints, tests or architecture checks just to fit a new design. Update a declared constraint only when the maintainer has approved the policy change.
- Verify the final interface and callers: no obsolete public surface, duplicated authority, stale feature paths, unneeded dependencies, compatibility shims without a reason or inaccurate docs.

## Commits and completion

Use Conventional Commits (`refactor(scene): ...`). The body explains the engineering reason and the verification actually performed; do not claim checks you did not run. Never publish machine-specific hardware, device/output names, paths or local-only content in messages. Keep unrelated existing changes out of commits.

Finish with a concise handoff:

- Commit list (`git log --oneline main..HEAD`; identify the actual stacked base if applicable) and every planned step marked committed or explicitly deferred with reason.
- Resulting ownership/interface changes and the concrete problem solved.
- Commands run and results, fidelity/performance comparisons where required, and unrun checks with reasons. Distinguish unchanged baseline problems from regressions.
- Remaining risks, decisions requiring maintainer approval, and any intentionally deferred cleanup.

Never push, merge into `main`, rewrite existing shared history or bypass a required gate without explicit authorization. Completion means the planned result and evidence exist, not merely that a patch was written.
