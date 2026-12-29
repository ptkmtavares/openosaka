---
name: openosaka-deps
description: Use when evaluating, adding, removing or upgrading dependencies, changing Cargo features or introducing new crate boundaries.
---

# Dependencies in OpenOsaka

A dependency is an engineering and maintenance commitment, not just an import. Keep the graph small, auditable and current without replacing mature, difficult functionality with fragile local implementations. The workspace policy and maintainer approval are authoritative.

## Decide before adding

1. State the exact capability needed. Check the standard library, existing workspace crates and approved dependencies first. Do not add a crate just because it offers convenient syntax.
2. Evaluate an own-code alternative. Roughly 300 lines of straightforward, testable code is a useful heuristic for a small vector helper, simple bounded parser, CRC or hex dump, not a universal threshold. Correctness across platforms, hostile input, format evolution, concurrency and crash recovery matters more than line count. Atomic file replacement, for example, must account for platform-specific replacement and durability semantics.
3. Existing accepted categories are codecs (Opus, KTX2/Basis, zstd, PNG), GPU (`wgpu`), windowing (`winit`, Wayland/X11 clients), audio I/O (`cpal`, `rodio`), TOML, CLI (`clap`) and MCP (`rmcp`). Other categories require explicit maintainer approval; do not silently broaden policy. Avoid error crates and convenience micro-crates for behavior the workspace already implements directly.
4. Compare viable choices on correctness and scope, maintenance history, license, security advisories, unsafe/FFI exposure, target support, toolchain compatibility, build scripts, transitive dependencies, enabled features and costs relevant to the actual workload. A small direct dependency can bring a large graph. Popularity, download counts and latest release date alone are not sufficient.
5. Prefer a dependency with a clear contract and focused scope. Use a mature library when the alternative would duplicate tricky algorithms or standards. Avoid depending on a broad framework for one primitive. Do not split local code into crates merely to imitate a library ecosystem; each crate needs a real ownership, reuse, platform or build boundary.
6. Obtain maintainer approval before making the dependency change permanent or committing it. Present crate/version, purpose, own-code alternative, graph impact (`cargo tree -e normal -p <crate>` in an authorized disposable evaluation), license/target concerns and why it is worth maintaining. If not approved, stop that path; do not evade approval through a dev, build, optional or transitive dependency.

## Add with minimal surface

- Check crates.io and upstream release notes for the latest compatible stable release; no prereleases. Use the newest stable release compatible with the workspace and policy, not an incompatible release just because it is newer. Explain any necessary older choice.
- Declare the version in root `[workspace.dependencies]` with `default-features = false` and a comment saying why and who uses it. Enable only required features, shared ones at the workspace declaration and member-specific ones in the member where appropriate. Use `name = { workspace = true }` in members, `optional = true` when gated. Keep feature behavior additive and test minimal configurations separately; feature unification can mask a missing feature declaration.
- Add the approved crate to `EXTERNAL` in `crates/openosaka-tidy/tests/it/graph.rs`. Keep internal edges and `ARCHITECTURE.md` consistent when changing crate boundaries.
- Do not leak dependency-specific types across a crate interface unless interoperability is genuinely part of the contract. Do not add a forwarding wrapper for every dependency: isolate unstable, platform-specific or domain-mismatched details where the boundary has value.

## Verify the resolved graph

```sh
cargo deny check
cargo tree -d
cargo tree -e features
bash .github/scripts/features.sh
```

Run the feature script when a feature or feature gate changes. Use `cargo tree -i <crate>` to identify the source of unexpected versions or features (with target/member selection as needed). Inspect `Cargo.lock` for new packages and unrelated resolution changes; use targeted updates. Run the workspace verification from `skill://openosaka-phase` as applicable and check affected targets. Compare build time, binary size or runtime behavior when those motivated the dependency choice.

`cargo deny` checks advisories, licenses, bans and sources via `deny.toml`; passing it is necessary but not a security audit. Multiple versions are denied. Align compatible versions first; when an upstream dependency pins an older version, a `[bans] skip` entry needs a specific reason, the introducing dependency and a condition for removal. Do not broaden exceptions to get a green build.

## Remove or upgrade

- Remove a dependency's last use, member declaration, now-unused workspace declaration and tidy `EXTERNAL` entry in the same logical change. `unused_dependencies` and `unused_workspace_dependencies` are denied. Do not remove workspace declarations still used by other members.
- Compatible updates: `cargo update -p <crate>`. Dependabot proposes updates; the existing CI `automerge` job merges eligible compatible updates when `check`, `features` and `deny` pass. Inspect release notes for behavioral changes even within a compatible range.
- Breaking updates (first nonzero version component changes): edit `[workspace.dependencies]`, update only the affected package(s), inspect migration notes and callers, then run full verification. The automerge job leaves breaking updates for review. Preserve original-layer equivalence and user-facing contracts; a dependency upgrade is not permission to change them.
- Exact pins (`=x.y.z`) require a comment stating the concrete reason and removal condition. Prefer registry releases to git/path forks; any exceptional source or policy change requires maintainer approval. Do not use pins to conceal an unexplained failure.

## Finish

Report what changed in the resolved graph, features and supported targets, why the alternative was rejected, and checks actually run. Dependency minimization is not an excuse to reinvent difficult or security-sensitive code; dependency convenience is not an excuse to accumulate incidental complexity.
