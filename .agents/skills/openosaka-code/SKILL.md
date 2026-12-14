---
name: openosaka-code
description: Use when designing, writing, reviewing or refactoring Rust in this workspace, including APIs, algorithms, ownership, performance and safety.
---

# Writing Rust in OpenOsaka

Write direct, predictable code with explicit semantics and low maintenance cost. The goal is not the fewest lines, the most Rust features or the most general architecture: it is the smallest design that fully solves the actual problem.

`AGENTS.md`, rustc, Clippy and `crates/openosaka-tidy` define the hard rules. This skill describes how to make good engineering decisions within them. Original behavior: `skill://openosaka-game-logic`. Tests: `skill://openosaka-tests`. Dependencies: `skill://openosaka-deps`.

## Design from the problem

- Start from the observable contract, inputs, outputs, failure modes, invariants and expected workload. Understand the existing code and callers before changing the design.
- Prefer a concrete implementation with a clear data flow. Introduce a trait, generic, callback, macro or new crate only when it solves a demonstrated problem: real variation, a meaningful reusable contract, a platform boundary or a measured cost.
- Hide complexity behind a narrow interface. A module can contain a sophisticated algorithm without requiring callers to understand its machinery. Do not replace complexity with layers of forwarding functions, services, managers or one-implementation traits.
- Separate configuration/preparation from repeated execution; parsing from validated representation; computation from I/O; policy from mechanism when they change independently. Keep related data and operations together. Do not force every function into a prescribed architecture.
- Choose data structures by their operations, cardinality, order guarantees, ownership and locality. A slice, array or `Vec` is often better than a map. A linear scan over a small table can be preferable to indexing it. Avoid duplicated authoritative state; derived caches need explicit invalidation.
- Prefer the straightforward correct algorithm. More advanced strategies are welcome when they improve a real workload or establish stronger bounds. Explain the cost and the invariant that make them appropriate.
- Reuse existing concepts, not merely similar syntax. A little repetition is cheaper than coupling two operations that have different semantics or evolution. Do not build a framework around a single feature.

## Interfaces and types

Design from the caller's perspective. Common operations should be easy; unusual control should be available only when needed.

- Private by default; `pub(crate)` for crate-internal use; `pub` only for a real crate interface (`unreachable_pub` is denied). Do not expose internals for hypothetical extensibility or testing convenience.
- Use domain enums for closed alternatives and `Option` for absence. Use newtypes for units, validated values and distinct identifiers when interchange would be a real bug. Keep their fields private when construction must enforce an invariant. Avoid wrapping every scalar.
- Validate external data once at the boundary. Keep raw and validated representations distinct when it prevents repeated validation or invalid states. Do not silently normalize values if that changes format or gameplay semantics.
- Prefer conventional Rust APIs: borrowed views, `From` for infallible lossless conversion, `TryFrom` for fallible conversion, `AsRef` when caller flexibility actually helps. Derive or implement `Debug` and other standard traits when their semantics make sense, not mechanically.
- Prefer small functions with concrete arguments and return types. Use builders for genuinely multi-option construction, with useful defaults and validation at `build`, not for a two-argument constructor. Offer a reusable prepared object or caller-owned scratch space when repeated calls would otherwise redo work.
- Use static dispatch for simple generic code and dynamic dispatch when heterogeneous runtime behavior or code-size trade-offs justify it. Avoid generic parameters spreading through unrelated callers. Do not design public extension points just because an internal implementation has alternatives.
- Document order, ownership, mutation, invalidation, complexity and allocation behavior when callers depend on them. Do not promise properties accidentally.

## Layout and names

