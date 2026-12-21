---
name: openosaka-game-logic
description: Use when reverse engineering, porting, reviewing or changing simulation, scene or animation logic that mirrors the original game, including determinism and fidelity verification.
---

# Game logic that mirrors the original

OpenOsaka is a native reimplementation, not an emulator of the original's source structure. Preserve its observable semantics while making the implementation intelligible, safe and efficient. The decompiler is evidence, not a design template.

The original layer (what the `original` preset plays) owns the original economy, actions, shop, items, endings, timing, table order and random draw sequence. OpenOsaka additions belong to their own layer. General Rust guidance: `skill://openosaka-code`; tests: `skill://openosaka-tests`.

## Establish the contract before editing

- Trace the existing implementation and original evidence: inputs, state, transitions, side effects, operation order and units. Identify what is observed, what is inferred and what is still unknown. Classify claims about the original as CONFIRMED, LIKELY, HYPOTHESIS or UNKNOWN, with concrete observations and source references in the knowledge record.
- Any change a player or save would notice in the original layer requires evidence from the original and explicit maintainer approval before the edit. This includes draw counts/order, timing, numeric results, event order, table order and persistence. Missing evidence is not permission to guess.
- OpenOsaka-layer changes (hidden content, modern pacing, mod behavior) go through normal review and must not leak into the `original` preset. Keep the common machinery shared when semantics agree; make actual differences explicit at the policy boundary instead of duplicating the whole simulation or scattering preset checks.
- A rename, retype, move, split or optimization that preserves semantics is not a gameplay change. Establish equivalence using the guard below, not by assuming a refactor is harmless. If equivalence fails, investigate and restore the contract or obtain approval for an intentional change.

## Model the game, not the machine code

- Use a domain enum for a finite set of meaningful states; use `Option` for absence rather than a sentinel when it actually represents absence. Keep raw values at the decoding boundary if serialization, unknown variants or original sentinel behavior requires them. Preserve raw round trips where required.

  ```rust
  pub enum ShopStage {
      Offering,
      Paying,
      Paid,
      Expired,
  }
  ```

- Give fields names justified by what writes and reads them. A suggested decompiler or AI name is not evidence. Keep source names for unknown roles and state uncertainty explicitly. End the item's docs with its source:

  ```rust
  /// Hunger rises until eating resets it to zero. Source: actor float +54.
  pub hunger: f32,
  /// Role unknown. Source: virtual +2c.
  pub v2c: bool,
  ```

- Represent actual domain state, transitions and invariants. Newtypes for money, IDs, ticks or bounded values are useful when they prevent mixing semantics; do not wrap every primitive or invent typestate hierarchies for ordinary runtime transitions. Prefer an exhaustive `match` over indirect dispatch when it expresses the real transition table.
- Resolve static keys and validated references during registry/script preparation, not during every update. Keep open-ended mod identifiers extensible; do not force them into closed enums. Preserve case sensitivity, aliases, ordering, duplicate/unknown handling and all branch effects when replacing string dispatch.
- Keep authoritative state in one place. Separate pure calculation from effects where the distinction is real. Explicitly pass simulation time, random state and required context instead of reading ambient wall time or global state. Prefer direct state transitions over new ECS, event bus or generic state-machine infrastructure without a demonstrated need.
- Use stable IDs or indices for tables when their lifetime, invalidation and order are understood. Preserve ordering when replacing arrays, vectors or maps. Do not accidentally make hash iteration, parallel scheduling or async completion order part of gameplay.

## Preserve the execution semantics

The sequence of effects is part of the original algorithm, even when a different algorithm appears mathematically equivalent.

