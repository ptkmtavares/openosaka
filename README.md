<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/banner-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/banner-light.png">
  <img alt="OpenOsaka: a native Rust reimplementation of Ayumu Kasuga's Mail Order Life" src="assets/brand/banner-light.png" width="100%">
</picture>

<br>

![Rust 1.100](https://img.shields.io/badge/Rust-1.100-B81D24?style=flat-square&logo=rust&logoColor=white&labelColor=211C1A)
![wgpu, Vulkan, Direct3D 12 and OpenGL](https://img.shields.io/badge/renderer-wgpu%20%C2%B7%20Vulkan%20%2F%20D3D12%20%2F%20OpenGL-5276C2?style=flat-square&labelColor=211C1A)
![Wayland and Windows wallpaper](https://img.shields.io/badge/wallpaper-Wayland%20%2B%20Windows-4E7D5B?style=flat-square&labelColor=211C1A)
![Your own copy required](https://img.shields.io/badge/original%20game-bring%20your%20own%20copy-D99B00?style=flat-square&labelColor=211C1A)

[Documentation](https://ptkmtavares.github.io/openosaka/) · [Quick start](#quick-start) · [Wallpaper mode](#wallpaper-mode) · [Mods](#mods) · [MCP debugging](#debugging-with-mcp) · [Cargo features](#cargo-features) · [Development](#development)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/features-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/features-light.png">
  <img alt="Import once, run as a live wallpaper, extend with mods and MCP" src="assets/brand/features-light.png" width="100%">
</picture>

OpenOsaka aims to reproduce the gameplay of an original desktop game, subtly modernized and optimized. It runs from
content imported once from your own copy of the original, and it can run as an animated desktop wallpaper.

The importer only reads the original game files and never modifies them.

## Screenshots

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/screenshots-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/screenshots-light.png">
  <img alt="Osaka in the opening pose, in the apartment at 10:00 and at 20:00" src="assets/brand/screenshots-light.png" width="100%">
</picture>

Rendered by OpenOsaka from imported content.

## Requirements

- Rust: `rust-toolchain.toml` pins the exact compiler, and `rustup` installs it on the first `cargo` run. Only that release (the latest stable, equal to `rust-version` in `Cargo.toml`) is supported.
- Linux: `libasound2-dev`, `pkg-config` (ALSA development files for the audio feature) and `cmake` (builds the bundled libopus).
- Windows: `cmake` (builds the bundled libopus).
- A Vulkan, Direct3D 12 (Windows) or OpenGL capable GPU and driver; on Windows without a graphics driver the game falls back to the software renderer WARP. Select the backend with `--set display.backend=auto|vulkan|dx12|opengl` (or `openosaka config set display.backend vulkan`).
- Your own copy of the original game, for the one-time import.

## Quick start

```sh
cargo build --release -p openosaka-app
```

Import the original game once. This converts it to open content under `<content>/base` and writes the settings file:

```sh
target/release/openosaka import --game /path/to/original/game
```

Run the game window (`openosaka` without a command is the same as `openosaka play`):

```sh
target/release/openosaka
```

Without imported content, a terminal run asks for the original game folder and imports it first; without a terminal it
exits with status 2 and prints the import command. The first run creates a documented settings file at the default
location (see below). Edit it, or use `openosaka config`, to change behaviour; OpenOsaka never overwrites an existing file.

`openosaka --help` lists the commands: `play`, `import`, `config`, `mod`, `doctor`, `report`, `completions` and the
developer suite `debug`. `openosaka --version` prints the commit the binary was built from and its features, and
`openosaka completions bash|zsh|fish|powershell|elvish` prints a shell completion script.

### Settings file

| Platform | Location |
|---|---|
| Linux | `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `~/.config/openosaka/settings.toml` |
| Windows | `%APPDATA%\OpenOsaka\settings.toml` |

The file is TOML in sections (`[paths]`, `[game]`, `[display]`, `[window]`, `[audio]`, `[modern]`, `[wallpaper]`,
`[controls]`, `[debug]`); every setting is a `section.key` (for example `display.vsync = false`) and the generated file
documents each one with its accepted values and default. Unknown sections, unknown keys and values of the wrong type are
errors that name the key. A `settings.conf` of the old flat format is not read (the app only warns about it).

Every command accepts `--config FILE` to use another file, `--content DIR` for the imported content and
`-s/--set KEY=VALUE` (repeatable, for example `--set display.vsync=off`) to override one setting for that run.
Precedence: defaults < file < `--set` < `--content`. `openosaka-wallpaper` accepts the same options.

Change settings without opening the file:

```sh
openosaka config show                      # settings that differ from the defaults, and where each comes from (--all, --json)
openosaka config set display.backend vulkan
openosaka config get display.backend
openosaka config reset display.backend     # one key back to its default (--all --yes: the whole file)
openosaka config explain [display.backend] # values, default and documentation
openosaka config path | edit               # print the file; open it in $VISUAL/$EDITOR and check it afterwards
```

`openosaka doctor` checks the installation (build, settings, imported content and its fingerprint, mods, the profile
folder, graphics, sound, the wallpaper plugin, the session journal) and prints the command that fixes each problem;
`doctor --json` gives the same for tools, and it exits with status 1 when a check fails.

### Reporting a bug

Every play session is recorded in a small journal under `<state>/sessions/` (the inputs and a digest of the game state
every 600 updates; the last 10 sessions are kept; `debug.journal = false` turns it off), so a developer can replay what
happened. In the window, `F12` (`controls.report_key`) marks the moment with a screenshot. `openosaka report --list`
shows the sessions and `openosaka report` packages the latest one, with your settings file and the `doctor` output,
into a zip to attach to the bug report; a crash packages its session by itself. The zip contains your settings, file
paths and save progress.

### Wallpaper mode

The wallpaper frontend is a separate executable. Build it next to `openosaka`:

```sh
cargo build --release -p openosaka-app -p openosaka-wallpaper
```

Then set `display.mode = "wallpaper"` in the settings file and run `openosaka`. `openosaka` replaces itself with
`openosaka-wallpaper` (on Windows it spawns it). Wallpaper keys (`wallpaper.output`, `wallpaper.fps`,
`wallpaper.idle_pause_s`, `wallpaper.pause_on_battery`, `wallpaper.pause_on_power_saver`,
`wallpaper.pause_on_fullscreen`) are documented in the generated settings file. You can also run `openosaka-wallpaper`
directly. After `wallpaper.idle_pause_s` seconds without input the wallpaper stops drawing, releases its GPU memory
(the last frame stays on screen) and keeps the simulation running; the next input rebuilds the GPU state (a fraction of
a second). A software renderer keeps its GPU state instead, since freeing it returns almost nothing. On battery and in the system's power-saving mode it does the same, and under a full-screen or covering window
it stops drawing (each has a setting to turn it off). With the battery or power-saving pause turned off it draws at
`display.battery_fps` (30 by default) instead of `wallpaper.fps`; the window is capped the same way on battery.

## Mods

Mods are installed into the mods directory (`paths.mods` in the settings; by default `mods` next to the content directory):

```sh
openosaka mod add <folder|zip>   # install and convert a mod
openosaka mod build [id]         # rebuild converted mods
openosaka mod list               # list installed mods
```

The documentation, including the modding guide, is published at <https://ptkmtavares.github.io/openosaka/>; its source is `docs/`, and the modding guide starts at [docs/modding/Overview.md](docs/modding/Overview.md).

`--content` and `--config` are global options. Run `openosaka mod --help` for details.

## Debugging with MCP

`openosaka debug mcp` runs an MCP debug server over stdio: an MCP client or AI agent can start a world, step time, force actions
and animations, change state, drain events and capture frames. Register it as a stdio server:

```json
{"mcpServers": {"openosaka": {"command": "/path/to/openosaka", "args": ["debug", "mcp", "--content", "/path/to/content"]}}}
```

Call `world_start` first; time advances only in `world_step`. `frame_capture` returns a PNG and needs the `window`
feature. `openosaka debug mcp --help` lists every tool. `openosaka debug` lists the other developer commands.

## Cargo features

Every optional module is a Cargo feature. The `openosaka-app` default enables all of them.

| Feature (crate) | Enables |
|---|---|
| `audio` (`openosaka-app`, `openosaka-runtime`, `openosaka-wallpaper`) | sound; without it `audio=on` is reported and sound stays off |
| `window` (`openosaka-app`) | the game window; without it only `play --headless`, `import` and `mod` remain |
| `import` (`openosaka-app`) | the `import` subcommand |
| `mods` (`openosaka-app`, needs `import`) | the `mod` subcommand |
| `wallpaper` (`openosaka-app`) | `mode=wallpaper`, which launches `openosaka-wallpaper` |
| `debug` (`openosaka-app`) | the `debug` subcommands: the MCP debug server (`openosaka debug mcp`), `debug replay` of a recorded session or report zip; its `frame_capture` tool and `debug reference` (the reference-capture tool) also need `window` |

The `report` subcommand and the crash report are always built.

The modern presentation and physics (smooth transitions, smooth lighting, frame interpolation, hair and dress contacts) are
always built; the `modern.*` settings turn each of them off.

A headless build without a window, sound or mods, for example on a server:

```sh
cargo build --release -p openosaka-app --no-default-features --features import
```

Without `window`, `openosaka play --headless N` and `import` still work. Build with `--features audio` as
well to get sound.

The full feature map, with the code each feature gates, is in [ARCHITECTURE.md](ARCHITECTURE.md).

## Development

```sh
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo nextest run --workspace --release --offline
```

- [AGENTS.md](AGENTS.md): conventions and workflow for contributors and coding agents.
- [ARCHITECTURE.md](ARCHITECTURE.md): crate layout, data flow and feature gates.
- [GLOSSARY.md](GLOSSARY.md): project terms.

### CI and releases

The CI is sized for one maintainer pushing to `main`; every workflow starts with no permissions, every action is pinned
to a commit SHA and the compiler to an exact version (`rust-toolchain.toml`).

| Workflow | When | What |
|---|---|---|
| `ci.yml` | push to `main`, pull requests (not for docs-only changes) | `check`: rustfmt, Clippy, tier-1 tests (cargo-nextest; the GPU test on lavapipe), rustdoc, a smoke test of the binary. `features`: every optional feature compiles off (`.github/scripts/features.sh`, also runnable locally). A Dependabot patch or minor update merges itself when both pass. |
| `extended.yml` | Rust code reaches `main`, before every release | Clippy and tests on Windows. |
| `deny.yml` | weekly, and when the dependencies change | `cargo deny check` (`deny.toml`): RustSec advisories, licenses, duplicated crates, sources. |
| `workflows.yml` | `.github/` changes | zizmor lints the workflows (`.github/zizmor.yml`). |
| `pages.yml` | `docs/` changes | Builds the documentation with mdBook, checks its links and publishes it to GitHub Pages. |
| `release.yml` | a tag `vX.Y.Z` | See below. |

Dependabot proposes the crate, toolchain and action updates once a month, grouped, a week after each release.

To release, set `version` in `[workspace.package]`, commit, and push a tag `vX.Y.Z` that equals it. `release.yml` runs
`extended.yml`, builds the Linux and Windows x86_64 archives, smoke-tests them, attests their provenance (`gh attestation
verify <archive> --repo ptkmtavares/openosaka`) and creates a draft GitHub Release; review and publish it by hand.

## Credits

OpenOsaka is an unofficial fan project and is not affiliated with the original authors. *Ayumu Kasuga's Mail Order Life*
was created by hirahira.net; Ayumu Kasuga and *Azumanga Daioh* were created by Kiyohiko Azuma. This repository contains
no original game files: you import your own copy (see [Quick start](#quick-start)). The screenshots are frames rendered by
OpenOsaka from imported content, and the item stickers are drawings traced from renders of the game's item models.
