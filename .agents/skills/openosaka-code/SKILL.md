---
name: openosaka-code
description: Use when writing or refactoring Rust in this workspace.
---

# Writing Rust in OpenOsaka

The hard rules live in `AGENTS.md` and are enforced by Clippy, rustc and `crates/openosaka-tidy`. This skill is the
patterns that make code pass them and stay readable. Game logic transcribed from the original: `skill://openosaka-game-logic`.
Tests: `skill://openosaka-tests`.

## Layout

- A module with children is `foo.rs` plus a `foo/` directory. `mod.rs` is denied (`clippy::mod_module_files`).
- Split by concept. A module name says what it owns: `physics/solver.rs`, `overlay/shop.rs`. Never `helpers`, `misc`,
  `util2` or a name that only records that a file grew (`part2`, `more`). A file past 1000 lines mixes concerns: find the
  concept boundary, do not cut a file in half.
- At most three path components under `src/` (`src/a/b/c.rs`). A fourth level means the grouping is wrong one level up.
- A directory holding one file is merged into its parent when the two fit under 1000 lines.
- The cap counts the lines before the trailing `#[cfg(test)] mod tests`; the test module has its own 1000.
- Deep modules: a small public interface over a large implementation. Add a seam (trait, generic) only where behavior
  actually varies today.
- Private by default. `pub(crate)` for crate-internal items; `pub` only for the crate's interface
  (`unreachable_pub` is denied).
- A crate's developer tooling (audits, reference replay) lives under `src/debug.rs` and `src/debug/`.
- Imports are explicit: no `use x::*`. The one exception is `use super::*;` as the first line of `mod tests`.
- A hub file (`scene.rs`, `world.rs`) declares modules and re-exports the crate's interface; it holds no logic that
  belongs to one child.

## Naming

- A name says what the thing is for the game or the reader, not where the decompiler found it. `hunger`, not `f54`;
  `ShopStage::Paying`, not `state == 1`.
- Types are nouns, functions are verbs or predicates (`is_`, `has_`), constants say the unit (`DAY_SECONDS`).
- No abbreviations a new reader cannot expand. `pose`, `clip`, `cloth` stay; `ofs`, `tmp2`, `v0c` go.

## Errors

One error enum per crate boundary (or per large module), hand-written `Display` and `Error`, variants with typed data,
`source()` for wrapped causes. No `String` errors, no `Box<dyn Error>` in `pub` signatures, no error crates.

```rust
/// Why a save could not be read.
#[derive(Debug)]
pub enum SaveError {
    /// The file could not be opened or read.
    Io { path: PathBuf, source: std::io::Error },
    /// The header names a format version this build does not know.
    Version { found: u32 },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, .. } => write!(f, "cannot read {}", path.display()),
            Self::Version { found } => write!(f, "unknown save version {found}"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Version { .. } => None,
        }
    }
}
```

Binaries turn errors into one `error:` line on stderr and a non-zero exit.

## Constants and numerics

A nontrivial domain value is a named `const` with `///` saying why it exists and where it comes from. `0`, `1`, `2`,
identities, data tables and test literals are exempt.

```rust
/// Length of the signature that opens every PNG file (PNG specification, section 5.2).
const PNG_SIGNATURE_LEN: usize = 8;
```

- `f32` constants are decimal literals: `0.2`, not `f32::from_bits(0x3e4c_cccd)`. Take the shortest decimal that
  round-trips (`format!("{}", f32::from_bits(bits))`); Rust parses it to the same bits. `from_bits` stays only for NaN
  payloads and for test fixtures that must build one exact pattern.
- A value used by two modules is defined once and imported: the original's arithmetic (random generator, money,
  animation scales) in `openosaka_sim::original`, a file-format constant used by two crates in `openosaka_core`.
- `openosaka-core::math` is portable scalar Rust. A reciprocal or a reciprocal square root is `1.0 / x` or `1.0 / x.sqrt()`, never the `RCPSS`/`RSQRTSS` instruction: its bits differ between Intel and AMD.
- `as` truncates and wraps silently. Use it only where the range is proven by the surrounding code (a `u8` table index,
  a frame counter bounded by a constant); otherwise `From`, or `TryFrom` with an error variant.

## Comments

A doc says why; the code says what.

- `///` on every `pub` item (`missing_docs` is denied): purpose, units, what raises or lowers it, never a paraphrase of
  the name.
- Evidence is one trailing sentence of the item's `///`: `/// ... Source: 00411210.` or `Source: actor byte +5d.` It is
  not prose inside a function body and not a block of Ghidra output.
- Delete history: "used to", "no longer", "before the cutover", measurements of past runs, names of removed code.
  `git log` keeps it.
- An inline comment explains a non-obvious reason (an order that matters, a value that looks wrong and is right). It does
  not narrate the next line.

## Idioms to prefer (edition 2024, Rust 1.100)

- let-chains: `if let Some(x) = a && x > 0 { .. }`; `let Some(v) = opt else { return Err(..) };`.
- `if let` guards on match arms: `Some(k) if let Ok(n) = k.parse::<u32>() => ..`.
- `#[expect(lint, reason = "...")]`, never `#[allow]`; the expectation fails when the lint stops firing.
- `std::sync::LazyLock` / `OnceLock` for lazily built statics; `std::array::from_fn` for fixed arrays.
- `impl Trait + use<'a, T>` to state exactly what a returned iterator captures.
- Iterators and slices over index loops when the result reads the same.

## Ownership and allocation

- Borrow first: `&str`, `&[T]`, `&Path` parameters; return borrowed views when the data outlives the call.
- Clone only where ownership is really needed, and say so with the type, not a comment.
- Per-frame paths (simulation step, scene update, render) do not allocate: reuse buffers owned by the long-lived
  struct (`Vec::clear` + `extend`), no `format!` or `collect` per frame.

## Feature gating

Features exist only to remove heavy or platform dependencies (`window`, `audio`, `import`, `mods`, `debug`). Gate at
module or item granularity (`#[cfg(feature = "audio")] mod audio;`), never `cfg` inside function bodies when an item-level
gate works. Write `#[cfg(test)]` and `#[cfg(feature = "...")]` as two attributes. Every feature must compile off:
`bash .github/scripts/features.sh`.

## Output and unsafe

Libraries never print to stdout (`clippy::print_stdout`); diagnostics go to stderr. Anything reachable from a `Session`
stays silent on stdout (the MCP server owns it). Every `unsafe` block has a `// SAFETY:` comment naming the invariant
(who owns the pointer, why the handle outlives the call), not a generic sentence.