- Keep the number and order of RNG draws, state writes, event emissions, table traversal and condition evaluation. A draw inside a short-circuit expression must remain conditional in the same way. No pre-sampling, reordering or parallelization that changes this sequence.
- Keep original 32-bit arithmetic in 32 bits: the linear congruential `Rng`, `Money` wrapping semantics and binary32 scales. Use explicit wrapping operations only where evidence establishes wrapping; do not replace wrapping with saturation or widen an intermediate that was rounded/truncated in the original.
- Preserve floating-point operation order, grouping, conversions and rounding points. `a + b + c` differs from `a + (b + c)`; `mul_add` differs from separately rounded multiplication and addition. Do not introduce fast math or CPU-specific reciprocal approximations. Portable scalar math follows `skill://openosaka-code`.
- Use decimal `f32` literals that round-trip to the original bits (e.g. `0.2`); check `literal.to_bits()` against the known pattern. Keep NaN payloads and exact-bit fixtures as bits. Define shared original arithmetic/constants once in `openosaka_sim::original`.
- Keep the simulation clock distinct from render, wall and audio clocks. Preserve pause semantics, time units, tick/update boundaries and the ordering of simultaneous effects. Rendering should observe the simulation rather than accidentally advance it.
- Preserve file-format widths, byte order, stable IDs, table ordering and unknown data when the format contract requires it. Never use Rust's in-memory struct layout as an implicit serialization format.
- If extracting phases from a long function, trace every dependency and mutation. A helper must not move a read across a write or cause extra work, draws or rounding. Keep a long but coherent sequence rather than hiding its order in a web of tiny functions.

## Evidence and verification

Use one trailing `Source:` sentence in the item's `///` for a Ghidra address, field offset or capture name. Keep detailed reasoning, alternatives and confidence in the appropriate knowledge record, not decompiler dumps or migration history in the implementation.

Establish a baseline before editing. Use the current release binary and the same imported content, configuration/preset, inputs, seeds, target and build settings for both sides. Keep the baseline immutable. Record the actual command and provenance in the local evidence record.

For a structural change, record and compare release traces/captures and benchmarks via the existing CLI. `openosaka debug guard --record --baseline DIR` on the baseline build and `openosaka debug guard --baseline DIR` on the changed one run the guard below (the `original` preset, seeds 1, 7 and 42, tolerance 0) and report a missing baseline as blocked. The following is the same guard spelled out; run from each build with distinct output directories and pass `--content <dir>` with imported content:

```sh
for seed in 1 7 42; do
  openosaka debug trace --seed $seed --updates 20000 --with physics,events --out trace-$seed.jsonl
  openosaka debug capture --seed $seed --at 600,6000,18000 --out capture-$seed
done
openosaka debug bench --repeat 5 --frame --render --json > bench.json
```

Compare all three seeds, not only the first:

```sh
for seed in 1 7 42; do
  openosaka debug compare "before/trace-$seed.jsonl" "after/trace-$seed.jsonl"
  openosaka debug compare --tolerance 0 "before/capture-$seed" "after/capture-$seed"
done
```

- Ignore only known non-semantic wall-clock fields such as `mean_microseconds` when comparing traces. Do not strip gameplay timing, event order or state. Use the existing debug tooling rather than inventing ad hoc replay or comparison code. Traces and captures must be identical; allocation counts per update/frame must be unchanged and benchmark medians within measured run-to-run noise for a structural-only change.
- The standard guard samples behavior; it is not a mathematical proof. Add targeted tests/traces for touched branches, threshold boundaries, rare actions, RNG-consuming branches, ordering, save/load and long-running state where relevant. For optimized alternatives, differential tests against a simple trusted implementation are useful. Exercise all implementations with the same independent cases.
- Diagnose the first divergence, not merely the final screenshot. Narrow the seed, tick, transition and field until the responsible operation is understood. Do not loosen tolerances, alter fixtures or re-record `before` to make a difference disappear.
- An approved optimization may deliberately reduce resource usage; compare semantic outputs exactly and report the intended performance difference separately. Do not claim equivalence or cross-platform bit identity beyond the exercised cases. If baseline, content or tooling is missing, report the guard as blocked rather than treating it as passed.

## Boundaries

Never execute or modify the original game. Experiments go under `$OPENOSAKA_RUNTIME`. A mod, conjecture or a trace generated solely by the new implementation is never independent evidence about the original. Do not introduce incompatible gameplay under a refactor, performance change or dependency upgrade.
