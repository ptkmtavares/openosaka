# Contributing to OpenOsaka

OpenOsaka is maintained by one person. Bug reports, fixes and mods are welcome. Before you change how the original game
plays (the economy, actions, the shop, items, endings as the `original` preset runs them), open an issue first: that
layer follows the original game, and a change to it needs evidence and the maintainer's approval before any code is
written. Changes to what OpenOsaka adds on top are reviewed as pull requests.

- [AGENTS.md](AGENTS.md): the rules the code follows, for people and coding agents alike.
- [ARCHITECTURE.md](ARCHITECTURE.md): crate layout and data flow.
- [DESIGN.md](DESIGN.md): the visual identity and the design of the menu.
- [GLOSSARY.md](GLOSSARY.md): the project's terms.

Contributions are accepted under the project's license, the [GNU GPL, version 3 or later](LICENSE), with no separate
agreement to sign: by sending a change you license it under those terms.

## Reporting a bug

Every play session is recorded in a small journal (the inputs, plus a digest of the game state every 600 updates).
Press `F12` in the window at the moment something goes wrong, then run `openosaka report` and attach the zip to the
issue; a crash packages its session by itself. The zip contains your settings, file paths and save progress.
[Troubleshooting](https://ptkmtavares.github.io/openosaka/play/Troubleshooting.html) has the details. A developer
replays the zip with `openosaka debug replay <zip>`.

## Building

- Rust: `rust-toolchain.toml` pins the exact compiler, and `rustup` installs it on the first `cargo` run. Only that release (the latest stable, equal to `rust-version` in `Cargo.toml`) is supported.
- Linux: `g++` or `clang` (builds the Luau VM that runs the rules; for clang set `CC=clang CXX=clang++`), `libasound2-dev`, `pkg-config` (ALSA development files for the audio feature) and `cmake` (builds the bundled libopus).
- Windows: Visual Studio Build Tools with Desktop development with C++ (MSVC and the Windows SDK; it also builds the Luau VM that runs the rules), and `cmake` (builds the bundled libopus).
- A Vulkan, Direct3D 12 (Windows) or OpenGL capable GPU and driver; on Windows without a graphics driver the game falls back to the software renderer WARP.
- Your own copy of the original game, imported once with `openosaka import --game DIR`.

```sh
cargo build --release -p openosaka-app -p openosaka-wallpaper
```

`openosaka --help` lists `play`, `setup`, `import`, `config`, `mod`, `save`, `doctor`, `report`, `completions` and the
developer suite `debug`. `openosaka PATH...` opens paths. `openosaka --version` prints the commit and features.

## Checks

Prefer small interfaces, direct implementations and explicit ownership. Justify new abstractions and dependencies by the
problem they solve. Keep a regression test for a bug that later work could bring back, and check a one-off with a
temporary test; test contracts and meaningful invariants rather than implementation shape. For performance changes,
compare representative workloads before and after with `openosaka debug bench`.
For changes to original-layer implementation that preserve gameplay, use the equivalence guard in
[openosaka-game-logic](.agents/skills/openosaka-game-logic/SKILL.md).

Run these before you send a change:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo nextest run --workspace --offline
bash .github/scripts/features.sh   # every optional feature compiles off
```

Tests build with the optimised `test` profile of `Cargo.toml`, so never pass `--release`. Tests that need imported content or the
original game are ignored by default; [AGENTS.md](AGENTS.md#tests) explains the two test tiers and how to run them.
Tests create their disposable directories under `openosaka-test-scratch` in the system temp directory;
`OPENOSAKA_TEST_SCRATCH` points them elsewhere. A killed test run can leave its directories behind; inspect and remove
those directories manually when they are no longer needed.

Commits are small, one logical change each, with [Conventional Commits](https://www.conventionalcommits.org/) subjects
(`type(scope): description`, the scope being the crate without `openosaka-`, or `docs`). The body says why, and how the
change was verified. Report checks that could not run and why; do not claim unverified fidelity or performance.

## AI-assisted contributions

AI tools are welcome; OpenOsaka itself is developed with them. The rules are the ones most projects that allow them
have settled on:

- You are the author of your change and answer for all of it. Understand it well enough to explain it without the tool,
  and run the checks above before you send it.
- Say so in the pull request when a tool wrote a significant part of the change, and name the tool. An
  `Assisted-by: <tool>` trailer in the commit message is the usual way. Help with spelling or wording needs no note.
- Do not add `Co-authored-by:` for a tool: that trailer names a person, who can hold copyright and vouch for the change.
- Issues and reviews are read by a person. Cut tool output down to what matters, and report only what you saw in a real
  run; the `openosaka report` zip is the best evidence.
- Point your coding agent at [AGENTS.md](AGENTS.md): it is written for agents as much as for people.
- Text you write with a tool follows the same rules as text you write yourself: every claim checked against the code,
  no history, no filler. They are in [`.agents/skills/openosaka-writing/SKILL.md`](.agents/skills/openosaka-writing/SKILL.md).

## Versioning

OpenOsaka follows [Semantic Versioning 2.0.0](https://semver.org/). The version is `version` in
`[workspace.package]` of `Cargo.toml`; every crate and both programs share it, and a release tag `vX.Y.Z` equals it.

The version describes what players and mod authors depend on: the command line, the settings file and its keys, the
profile (save) format, the imported content, the mod format (`mod.toml` and its `api`) and the tools of
`openosaka debug mcp`. The Rust crates are internal and are not part of it.

While the version is `0.y.z` the project is in initial development and follows
[Cargo's convention](https://doc.rust-lang.org/cargo/reference/semver.html) for it: a release that breaks any of the
above (a command renamed, a mod that no longer loads, content that must be imported again) raises `y`
(`0.1.0` to `0.2.0`), and its release notes say what to do; any other release raises `z`. A release candidate carries
a pre-release suffix (`0.2.0-rc.1`), which `release.yml` publishes as a pre-release. `1.0.0` is the first release whose
command line, mod format and imported content are meant to stay; from then on only a major version breaks them.

Saves and settings files are held to more: every release reads those written by an earlier one. A renamed setting is
still read under its old name, and a changed save format still loads the old one.

## Cargo features

Every optional module is a Cargo feature, and the `openosaka-app` default enables all of them.

| Feature (crate) | Enables |
|---|---|
| `audio` (`openosaka-app`, `openosaka-runtime`, `openosaka-wallpaper`) | sound; without it `audio=on` is reported and sound stays off |
| `window` (`openosaka-app`) | the game window; without it only `play --headless`, `import` and `mod` remain |
| `import` (`openosaka-app`) | the `import` subcommand |
| `mods` (`openosaka-app`, needs `import`) | the `mod` subcommand |
| `wallpaper` (`openosaka-app`) | `mode=wallpaper`, which launches `openosaka-wallpaper` |
| `debug` (`openosaka-app`) | the `debug` subcommands: the MCP debug server (`openosaka debug mcp`), `debug replay` of a recorded session or report zip; its `frame_capture` tool and `debug reference` (the reference-capture tool) also need `window` |
| `wizard` (`openosaka-app`, needs `import`) | guided setup dialogs |

The `report` subcommand and the crash report are always built. The modern presentation and physics (smooth
transitions, smooth lighting, smooth camera, frame interpolation, hair and dress contacts) are always built too; the
`modern.*` settings turn each of them off.

A headless build without a window, sound or mods, for example on a server:

```sh
cargo build --release -p openosaka-app --no-default-features --features import
```

Without `window`, `openosaka play --headless N` and `import` still work. Add `--features audio` to get sound.

## Debugging with MCP

`openosaka debug` prints the developer tools by situation (a user's report, a visual glitch, physics over time,
before and after a change, performance). `openosaka debug mcp` runs an MCP debug server over stdio: an MCP client or AI
agent can start a world, step time, force actions and animations, change state, drain events and capture frames.
Register it as a stdio server:

```json
{"mcpServers": {"openosaka": {"command": "/path/to/openosaka", "args": ["debug", "mcp", "--content", "/path/to/content"]}}}
```

Call `world_start` first; time advances only in `world_step`. `frame_capture` returns a PNG and needs the `window`
feature, as do `render_tune`, `shadow_stats`, `shadow_map` and the `menu_*` tools, which drive the real menu
headlessly. `openosaka debug mcp --help` lists every tool. The same tools run from a file of JSON lines with
`openosaka debug run SCENARIO`; the README screenshots were captured that way.

## CI and releases

The CI is sized for one maintainer pushing to `main`. Every workflow starts with no permissions, every action is pinned
to a commit SHA and the compiler to an exact version (`rust-toolchain.toml`).

| Workflow | When | What |
|---|---|---|
| `ci.yml` | push to `main`, pull requests | `check`: rustfmt, Clippy, tier-1 tests (cargo-nextest; the GPU test on lavapipe), rustdoc, a smoke test of the binary. `features`: every optional feature compiles off (`.github/scripts/features.sh`). In a pull request also `deny` (`deny.yml`). Dependabot updates compatible under Cargo's rules merge when all three pass. |
| `extended.yml` | Rust code reaches `main`, before every release | Clippy and tests on Windows. |
| `deny.yml` | weekly, when the dependencies change on `main`, and in pull requests (called by `ci.yml`) | `cargo deny check` (`deny.toml`): RustSec advisories, licenses, duplicated crates, sources. |
| `workflows.yml` | `.github/` changes | zizmor lints the workflows (`.github/zizmor.yml`). |
| `pages.yml` | `docs/` changes | Builds the documentation with mdBook, checks its links and publishes it to GitHub Pages. |
| `release.yml` | a tag `vX.Y.Z` | See below. |

Dependabot proposes the crate, toolchain and action updates once a month, grouped, a week after each release.

To release, set `version` in `[workspace.package]`, commit, wait for Linux CI to pass on that commit, and push a tag
`vX.Y.Z` that equals it. `release.yml` checks that the latest CI run for that commit's push to `main` succeeded. If it is
missing, unfinished or failed, rerun the release workflow after CI succeeds. The release then runs `extended.yml`, builds
the Linux and Windows x86_64 archives and the Linux AppImage (`.github/scripts/appimage.sh`), smoke-tests them, attests
their provenance (`gh attestation verify <file> --repo ptkmtavares/openosaka`) and creates a draft GitHub Release; review
and publish it by hand.
