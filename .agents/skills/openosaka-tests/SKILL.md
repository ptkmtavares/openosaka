---
name: openosaka-tests
description: Use when designing, adding, reviewing, rewriting or deleting tests, including regressions, parser robustness, determinism, fidelity and differential verification.
---

# Tests in OpenOsaka

A test earns its place by protecting a meaningful contract or invariant against a plausible bug. Test externally observable behavior where possible, and the internal algorithms where their correctness cannot be adequately isolated through the public interface. Tests should enable implementation changes, not fossilize implementation shape.

Code: `skill://openosaka-code`. Original behavior and release equivalence: `skill://openosaka-game-logic`. New test dependencies require `skill://openosaka-deps`.

## Choose what to protect

Before keeping a test, name the later change that would break it and what the player, a save or a mod would lose. With no plausible answer it is a temporary check: write it, run it, report what it showed, and delete it before the commit. Drawing geometry, icons, colors, constants and layout that nobody is going to revisit are temporary checks; look at a frame of them too.

These are worth keeping:

- Gameplay through the public interface: actions, economy, shop, items, endings, event order and pause/time semantics. Same seed plus same inputs within a build must reach the same relevant state and event sequence.
- Format and mod contracts: valid/invalid input, boundary lengths, version handling, round trips, unknown data preservation, ordering and mod layering. Persistence: failed or interrupted writes, corrupt files never overwritten, unknown items from removed mods retained. Model crash/failure cases accurately; a successful normal write is not evidence of crash safety.
- User-visible CLI contracts: exit codes, `warning:`/`error:` prefixes, `compiled_out`, and MCP stdout isolation. Validate structured output semantically; exact text only where it is a real compatibility contract.
- Internal invariants that guard meaningful failures: numeric bounds, data structure consistency, state transitions, algorithm equivalence, cache invalidation and unsafe preconditions. Prefer the smallest relevant scope; do not drive the entire game to test a small parser or numerical primitive.
- Regressions: a minimal one for each bug that another change could bring back. Derive the expectation from the contract, independent calculation or trustworthy evidence; confirm that the test fails before the fix (or demonstrate the old failure another way). A new test that passes both versions may still be valuable but does not establish regression coverage by itself.

## Test design

Choose techniques according to the likely failure mode. Do not mechanically apply every technique to every feature.

- **Examples and boundaries:** ordinary cases, empty/singleton input, exact thresholds and just either side, invalid states, overflow limits and relevant combinations. Prefer small hand-written cases that make the expected result obvious.
- **Table-driven tests:** one check function per behavior and one named row per case. Run the same contract cases against genuinely interchangeable implementations (portable/optimized paths, readers or strategies with matching semantics). Avoid unrelated cases in one giant table. Use separate tests when their setups or invariants differ.
- **Properties:** check a real invariant over generated or exhaustively enumerated small inputs: conservation where defined, monotonicity, round-trip preservation, ordering, determinism, or bounded resource behavior. Never assert a property that the original contract does not guarantee. Round trips alone can miss a matching encoder/decoder bug; include independent expected cases.
- **Differential tests:** compare an optimized path against a simple trusted reference or independent evidence. Use common inputs, compare meaningful outputs and ensure both paths are actually exercised. Do not generate the expected value by invoking the implementation under test. For original fidelity use the dedicated guard, not self-generated snapshots.
- **Robustness:** malformed, truncated, oversized and inconsistent data; invalid references; failures during I/O or persistence. Test that bad input fails safely with bounded work/allocation. A no-panic test is useful but not a substitute for asserting rejection or correct acceptance.
- **Integration:** exercise public contracts and real boundaries that small tests cannot cover (CLI, Session, imported content, feature-off behavior). Keep setup narrow and deterministic; avoid test-only production APIs and mocking wiring merely to prove a method was called.

## Avoid brittle or misleading tests

Remove or replace digests, golden frames and frozen whole-subsystem outputs that only pin the current implementation; arbitrary intermediate floats/counts; wording beyond a stable contract; tautologies; wiring assertions; and implementation-specific timing or allocation budgets. Benchmarks belong in `openosaka debug bench`. Exact values are appropriate when defined by an external format, original behavior, algorithm or independently specified numerical contract; use fidelity comparisons in their designated tier. Do not introduce arbitrary tolerances to hide discrepancies.

Delete an obsolete pin only after equivalent meaningful behavior coverage exists. For a broken contract test, diagnose the failure and fix the implementation or deliberately approve the contract change. Never weaken tests, change expected values, ignore failures or regenerate fixtures merely to make the suite green. A failing test must make it possible to identify the specific case and contract.

## Where tests live

Exactly two locations (`tests_live_in_two_places` in tidy):

1. A file's trailing `#[cfg(test)] mod tests`, first line `use super::*;`, one per file. Use for private items and focused invariants; local helpers stay inside it.
2. The crate's `tests/it/` binary when the public API suffices. `tests/it/main.rs` declares modules; `tests/it/support.rs` holds shared setup (split into `support/` children past 1000 lines, respecting layout rules). A new loose file under `tests/` creates another binary/link step; add a module instead. The crate has one crate-level `#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "...")]` and a `//!` line.

Never create `src/**/tests.rs`, a test directory under `src/`, an out-of-line `#[cfg(test)] mod x;`, a second test module in a file or loose `tests/foo.rs`. Do not increase visibility solely for a test; use location 1. Runnable rustdoc examples are documentation of public contracts, not a third location for the test suite; follow workspace tooling and policy for running them.

## Tiers and environment

