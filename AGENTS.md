# OpenOsaka — Agent Contract

Native Rust reimplementation of *Ayumu Kasuga's Mail Order Life* (*Tsu-han*, *Virtual Osaka*, *Osaka Simulator*): the same gameplay and premise, subtly modernized and optimized; bit-exactness is not a goal.
Architecture: [ARCHITECTURE.md](ARCHITECTURE.md). Visual identity and menu design: [DESIGN.md](DESIGN.md). Vocabulary: [GLOSSARY.md](GLOSSARY.md). How-to: the skills in `.agents/skills/`.

## Clarify before changing

Ask before implementing when the answer changes what a player sees or hears, the scope, compatibility or a cost the player pays. Ask one round of numbered questions, each with a recommended answer worded so "yes" accepts it, through the harness ask tool when there is one (`ask`, `AskUserQuestion`), else in chat; wait for the answers before editing.

- Decide technical questions yourself, and state the choice and its reason in one sentence. The approvals this file names (original layer, features, dependencies) still apply.
- Look up repository, compiler, test and `--help` facts yourself; never ask the user for them.
- Read-only investigations, requests the user exempts, and an orchestrator's brief that relays the maintainer's answers need no questions.

## What done means

- Fix the cause in the system that owns it. A special case for one pose, item or clip is not a fix. If the real fix is blocked, say what blocks it and ask.
- Fix the class, not the instance: check the sibling items and clips, the window and the wallpaper, both menu themes and every backend the change reaches. Report which ones you checked.
- For taste and wording, change only what the request names. List other ideas at the end.
- Look before you report. A visual fix is done when you have seen frames of the reported situation from the current build, in the situations of [ARCHITECTURE.md](ARCHITECTURE.md#where-visual-defects-hide) it can reach. Say what you could not see or hear.
- Work added to a step or a frame reports CPU, GPU, memory and allocations before and after (`openosaka debug bench`). A regression needs maintainer approval.

## Boundaries

- English for code, identifiers, comments, logs, CLI/help/error text, commit messages and published files; talk to the user in their language.
- Published: `.agents/`, `.cargo/`, `.config/`, `.github/`, `crates/`, `docs/`, `assets/brand/` README images, desktop icons, the shipped splash and the menu's item stickers, `book.toml`, `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `rustfmt.toml`, `.gitattributes`, `.gitignore`, `LICENSE`, `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `ARCHITECTURE.md`, `DESIGN.md`, `GLOSSARY.md`.
- Local-only (may not exist on GitHub): `knowledge/`, `reverse/`, `reference/`, `original/`, `tools/`, `vendor/`, `dist/`, `TODO.md`, `.omp/`, `.superpowers/`, `.runtime/`. Code, tests, builds, CI and published docs never depend on them; CI runs Cargo directly. Notes, specs and reviews go to `knowledge/`.
- `docs/` is the mdBook user documentation only (`docs/play/`, `docs/modding/`, published to GitHub Pages): link pages by their `.md` name and list every new page in `docs/SUMMARY.md`.
- When local reverse-engineering trees exist, `.omp/RULES.md` is normative for reverse-engineering and evidence.
- NEVER execute or modify `$OPENOSAKA_ORIGINAL` or `original/pristine/`. The original game is input only for the importer and its tests; every other crate reads imported content.

## Gameplay and features

- Gameplay has two layers. The **original layer** is what the `original` preset plays with no mods (`game.hidden_content` off, the original's tables, draw order and arithmetic, economy, actions, shop, items, endings): it is frozen, and a change to it needs evidence from the original and an Approval Packet with explicit maintainer approval before implementation; never infer it. The **OpenOsaka layer** is everything on top (hidden content, modern pacing, what mods add): it changes by normal review, its commit says what a player or a save would notice, and it keeps the determinism rule below. Except for an explicitly approved original-layer change, preserve what the `original` preset plays; verify it with the equivalence guard of `skill://openosaka-game-logic` against an immutable baseline. Modernization that preserves behavior needs no gameplay approval.
- Before designing or changing how Osaka looks, moves, reacts, speaks or sounds, read [her character direction](.agents/skills/openosaka-art-direction/character-osaka.md). It guides the OpenOsaka layer and mods, and never justifies a change to the original layer. Ports of the original, refactors and fixes that restore intended behavior do not need it.
- Same seed, same build, same inputs: same result. Table order matters where it defines gameplay; incidental order and bit-exactness do not.
- A Cargo feature exists only to remove a heavy or platform dependency; a new one needs maintainer approval [tidy `FEATURES`]. Optional behavior is runtime configuration (`game.autobuy`, `game.speed`, `game.pacing`). Gate at module/item granularity, respect feature dependencies (`mods` needs `import`), and every feature compiles off (`bash .github/scripts/features.sh`).
- A runtime request for a compiled-out feature prints a `warning:` line (lowercase, stderr) and continues. A subcommand or window run left with nothing to run (`import`, `mod`, `debug`, the reference tool, a window) also exits non-zero.
- MCP (`openosaka debug mcp`) is a thin adapter over the runtime `Session`: no second simulation, no gameplay bypass. A new debug capability is a `Session` `Command` variant first, then a tool.
- The `openosaka-app` command line is one clap derive tree in `crates/openosaka-app/src/cli.rs`; every command is always present and a build without its feature answers with `compiled_out`. Shared arguments are `openosaka_config::cli::{SettingsArgs, PersistenceArgs}`. A setting is a `Key` in `crates/openosaka-config/src/keys/<section>.rs` (one module per section of the settings file), not a new flag.

## Modding API

- Load [openosaka-modding](.agents/skills/openosaka-modding/SKILL.md) to author mods or change the public modding surface.
- Review the skill in the same change as any public mod format, manifest gate, Luau contract or mod command change, even without an API version bump. Follow its [API maintenance checklist](.agents/skills/openosaka-modding/api-maintenance.md) to update the affected topics and verify the public contract.

## Code

Workspace rules; brackets name the enforcing check where applicable. Load `skill://openosaka-code` when designing, writing, reviewing or refactoring Rust.

- No `unwrap()`, `expect()` or `panic!()` outside tests [clippy]; a proven invariant uses `#[expect(clippy::expect_used, reason = "...")]`.
- Suppress a lint only with `#[expect(..., reason = "...")]` [clippy `allow_attributes`].
- Prefer safe Rust. Every `unsafe` block has a `// SAFETY:` comment establishing its invariants [clippy]; unsafe functions document caller obligations in `# Safety`.
- Libraries never print to stdout; binaries own stdout, diagnostics go to stderr [clippy `print_stdout`].
- Private by default; `pub` only for the crate's interface [rustc `unreachable_pub`].
- `openosaka-tidy` and Clippy enforce the module layout: `foo.rs` plus `foo/`, 1000 lines a file, three levels deep. Split by concept: a module name says what it owns, never `helpers`, `misc` or `part2`.
- No glob imports except `use super::*;` in `mod tests` [clippy `wildcard_imports`].
- No platform, GPU or windowing types in `openosaka-core`, `-content`, `-sim`, `-scene` [tidy `INTERNAL` graph]. `wgpu` is the shared renderer: Vulkan first, GL/GLES fallback, WGSL shaders, backend-specific logic at the backend boundary.
- Deep modules with small interfaces and explicit ownership. Prefer concrete types; introduce abstractions only for demonstrated variation, a meaningful shared contract, a boundary or a measured need. Validate external data at the boundary and keep authoritative state in one place. Borrow where natural, own where necessary.
- A nontrivial domain constant is a named `const` whose `///` says why it exists and cites its evidence; `0`, `1`, `2`, identities, data tables and test literals are exempt.
- Library errors are typed enums with hand-written `Display` and `Error`; no `String` errors, no new error crates (`openosaka-tidy` checks the `pub` signatures).
- Write `#[cfg(test)]` and `#[cfg(feature = "...")]` as two attributes; Clippy's test exemptions (`clippy.toml`) do not see `cfg(all(test, ...))`. Integration test crates carry one crate-level `#![expect(..., reason = "...")]` for their helpers and a `//!` line. Clippy pedantic stays off.
- Simulation steps, scene updates and rendering reuse resources and buffers without steady-state allocations. Justify complex optimizations with representative measurements. Window and wallpaper reuse the same simulation and renderer. The wallpaper's update cadence is independent of presentation: it sleeps instead of polling, presents only when useful, throttles when hidden or idle, and reuses GPU resources.
- A crate's developer tooling (audits, reference replay) lives in its `src/debug.rs` and `src/debug/`, not spread over the modules it reads.
- Game logic transcribed from the original reads like the game. A state with named values is an `enum`, and absence is `Option`; preserve raw representations at format boundaries where required. A field is named by the role our code demonstrates, and its `///` ends with `Source: <where in the original>`; with no demonstrated role it keeps the source name and says `Role unknown. Source: ...`. Resolve static dispatch keys once; keep open-ended mod identifiers extensible. `skill://openosaka-game-logic`.

API design, algorithms, ownership, performance, numerics (`f32` literals, `openosaka-core::math`) and Rust idioms: `skill://openosaka-code`.

## Writing

Load `skill://openosaka-writing` before writing or editing any text people read: Markdown, comments and rustdoc, CLI help, errors and warnings, dialogs, menu and HUD strings, commit messages.

- A sentence adds a fact the reader lacks, and the fact comes from the code or a run made in the same change; a number, default, version, platform or command you did not check stays out.
- Prose describes the present: no history, no narrating the document, no closing line that repeats the paragraph.
- No em dash, curly quote, chatbot phrase, filler word, or emoji or arrow in a heading or list item; rewrite the sentence instead.
- `README.md` changes only in facts (commands, requirements, version, links, page lists). Its opening, the reason the project exists, `AI assistance`, `Credits` and `License` change only when the maintainer asks.

## Dependencies

- Prefer the standard library, existing dependencies or small, maintainable own code. A dependency must justify its total cost against the alternative, including correctness, portability and transitive dependencies. Accepted categories include codecs, GPU, windowing, audio I/O, TOML, CLI, MCP and the Luau VM that runs the rules; use the latest compatible stable release and justify any older choice.
- A new dependency needs maintainer approval [tidy `EXTERNAL`]. Versions live only in `[workspace.dependencies]`; members use `workspace = true` [tidy].

How to evaluate, add or upgrade one: `skill://openosaka-deps`.

## Tests

- Test observable contracts through public interfaces and meaningful internal invariants at the smallest appropriate scope. Use deterministic, self-contained synthetic fixtures and independent expectations; never derive an expectation from a captured future state of the implementation under test. **Tier 1** has no `#[ignore]`, builds its data in code, and always runs, CI included.
- A test lives in exactly one of two places [tidy `tests_live_in_two_places`]: the single trailing `#[cfg(test)] mod tests { use super::*; .. }` of the file that defines the private item it needs, or the crate's `tests/it/` binary (`main.rs` declares the modules, `support.rs` holds the shared helpers) when the `pub` API suffices. Never `src/**/tests.rs`, a `tests/` directory under `src/`, an out-of-line test module, or a loose `tests/*.rs`.
- **Tier 2** reads an outside directory from an environment variable and carries one `#[ignore = "needs ..."]` naming every variable it reads: `imported content (OPENOSAKA_CONTENT)`, `the original game (OPENOSAKA_ORIGINAL)` (importer tests only), `local fixtures (OPENOSAKA_RUNTIME)`, `local fixtures (OPENOSAKA_REVERSE)`; several combine in one text. In `tests/it/` a tier-2 test lives in `content/` (imported content, optionally a GPU), `original/` (the original game), `gpu/` (a GPU only) or `fidelity/` (a comparison with the original's captured behavior: the only place that reads `OPENOSAKA_RUNTIME` or `OPENOSAKA_REVERSE`) [tidy `ignore_reasons_name_their_needs`]. A missing variable or path fails naming it: never skip silently, never fall back to a repository path, never hardcode local-only trees. Only the importer's tests import content. Read those variables and make scratch directories (under the system temp directory) only through `openosaka-testkit` (`content()`, `original()`, `runtime()`, `reverse()`, `Scratch`); never write a local copy.
- Integration tests drive the game through the `openosaka-runtime` `Session` (`Session::with(&content, &config, |session| ..)`, `step`, `state`, `command`, `drain_events`). Nothing reachable from a `Session` or `debug mcp` prints to stdout; the tier-1 MCP test fails on any non-JSON-RPC stdout line.
- Drive, capture, compare, benchmark and audit the game with `openosaka debug` (bare `openosaka debug` prints the recipes), never an ad-hoc script; a missing capability is a new `Session` command, MCP tool or `debug` subcommand.
- Replace incidental frame/save/wait-based pins with meaningful contract tests; delete an old test only after equivalent coverage exists. Exact outputs remain valid when required by an independent format, numerical or fidelity contract. Never weaken a test or re-pin incidental outputs to pass a refactor.
- For table-driven tests, one `check(..)` helper per behavior and one named row per case; combine near-duplicate cases, not unrelated contracts. No fixed `thread::sleep` in tier 1 (drive time through the API, or poll with a deadline); a tier-1 test over two seconds is shrunk.
- A test stays in the repository when it protects something important that later work can plausibly break. Check a finished one-off (a shape, an icon, a color, a constant, a layout) with a temporary test or a captured frame, and delete the check before the commit.

What is worth testing, and what to delete: `skill://openosaka-tests`.

## Commands

```sh
cargo fmt --all
cargo build --workspace --offline                                   # or -p <crate>
cargo clippy --workspace --all-targets --offline -- -D warnings      # or -p <crate> --all-targets
cargo nextest run --workspace --offline                             # tier 1 (profile `default` of .config/nextest.toml)
cargo nextest run -p <crate> --offline [<test-name-filter>]
export OPENOSAKA_CONTENT=/path/to/content OPENOSAKA_ORIGINAL=/path/to/game OPENOSAKA_RUNTIME=/path/to/runtime-fixtures OPENOSAKA_REVERSE=/path/to/reverse-evidence
cargo nextest run --workspace --offline --cargo-profile tier2 --profile tier2 --run-ignored all       # tier 2 without fidelity; one crate: -p <crate> [<filter>]
cargo nextest run --workspace --offline --cargo-profile tier2 --profile fidelity --run-ignored all    # comparisons with the original's captured behavior
```

Tier 1 builds with the `test` profile of `Cargo.toml` and tier 2 and fidelity with its `tier2` profile (`--cargo-profile tier2`), never `--release`: the same command locally and in CI. `test` leaves the workspace crates unoptimised, because rebuilding their test binaries costs far more than running the tests; `tier2` optimises them, because its tests work on whole imported content. CI sets `CARGO_BUILD_WARNINGS=deny`; Linux runs tier 1 on pull requests and pushes to main, Windows on relevant pushes to main, releases and manual dispatch. The hosted runners have no GPU, so GPU tier-1 tests use lavapipe (Vulkan) and WARP (Direct3D 12). `bash .github/scripts/features.sh` runs the feature-off checks locally.

## Work and delivery

- Each re-architecture phase runs on its own local branch from `main`, named after what it does (`rearch/<topic>`, never a number), with its plan in `knowledge/rearchitecture/`. How to run one: `skill://openosaka-phase`.
- Small, ordered commits, one logical change each. Every commit passes Clippy and the tests of the crates it changes; `cargo fmt`, workspace Clippy and all of tier 1 run once, on the last commit of the series. Do not commit a step as verified when a mandatory check fails or is blocked; report the blocker and obtain maintainer approval for any deviation. Subjects follow Conventional Commits (`type(scope): description`, scope = crate without `openosaka-`, or `docs`; `!` for breaking); the body says why and how it was verified.
- Saves and settings files written by any release keep loading: a change to either format still reads the earlier form. The mod API may break: raise `MOD_API`, so an older mod is refused with the version it needs, and update the mod guide instead of adding a shim.
- Commit messages and committed files are published: never name the maintainer's machine (hardware models, device or output names, compositor, user names, absolute or local script paths). Say "a discrete GPU", "the default output device", "two outputs"; numbers are fine.
- Local commits are allowed. NEVER push, publish, release, deploy or open external requests without explicit authorization. Dependabot uses `build(deps)`, `build(toolchain)` and `ci(deps)`.
- Make the smallest complete change and preserve unrelated user changes. Before concluding, check affected callers, tests and docs, and report changed paths, evidence, limitations and a commit message.