- A module with children is `foo.rs` plus `foo/`; `mod.rs` is denied (`clippy::mod_module_files`). Split by responsibility: `physics/solver.rs`, `overlay/shop.rs`, not `helpers`, `misc`, `part2` or `util2`.
- At most three path components under `src/` (`src/a/b/c.rs`). A directory with one file is merged into its parent when both fit. The 1000-line cap applies before the trailing `#[cfg(test)] mod tests`, which has its own 1000-line cap. Find a conceptual boundary rather than splitting mechanically at the limit.
- Hub modules declare children and re-export the interface; child-specific logic belongs with its owner. A crate's audits, replay and developer tooling belong in `src/debug.rs` and `src/debug/`.
- Imports are explicit. The only glob exception is `use super::*;` as the first line of `mod tests`.
- Use domain vocabulary and names that reflect demonstrated behavior. Types are nouns, functions verbs or predicates, constants include units when meaningful. Conventional local names (`i`, `x`, `src`, `dst`) are fine in small mathematical or copying routines; unexplained domain abbreviations and decompiler artifacts are not. Unknown original fields retain evidence-based names until understood.

## Control flow and idiomatic Rust

- Prefer visible control flow. Use early returns, `let ... else`, `?`, exhaustive `match` and let-chains when they remove nesting. Use an explicit loop when it makes mutation, ordering, error handling or algorithmic state easier to follow. Use iterator adapters when they express the operation more clearly; neither is intrinsically superior.
- Use the workspace's actual edition and toolchain (the supplied workspace policy specifies edition 2024 / Rust 1.100; verify against the manifests). Prefer stable standard-library facilities over custom equivalents. Use `LazyLock`, `OnceLock`, `array::from_fn`, precise `impl Trait + use<...>` capture or newer stable constructs when they materially clarify code.
- Use `#[expect(lint, reason = "...")]` for necessary exceptions, never `#[allow]`. Do not silence a warning by changing semantics. An unfulfilled expectation must be addressed.
- Avoid combinator pyramids, clever type-level tricks, custom macros and incidental abstractions that obscure a simple algorithm. Macros may remove meaningful repetitive syntax if ordinary functions cannot do it cleanly; keep the expansion understandable.

## Errors and boundaries

A failure should retain enough context to diagnose and recover without reading the implementation.

- One coherent hand-written error enum per crate boundary (or large module). Implement `Display` and `std::error::Error`; preserve wrapped causes in `source()`. Variants carry typed context such as paths, offsets, expected limits and versions. No `String` errors, error crates or `Box<dyn Error>` in public signatures.
- Use `?` for propagation and `map_err` where an operation adds useful context. Use `From` for unambiguous conversions; do not erase the failing operation to save a few lines. Report errors at the owning boundary, not at every level of the call chain.
- Distinguish absent, invalid, unsupported, unavailable and internal invariant violation. Return `Result` for recoverable failures and `Option` for expected absence. Never panic on malformed assets, saves, mod data, configuration or ordinary I/O errors. Use assertions only for genuine internal invariants under workspace lint rules.
- Validate lengths, offsets, counts and allocation limits before indexing or allocating. Use `checked_*` for untrusted arithmetic; use explicit wrapping or saturating operations only where those are the intended semantics. Reject invalid values instead of hiding them with defaults.
- Binaries emit one `error:` line on stderr and a nonzero exit; render causes without duplicating them. Libraries never print to stdout (`clippy::print_stdout`); anything reachable from `Session` stays silent on stdout (MCP owns it).

## Ownership, memory and performance

Performance is a design property and an empirical question, not a collection of syntax tricks.

- Borrow `&str`, `&[T]`, `&Path` and return borrowed views where natural. Own data when its lifetime or mutation warrants ownership. Use `Cow` only for a genuine borrowed/owned split. Avoid clones made solely to appease the borrow checker; restructure ownership when that clarifies the model. Small, deliberate copies are fine.
- Simulation steps, scene updates and rendering are allocation-free steady-state paths. Build or reserve required capacity during preparation; reuse owner-held buffers (`clear`, `extend`, `clone_from` where appropriate). `clear` does not guarantee allocation-free growth: establish capacity bounds. Avoid per-frame formatting, collecting, rebuilding tables or creating GPU resources. Make growth or exceptional resource transitions explicit and outside the steady-state path where possible.
- Prefer compact contiguous representations and predictable traversal in hot data. Consider structure-of-arrays, batching, indexing, dirty tracking or precomputation only for a concrete access pattern. Retain deterministic iteration where it affects simulation or serialization. Avoid shared mutable state and incidental synchronization in hot paths.
- First establish complexity and resource bounds; then measure representative workloads. Profile CPU, allocations and GPU work separately as relevant. Use `openosaka debug bench` with release builds, fixed inputs and repeat runs. Consider idle cost, frame-time tails, memory, startup and binary size, not only average throughput. A wallpaper must remain inexpensive while doing little.
- Optimize the dominant cost first. Specialize common cases only if their semantics agree with the general path. Keep a straightforward reference implementation where differential testing justifies it. SIMD, unsafe indexing, custom allocators, lock-free structures and compiler hints require a demonstrated need and verification; never add them by default.
- Do not conflate a faster microbenchmark with a faster game. Compare before/after with equivalent configuration and workload, verify results, and account for noise. Do not make unmeasured speed claims.

