---
name: openosaka-deps
description: Use when adding, removing or upgrading a dependency.
---

# Dependencies in OpenOsaka

Every dependency is code we ship, audit and upgrade without having written it. The set stays minimal and current.

## Deciding

1. Could about 300 lines of our own, testable code do the job? Then write it. A vector helper, a small parser, an
   atomic file replace, a CRC or a hex dump is own code.
2. The accepted categories are the ones own code cannot reasonably cover: codecs (Opus, KTX2/Basis, zstd, PNG),
   GPU (`wgpu`), windowing (`winit`, Wayland/X11 clients), audio I/O (`cpal`, `rodio`), TOML, the CLI (`clap`) and
   MCP (`rmcp`).
3. A new dependency needs maintainer approval before the commit. Ask with the crate, the job it does, its size
   (`cargo tree -e normal -p <crate>` after adding it on a scratch branch) and the own-code alternative.

## Adding

1. Find the latest stable release on crates.io (no pre-releases).
2. Add it to `[workspace.dependencies]` in the root `Cargo.toml` with the version, `default-features = false` and only
   the named features the code uses, and a comment above it saying why the crate is needed and who uses it.
3. In the member crate, declare it as `name = { workspace = true }` (`optional = true` when a feature pulls it in).
4. Add it to `EXTERNAL` in `crates/openosaka-tidy/tests/it/graph.rs`, only with the maintainer's approval.
5. Check:

   ```sh
   cargo deny check            # advisories, licenses, duplicates, sources (deny.toml)
   cargo tree -d               # no new duplicated versions
   bash .github/scripts/features.sh   # when the dependency is feature-gated
   ```

   A second version of a crate fails `cargo deny` (`multiple-versions = "deny"`). Align the versions first; only when
   a dependency pins the older one, add a `[bans] skip` entry whose reason names that dependency and what removes it.

## Removing

Cargo's `unused_dependencies` and `unused_workspace_dependencies` lints are denied, so a dependency that loses its
last use fails the build. Remove it from the member crate, from `[workspace.dependencies]` and from tidy's `EXTERNAL`
in the same commit.

## Upgrading

- Compatible updates: `cargo update -p <crate>`; Dependabot proposes them and the CI `automerge` job merges them when
  `check` and `features` pass.
- Breaking updates (the first non-zero version component changes): edit the version in `[workspace.dependencies]`,
  `cargo update -p <crate>`, fix every caller, then run the full verification. The automerge job leaves breaking
  Dependabot pull requests for review; take them over this way.
- An exact pin (`=x.y.z`) needs a comment saying why (an API break in patch releases, a duplicated transitive crate);
  remove the pin when the reason goes away.