- **Tier 1:** runs everywhere including CI, no `#[ignore]`, data built in code, no imported content or original game. Use synthetic stores and synthetic native saves via `openosaka_content::native_save::encode_native_save` as appropriate. Prefer deterministic input and virtual/simulation time. No fixed `std::thread::sleep`: drive progress explicitly or poll the observed condition every 10 ms with a 10 s deadline. Shrink a test taking over two seconds to the smallest input reaching the asserted state.
- **Tier 2:** uses external resources and carries one `#[ignore = "needs ..."]` naming all variables it reads. Under `tests/it/`:
  - `content/`: imported content (`OPENOSAKA_CONTENT`), optionally GPU adapter;
  - `original/`: original game files (`OPENOSAKA_ORIGINAL`), only importer and app import tests; never execute the game;
  - `gpu/`: GPU adapter without content;
  - `fidelity/`: comparisons with original captures, the only tests reading `OPENOSAKA_RUNTIME` or `OPENOSAKA_REVERSE`. Inline tests never read these variables.
- Missing variables/paths must fail with an actionable message when the test is explicitly run. Never silently skip, hardcode local paths or fall back to repository `original/`, `reverse/` or other local-only trees.
- Use `openosaka-testkit` for system-temp scratch directories and these four variables: `Scratch::new(name)`, `content()`, `original()`, `runtime()`, `reverse()`. A test spawning a child of its own binary takes `Scratch::exclusive`. Do not duplicate helpers. Keep tests independent, safe under parallel execution and insensitive to test order; avoid global mutable environment/state.

## Write readable cases

```rust
fn check(key: &str, setup: Setup, expected: Effect) {
    let mut world = synthetic::world(setup);
    world.run_action(key);
    assert_eq!(world.effect(), expected, "action {key}");
}

#[test]
fn actions_change_what_the_player_sees() {
    const CASES: &[(&str, Setup, Effect)] = &[
        ("eat", Setup::Hungry, Effect::Fed),
        ("sleep", Setup::Tired, Effect::Asleep),
    ];
    for (key, setup, expected) in CASES {
        check(key, *setup, *expected);
    }
}
```

Name the behavior, not the implementation. Assertion messages identify the failing case, seed/input and expected/actual values as useful. Keep setup and expected values visible; do not abstract assertions into a framework. Build the smallest synthetic world that exercises the behavior; `crates/openosaka-sim/tests/it/synthetic_world.rs` is the model. Use fixed, recorded seeds for reproducibility, and broader seeds locally when investigating. Keep every newly discovered minimal failing case as a human-readable regression.

## Drive the game through its interface

Integration tests drive the game through `openosaka-runtime`'s `Session`:

```rust
Session::with(&content, &config, |session| {
    session.command(Command::Click { x, y }).expect("click is accepted");
    session.step(60)?;
    let state = session.state();
    let events = session.drain_events();
    Ok((state, events))
})
```

`step` uses game-clock ticks (none while paused); `state` returns typed `WorldState`; `drain_events` returns events since the last drain. Assert the relevant state/effects rather than private wiring. A genuinely missing runtime capability belongs in `Command`, not a test-only back door; do not add commands solely to reach otherwise private internals. Capture, replay, compare and benchmark through `openosaka debug`, never an ad hoc script.

## Robustness tools

- `proptest` is approved only as an `openosaka-import` dev-dependency. `crates/openosaka-import/tests/it/hostile.rs` has generators and the fixed-seed `check` runner. Construct valid files, damage them, and assert refusal or valid acceptance, never panic or exceed the ceiling. Convert shrunk failures to hand-written regressions. `PROPTEST_CASES=100000` enables a longer local soak. Do not use elsewhere without approval.
- Coverage-guided fuzzing is valuable for decoders and hostile inputs, and Miri for supported pure-Rust unsafe paths. Use existing approved tooling or request approval for new harnesses/dependencies. Run targeted fuzzing with bounds and retain minimized regressions; Miri findings must be investigated, but a clean run does not establish soundness. Neither is a new mandatory CI gate by this skill.
- `cargo-mutants` runs locally on `openosaka-sim` to find missed behavioral assertions, not as a CI gate. Investigate meaningful surviving mutations rather than adding implementation pins for a score. Coverage is a diagnostic, not the goal.

## Run and report

Tier 1 uses the `test` profile of `Cargo.toml` (workspace crates unoptimised, dependencies optimised) and tiers 2 and fidelity its `tier2` profile through `--cargo-profile tier2`; never pass `--release` for nextest (fat LTO links each test binary). A test is fast unoptimised: no long numeric loop, no thousands of fuzz cases, no real-time wait; a crate whose tests cannot avoid one gets a `[profile.test.package.<crate>]` override. Nextest profiles live in `.config/nextest.toml`:

```sh
cargo nextest run --workspace --offline
cargo nextest run -p <crate> --offline [<filter>]
cargo nextest run --workspace --offline --cargo-profile tier2 --profile tier2 --run-ignored all
cargo nextest run --workspace --offline --cargo-profile tier2 --profile fidelity --run-ignored all
```

Tier 2 requires its variables and excludes fidelity; the fidelity profile runs comparisons with the original. The bracketed filter is optional notation, not a literal shell argument. Run focused tests while iterating, then the required workspace gates from `skill://openosaka-phase`. Run `cargo test --doc --workspace --locked` when relevant runnable documentation changes and the workspace supports it (nextest does not run doctests). Report actual executed suites, skipped external tiers, failures and their reasons. Never claim coverage, equivalence or a passed test that was not established.