## Numerics and determinism

- Name nontrivial domain constants and document purpose and provenance with `///`. Identities, obvious small numbers, data tables and test literals are exempt. Share the same semantic constant, not merely the same numerical value; original arithmetic belongs in `openosaka_sim::original`, cross-crate format constants in `openosaka_core`.
- Write `f32` constants as shortest round-tripping decimal literals (verify bits when porting); `from_bits` is reserved for NaN payloads and exact-pattern test fixtures. Preserve the original's width, evaluation order and rounding under `skill://openosaka-game-logic`.
- `openosaka-core::math` uses portable scalar Rust: `1.0 / x`, `1.0 / x.sqrt()`, not `RCPSS`/`RSQRTSS`, whose results differ by CPU. Do not introduce FMA, fast math, reassociation or platform-dependent approximations into fidelity-sensitive code without approval and evidence.
- `as` is appropriate only when the conversion's range and semantics are evident; use `From` or checked `TryFrom` otherwise. Choose integer width from the domain or format, not from habit; `usize` is for indexing and memory sizes, not portable file layouts.

## Documentation

- Every public item has `///` (`missing_docs` is denied). Explain what the caller needs: purpose, units, defaults, ordering, preconditions, postconditions, errors and important resource costs. Use `# Errors`, `# Panics`, `# Safety` and practical examples where applicable. Keep a trivial accessor's docs short.
- Use module docs for invariants and algorithms that span functions. Explain why a surprising strategy is correct, what alternative would fail, or which boundary is important. Do not paraphrase each line. A complex algorithm deserves enough explanation to maintain it safely.
- Evidence from the original is one trailing `Source:` sentence in the item's docs; detailed evidence belongs in the relevant knowledge record. No raw decompiler dumps in implementation comments. Preserve meaningful design rationale but delete obsolete migration narration and stale benchmark numbers; version control and knowledge records hold history.

## Features, platforms and unsafe

- Features exist only to remove heavy or platform dependencies (`window`, `audio`, `import`, `mods`, `debug`). Keep them additive and gate at module/item granularity where possible. Separate `#[cfg(test)]` and feature attributes. Verify feature-off and supported combinations with `bash .github/scripts/features.sh`.
- Isolate platform and FFI details at the boundary; use portable representations in the core. Make thread affinity and resource destruction order explicit where relevant. Prefer ordinary synchronization and bounded queues over clever concurrent machinery; workers must have clear cancellation and shutdown ownership.
- Prefer safe Rust. A necessary unsafe operation has the smallest practical scope, a `// SAFETY:` explanation covering the actual invariants (validity, lifetime, aliasing, alignment, bounds, synchronization as applicable), and a safe interface that upholds them for every caller. Document unsafe function obligations in `# Safety`. No unsafe merely to remove a lint or a bounds check. Exercise supported pure-Rust unsafe paths with Miri when appropriate; it is additional evidence, not proof of soundness.

## Review before finishing

Can a reader follow the data and the failure paths? Are the invariants enforced at the right boundary? Does the API expose only what callers need? Are allocations and ordering predictable where they matter? Did tests establish behavior rather than implementation shape? Verify with the workspace checks; report any checks you could not run. Do not expand a focused change merely to apply every guideline in this skill.
