---
name: openosaka-tests
description: Use when adding, rewriting or deleting tests.
---

# Tests in OpenOsaka

A test earns its place by catching a bug a player, a modder or a save file would notice. Everything else is a pin that
breaks on harmless refactors and teaches agents to re-pin instead of think. Code style: `skill://openosaka-code`.

## Keep

- Gameplay behavior through the public interface: actions, economy, shop, items, endings, as a player drives them.
- Same-seed determinism within one build: two runs with the same seed and inputs reach the same state.
- Format and mod contracts: what a reader accepts and rejects, round trips of the native formats, mod layering rules.
- Persistence safety: a save survives a crash mid-write, an unknown item from a removed mod is kept, a corrupt file
  is reported and never overwritten.
- User-visible CLI contracts: exit codes, the `warning:`/`error:` lines, `compiled_out` behavior, the MCP stdout rule.

## Delete

- Digests, golden frames and frozen outputs of whole subsystems: they fail on every intended change and explain nothing.
- Frozen floats and counts that restate an implementation detail of this code.
- Wording of messages beyond the stable prefix a user or script relies on.
- Wiring (that A calls B), tautologies, tests that restate a constant.
- Timing and allocation budgets: they belong to `openosaka debug bench`, not to the suite.

An old test is deleted only after an equivalent behavior test exists. When a refactor breaks a contract test, fix the
code or update the contract deliberately; when it breaks a pin, delete the pin.

## Where a test lives

Exactly one of two places (`tests_live_in_two_places` in tidy):

1. **The trailing `mod tests` of the file that defines the private item the test needs.** One per file, last in the
   file, first line `use super::*;`. Helpers used only by these tests live inside it.
2. **The crate's `tests/it/` binary** when the `pub` API suffices. `tests/it/main.rs` declares the modules,
   `tests/it/support.rs` holds what several modules share (add `support/` children past 1000 lines). A new file in
   `tests/` is a new binary and a new link step: add a module instead. The crate carries one crate-level
   `#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "...")]` and a `//!` line.

Never: `src/**/tests.rs`, a `tests/` directory under `src/`, `#[cfg(test)] mod x;` pointing at a file, a second test
module in a file, a loose `tests/foo.rs`. If a test can only be written by making a private item `pub`, keep it in
place 1.

## Tiers and suites

- **Tier 1** runs everywhere, CI included: no `#[ignore]`, data built in code (synthetic stores, synthetic native saves
  through `openosaka_content::native_save::encode_native_save`), no imported content, no original game.
- **Tier 2** reads an outside directory from an environment variable and carries one `#[ignore = "needs ..."]` naming
  every variable it reads, e.g. `#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]`. In `tests/it/` it lives in:
  - `content/`: imported content (`OPENOSAKA_CONTENT`), optionally a GPU adapter;
  - `original/`: the original game (`OPENOSAKA_ORIGINAL`), the importer and the app's import tests only;
  - `gpu/`: a GPU adapter without content;
  - `fidelity/`: any comparison with the original's captured behavior; the only place that reads `OPENOSAKA_RUNTIME` or
    `OPENOSAKA_REVERSE`. An inline `mod tests` never reads them.
- A missing variable or path fails with a message naming it. Never skip silently, never fall back to a repository path,
  never hardcode `original/`, `reverse/` or another local-only tree.
- Scratch directories live under the system temp directory. Make them, and read the four variables, only through
  `openosaka-testkit` (`Scratch::new(name)`, `content()`, `original()`, `runtime()`, `reverse()`); a test that spawns a
  child of its own binary takes `Scratch::exclusive`. Never copy these helpers.

## Style

One `check` function per behavior, one row per case. Near-duplicate tests (same body, different literal) are one table:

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

- The assertion message names the case, so one failing row says which.
- Assert what a player, modder or save would notice, not the bits of an intermediate value.
- No fixed `std::thread::sleep` in tier 1: drive time through the API, or poll the observed condition every 10 ms with a
  10 s deadline. A tier-1 test that takes over two seconds is shrunk to the smallest input that reaches the asserted state
  (tick counts, loop bounds, image sizes).
- Build the smallest synthetic world that shows the behavior; `crates/openosaka-sim/tests/it/synthetic_world.rs` is the
  model (content assembled in code, no files). Never derive an expectation from a captured future state of the same code.

## Driving the game

Integration tests drive the game through the `openosaka-runtime` Session:

```rust
Session::with(&content, &config, |session| {
    session.command(Command::Click { x, y }).expect("click is accepted");
    session.step(60)?; // 60 ticks of the game clock; none while paused
    let state = session.state(); // typed `WorldState`: assert on what the player sees
    let events = session.drain_events(); // what happened since the last drain
    Ok((state, events))
})
```

A missing capability is a new `Command` variant, not a test-only back door. Capture, replay, compare and bench go
through `openosaka debug`, never an ad-hoc script.

## Running

Tests build with the optimised `test` profile of `Cargo.toml`; never pass `--release` (it would link every test binary
with fat LTO). Profiles are in `.config/nextest.toml`:

```sh
cargo nextest run --workspace --offline                                      # tier 1
cargo nextest run -p <crate> --offline [<filter>]
cargo nextest run --workspace --offline --profile tier2 --run-ignored all    # tier 2 (variables set), without fidelity
cargo nextest run --workspace --offline --profile fidelity --run-ignored all # comparisons with the original
```

## Tools

- proptest (an `openosaka-import` dev-dependency, approved for that crate only) generates hostile inputs for the mod
  format readers: `crates/openosaka-import/tests/it/hostile.rs` holds the generators and the fixed-seed runner `check`;
  each reader's test builds a valid file, damages it and asserts "refused or valid, never a panic, never past the
  ceiling". A failure prints the shrunk damage: turn it into a hand-written regression case. `PROPTEST_CASES=100000`
  runs a longer local soak. Do not use it elsewhere without maintainer approval.
- cargo-mutants runs locally on `openosaka-sim` to find untested behavior; it is not a CI gate.
