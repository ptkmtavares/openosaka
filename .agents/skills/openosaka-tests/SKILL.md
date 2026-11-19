---
name: openosaka-tests
description: Use when adding, rewriting or deleting tests.
---

# Tests in OpenOsaka

A test earns its place by catching a bug a player, a modder or a save file would notice. Everything else is a pin that
breaks on harmless refactors and teaches agents to re-pin instead of think.

## Keep

- Gameplay behavior through the public interface: actions, economy, shop, items, endings, as a player drives them.
- Same-seed determinism within one build: two runs with the same seed and inputs reach the same state.
- Format and mod contracts: what a reader accepts and rejects, round trips of the native formats, mod layering rules.
- Persistence safety: a save survives a crash mid-write, an unknown item from a removed mod is kept, a corrupt file
  is reported and never overwritten.
- User-visible CLI contracts: exit codes, the `warning:`/`error:` lines, `compiled_out` behavior, the MCP stdout rule.

## Delete

- Digests, golden frames and frozen outputs of whole subsystems: they fail on every intended change and explain nothing.
- Wording of messages beyond the stable prefix a user or script relies on.
- Wiring (that A calls B), tautologies, tests that restate a constant.
- Tests of private helpers: test the behavior the helper serves through the public interface.
- Timing and allocation budgets: they belong to `openosaka debug bench`, not to the suite.

An old test is deleted only after an equivalent behavior test exists. When a refactor breaks a contract test, fix the
code or update the contract deliberately; when it breaks a pin, delete the pin.

## Tiers

- **Tier 1** runs everywhere, CI included: synthetic fixtures only, no imported content, no original game.
- **Tier 2** reads an outside directory from an environment variable and carries one
  `#[ignore = "needs ..."]` naming every variable it reads, e.g.
  `#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]`.
  A missing variable or path fails with a message naming it. Never skip silently, never fall back to a repository
  path, never hardcode `original/`, `reverse/` or another local-only tree. Only the importer's tests import content.
- Scratch directories live under the system temp directory. Make them, and read the four tier-2 variables, only through
  `openosaka-testkit` (`Scratch::new(name)`, `content()`, `original()`, `runtime()`, `reverse()`), a dev-dependency of
  the crate; a test that spawns a child of its own binary takes `Scratch::exclusive`. Never copy these helpers.

## Fixtures

Build the smallest synthetic world that shows the behavior. `crates/openosaka-sim/tests/it/synthetic_world.rs` is the
model: content assembled in code, no files. Never derive an expectation from a captured future state of the same code.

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

Player commands are tested in `crates/openosaka-runtime/tests/it/session.rs`, debug commands in `session_debug.rs`. A
missing capability is a new `Command` variant, not a test-only back door. Capture, replay, compare and bench go through
`openosaka debug`, never an ad-hoc script.

## Layout and running

- One integration-test binary per crate: `tests/it/main.rs` declares the modules (`mod session;`). A new file in
  `tests/` is a new binary and a new link step; add a module instead.
- Integration test crates carry one crate-level `#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic,
  reason = "...")]` and a `//!` line.
- Run with nextest; its profiles are in `.config/nextest.toml`: `cargo nextest run -p <crate>` is tier 1 (`default`, also
  the Windows job's);
  tier 2 is `--profile tier2 --run-ignored all` with the variables set (the flag has no config key).
- Tests build with the optimised `test` profile of `Cargo.toml`; never pass `--release` (it would link every test
  binary with fat LTO).

## Tools

- proptest (an `openosaka-import` dev-dependency, approved for that crate only) generates hostile inputs for the mod
  format readers: `crates/openosaka-import/tests/it/hostile.rs` holds the generators (a cut, a flipped bit, a length
  that lies, an edited glTF value), the fixed-seed runner `check` and the allocation ceiling; each reader's test builds a
  valid file, damages it and asserts "refused or valid, never a panic, never past the ceiling". A failure prints the
  shrunk damage: turn it into a hand-written regression case. `PROPTEST_CASES=100000` runs a longer local soak. Do not
  use it elsewhere without maintainer approval.
- cargo-mutants runs locally on `openosaka-sim` to find untested behavior; it is not a CI gate.
