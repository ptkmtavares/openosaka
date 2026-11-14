# OpenOsaka — Agent Contract

Native Rust reimplementation of *Ayumu Kasuga's Mail Order Life* (also known as Tsu-han, Virtual Osaka or Osaka Simulator).
The goal is the same gameplay and premise, subtly modernized and optimized.
Bit-exactness with the original is not a goal.

Read [ARCHITECTURE.md](ARCHITECTURE.md) for system design and boundaries; use [GLOSSARY.md](GLOSSARY.md) for project vocabulary.

## Clarify before changing

1. Before implementing a user-requested change, ask numbered questions to understand what the user really wants.
2. Include a recommended answer for every question, worded so “yes” accepts it.
3. Ask independent questions in one round and wait for the answers before editing.
4. Use the harness ask/question tool when available (for example, `ask` or `AskUserQuestion`); otherwise ask in chat.
5. Look up facts discoverable from the repository, compiler, tests, or command help. Never ask the user to find repository facts.
6. Read-only investigations and requests the user explicitly exempts do not require clarification.
7. A brief from an orchestrating agent that already relays the maintainer's answers counts as clarified.

## Language and repository boundary

- Use English for code, identifiers, comments, logs, CLI/help/error text, commit messages, and published files. Talk to the user in the language they use.
- Published: `.agents/`, `.cargo/`, `.github/`, `crates/`, `docs/` (the user documentation), `assets/brand/` README images, `book.toml`, `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `rustfmt.toml`, `.gitattributes`, `.gitignore`, `README.md`, `AGENTS.md`, `ARCHITECTURE.md`, `GLOSSARY.md`.
- Local-only: `knowledge/`, `reverse/`, `reference/`, `original/`, `tools/`, `vendor/`, `dist/`, `TODO.md`, `.omp/`, `.superpowers/`, `.runtime/`. These trees may not exist on GitHub.
- `docs/` holds only the user documentation: an mdBook source (`book.toml`, `docs/SUMMARY.md`) published to GitHub Pages, with the parts `docs/play/` and `docs/modding/`. Link pages with their `.md` file name and list every new page in `SUMMARY.md`. Notes, specs and reviews go to local `knowledge/`.
- Code, tests, builds, and published docs MUST NOT depend on local-only trees. CI runs Cargo directly, not scripts under `tools/`.
- When local reverse-engineering trees exist, `.omp/RULES.md` is normative for reverse-engineering and evidence rules; follow it. GitHub contributors do not need that local file.
- NEVER execute or modify `$OPENOSAKA_ORIGINAL` or `original/pristine/`. The original game is input only for the importer and its tests; other crates use imported content.

## Product and feature rules

- Preserve the same gameplay and premise, including economy, actions, shop, items, and endings. A gameplay behavior change requires explicit maintainer approval before implementation; never infer approval.
- Modernization or optimization that preserves gameplay needs no approval. Bit-exactness, pure-move-only file splits, and incidental table-order parity are not goals. Preserve same-seed determinism within one build; table order matters where it defines gameplay.
- Optional modules are default-on Cargo features. Gate feature-only modules, imports, types, and entry points at module/item granularity with `cfg(feature = "...")`; every feature MUST compile off. Reuse existing paths, add no feature-only trait, and verify enabled and disabled builds.
- Respect feature dependencies, including `mods` requiring `import`. `modern` groups modern physics and visuals; `game.autobuy`, `game.speed`, and `game.pacing` remain runtime configuration. Do not assume an unfinished feature table.
- A runtime request for a compiled-out feature prints a `warning:` line (lowercase prefix, on stderr) and continues normally, not a startup error. A subcommand or window run that then has nothing left to run (`import`, `mod`, `report`, `debug`, the reference tool, a window) also exits non-zero. `debug` includes `report`.
- MCP is a debug interface over the runtime Session (`openosaka debug mcp`); it MUST NOT create a second simulation or bypass gameplay approval. It is a thin adapter: new debug capabilities are `Command` variants of the Session first, then a tool.
- The `openosaka-app` command line is one clap derive tree in `crates/openosaka-app/src/cli.rs` (every command is always present; a build without its feature answers with `compiled_out`); the arguments shared by the frontends (`--config`, `--content`, `--set KEY=VALUE`, the profile options) are `openosaka_config::cli::{SettingsArgs, PersistenceArgs}`. Add a command or an option there, not a hand-written parser; a setting is a `Key` of the registry in `openosaka-config/src/keys.rs`, not a new flag.

## Architecture and Rust conventions

- Keep platform, GPU, and windowing code out of `openosaka-core`, `openosaka-sim`, `openosaka-scene`, and `openosaka-content`. Simulation and scene state MUST NOT depend on renderer, GPU, window, or platform types.
- Use `wgpu` as the shared renderer, Vulkan as the preferred backend, and GL/GLES as compatibility fallback. Prefer WGSL; keep backend-specific logic at the backend boundary.
- Window and wallpaper frontends reuse the same simulation and renderer. Keep wallpaper update cadence independent of presentation; avoid busy loops, sleep instead of polling, present only when useful, throttle when hidden/idle where supported, and reuse GPU resources.
- Prefer small public interfaces and deep modules. Add a seam only where behavior actually varies; do not add speculative traits or abstractions.
- Do not add dependencies without maintainer approval. Prefer borrowing to cloning when ownership permits. Library errors are typed enums implementing `std::error::Error` and `Display`; no new error crates without maintainer approval.
- Avoid magic values. Give nontrivial domain constants a named `const` and `///` documentation explaining why the value exists and citing its source/evidence. Exempt `0`, `1`, `2`, identities, data tables, and test literals.
- Outside tests, do not use `unwrap()`, `expect()`, or `panic!()` except a proven invariant may use `#[expect(clippy::expect_used, reason = "...")]` with a precise reason. Prefer reasoned `#[expect]` over `#[allow]`.
- Keep code and user-facing diagnostics in English. Preserve unrelated user changes and make the smallest complete change.

