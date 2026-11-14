---
name: openosaka-code
description: Use when writing or refactoring Rust in this workspace.
---

# Writing Rust in OpenOsaka

The hard rules live in `AGENTS.md` and are enforced by Clippy, rustc and `crates/openosaka-tidy`. This skill is the
patterns that make code pass them and stay maintainable.

## Module layout

- A module with children is `foo.rs` plus a `foo/` directory. `mod.rs` is denied (`clippy::mod_module_files`).
- One concept per module. A file that passes 1000 lines mixes concerns: split it by concept, not by moving arbitrary
  halves. `openosaka-tidy`'s `LARGE` table ratchets the existing big files; lower an entry when its file shrinks.
- Deep modules: a small public interface over a large implementation. Add a seam (trait, generic) only where behavior
  actually varies today.
- Private by default. `pub(crate)` for crate-internal items; `pub` only for the crate's real interface
  (`unreachable_pub` is denied).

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

## Constants

A nontrivial domain value is a named `const` with `///` saying why it exists and where it comes from (a reverse-
engineering note, a measurement, a format spec). `0`, `1`, `2`, identities, data tables and test literals are exempt.

```rust
/// Length of the signature that opens every PNG file (PNG specification, section 5.2).
const PNG_SIGNATURE_LEN: usize = 8;
```

## Idioms to prefer (edition 2024, Rust 1.100)

- let-chains: `if let Some(x) = a && x > 0 { .. }`.
- `let Some(v) = opt else { return Err(..) };` instead of nested `match`.
- `if let` guards on match arms: `Some(k) if let Ok(n) = k.parse::<u32>() => ..`.
- `#[expect(lint, reason = "...")]`, never `#[allow]` (`allow_attributes` is denied); the expectation fails when the
  lint stops firing, so stale suppressions disappear.
- `std::sync::LazyLock` / `OnceLock` for lazily built statics; no `lazy_static`/`once_cell`.
- `std::array::from_fn` to build fixed arrays; `std::path::absolute` for absolute paths without touching the disk.
- `impl Trait + use<'a, T>` to state exactly what a returned iterator captures.
- Iterators and slices over index loops when the result reads the same.

## Ownership and allocation

- Borrow first: `&str`, `&[T]`, `&Path` parameters; return borrowed views when the data outlives the call.
- Clone only where ownership is really needed, and say so with the type, not a comment.
- Per-frame paths (simulation step, scene update, render) do not allocate: reuse buffers owned by the long-lived
  struct (`Vec::clear` + `extend`), no `format!` or `collect` per frame.

## Numeric casts

`as` truncates and wraps silently. Use it only where the value range is proven (a `u8` table index, a frame counter
bounded by a constant) and keep the proof obvious from the surrounding code. Otherwise use `From` (lossless) or
`TryFrom` with an error variant.

## Feature gating

Features exist only to remove heavy or platform dependencies (`window`, `audio`, `import`, `mods`, `debug`). Gate at
module or item granularity:

```rust
#[cfg(feature = "audio")]
mod audio;
```

No feature-only trait, no `cfg` sprinkled inside function bodies when an item-level gate works. Write `#[cfg(test)]`
and `#[cfg(feature = "...")]` as two attributes (Clippy's test exemptions do not see `cfg(all(test, ...))`). Every
feature must compile off: `bash .github/scripts/features.sh`.

## Output

Libraries never print to stdout (`clippy::print_stdout`): return values or events, and let the binary print.
Diagnostics go to stderr with `eprintln!`. The `debug mcp` server owns stdout for JSON-RPC, so anything reachable from a
`Session` stays silent on stdout.

## unsafe

Every `unsafe` block has a `// SAFETY:` comment naming the invariant that makes it sound (who owns the pointer, why the
handle outlives the call), not a generic sentence. `unsafe fn` bodies still need explicit `unsafe {}` blocks.