## Workspace lints and commands

Workspace `[workspace.lints]` deny Clippy `unwrap_used`, `expect_used`, `panic`, and `allow_attributes_without_reason`, and rustc `missing_docs`, in every crate. `clippy.toml` exempts `#[test]` functions and `#[cfg(test)]` code; write `#[cfg(test)]` and `#[cfg(feature = "...")]` as two attributes, because Clippy does not see `cfg(all(test, ...))`. Integration test crates (`tests/`) carry one crate-level `#![expect(..., reason = "...")]` for the helpers' `unwrap`/`expect`/`panic` and a `//!` line. Do not enable Clippy pedantic. Invariant exceptions use reasoned `#[expect]`.

```sh
cargo fmt --all
cargo build --workspace --offline
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --release --offline
```

Run `cargo fmt --all` before committing.

Focused commands (tests run in release: the simulation is too slow in debug):

```sh
cargo build -p <crate> --offline
cargo clippy -p <crate> --all-targets --offline -- -D warnings
cargo test -p <crate> --release --offline
cargo test -p <crate> --release --offline --test <target>
cargo test -p <crate> --release --offline <test-name-filter>
```

`cargo test --workspace --release --offline` runs tier 1 only. Tier 2 runs locally with the imported content, the original game and the local fixture trees; each variable is a directory:

```sh
OPENOSAKA_CONTENT=/path/to/content OPENOSAKA_ORIGINAL=/path/to/game OPENOSAKA_RUNTIME=/path/to/runtime-fixtures OPENOSAKA_REVERSE=/path/to/reverse-evidence \
  cargo test --workspace --release --offline -- --include-ignored
OPENOSAKA_CONTENT=/path/to/content cargo test -p <crate> --release --offline --test <target> -- --include-ignored <test-name-filter>
```

CI (`.github/workflows/`) runs the same tier-1 commands in debug with `CARGO_BUILD_WARNINGS=deny`; `bash .github/scripts/features.sh` runs its feature-off checks locally.

## Testing contract

- Test behavior through public interfaces. Prefer deterministic, self-contained synthetic fixtures; never derive expectations from captured future state.
- **Tier 1:** synthetic-fixture tests always run, including CI; they do not require imported content or private original inputs.
- **Tier 2:** tests that need something outside the repository read it from an environment variable and carry one `#[ignore = "needs ..."]` that names every variable the test reads: `imported content (OPENOSAKA_CONTENT)`, `the original game (OPENOSAKA_ORIGINAL)` (the importer's tests, `tsu_han.exe`, `tsu_han.dat`), `local fixtures (OPENOSAKA_RUNTIME)` (captured runtime fixtures) and `local fixtures (OPENOSAKA_REVERSE)` (reverse-engineering evidence). Several needs combine in one text, e.g. `#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]`. Tier 2 runs locally with `--include-ignored`. A missing variable or path fails the test with a message naming it; never silently skip or pass, never fall back to a path inside the repository, and never hardcode `original/`, `reverse/` or other local-only trees. Only the importer's own tests import content. Scratch directories live under the system temp directory.
- Use the `openosaka-runtime` Session driver for integration tests and the MCP adapter. The world borrows the loaded content, so a session is scoped: `Session::with(&content, &SessionConfig, |session| { .. })`, then `step(n)`, typed `state()`, `command(..)` and `drain_events()` (`openosaka_runtime::session`). Assert same-seed determinism within a build and gameplay invariants. Its tests live in `crates/openosaka-runtime/tests/it/session.rs` (player commands) and `session_debug.rs` (debug commands). The MCP server (`openosaka debug mcp`, `crates/openosaka-app/src/debug/`, tests in `crates/openosaka-app/tests/mcp.rs`) keeps stdout to JSON-RPC: nothing reachable from a `Session` or from the `debug mcp` subcommand may print to stdout (a session is `quiet`; diagnostics go to `eprintln!`), and the tier-1 MCP test fails on any stdout line that is not JSON-RPC.
- Do not write ad-hoc scripts to drive, capture, compare, benchmark or audit the game (no JSON-RPC clients of `openosaka debug mcp`, no source patching for ablations): use `openosaka debug` (`replay`, `capture`, `trace`, `compare`, `bench`, `audit`, `run SCENARIO`, `mcp`; bare `openosaka debug` prints the recipes). A capability that is missing is a new `Session` command and MCP tool, or a `debug` subcommand, not a script.
- Migrate frame/save/wait-based tests to equivalent behavior tests through the driver. Delete an old test only after an equivalent behavior test exists. Do not re-pin incidental frame/save outputs as a gate.

## Commits and delivery

- Make small, ordered commits, one logical change per commit. Use an English commit message that says why/what changed and how it was verified.
- The subject follows [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): description`, with an optional scope (usually the crate name without the `openosaka-` prefix, or `docs`) and `!` before the colon for a breaking change. Types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`. Dependabot uses the `build(deps)`, `build(toolchain)` and `ci(deps)` prefixes.
- Local commits are allowed. NEVER push, publish, release, deploy, or open external requests without explicit authorization.
- Before concluding, check affected callers, tests, and docs; run relevant verification and report changed paths, evidence, limitations, and an appropriate commit message.
