//! `openosaka debug`: the developer suite. Everything that drives a world goes through one thread (`engine`) that
//! owns the session, so the MCP server (`mcp`), scenarios (`scenario`) and the other commands share one vocabulary of
//! tools (`params`, `tools`) and one JSON view of the state (`view`).
//!
//! - `engine`: the world thread: its requests, answers and offscreen frame capture, and the headless menu the `menu_*`
//!   tools drive.
//! - `client`: the blocking handle on that thread for the commands that run on the main thread.
//! - `params`: the tool parameters and their mapping to requests; `tools`: tool names to requests, `debug tools`.
//! - `scenario`: `debug run`, the JSON-lines scenario files, and `expect`, what their lines require of an answer;
//!   `live`: the same files driving the window of `play --scenario`; `mcp`: the MCP server over stdio.
//! - `scene` (needs `window`): the scenario of one script or action, for `mod dev` and `debug audit jumps`.
//! - `bundle`: a recorded session (folder or report zip) read into memory; `replay`: `debug replay` and the cursor
//!   that feeds a recording back into a world.
//! - `preview`: `debug preview`, a contact sheet of one action, script or item, or of the faces.
//! - `record` (needs `window`): `debug record`, a film of a script, action or scenario with its sound.
//! - `trace`, `capture`, `compare`, `bench`: `debug trace|capture|compare|bench`; `world` supplies shared world-driving
//!   and argument helpers to the debug commands.
//! - `guard`: `debug guard`, the standard equivalence guard of the original layer, built from `trace`, `capture` and
//!   `compare`.
//! - `allocation`: the binary's counting global allocator, which `bench` reads to report allocations per update and frame and
//!   (`--memory`) the heap each phase of loading adds.
//! - `audit`: `debug audit transitions|dress|fit`, the audits of `openosaka-runtime` as commands; `jumps` (needs
//!   `window`): `debug audit jumps`, a scene drawn update by update and watched for jumps and faces that flash.
//! - `power`: `debug power` and `debug bench --power`: CPU package energy (RAPL), GPU power, and the CPU time, wakeups and
//!   memory of a process, with every unreadable source reported as unavailable.
//! - `reference` (needs `window`): `debug reference`, the original source fixtures replayed through the GPU renderer.
//! - `args`: the CLI tree, mounted as `crate::debug_args` even when debug handlers are disabled.
//! - [`DEBUG_GUIDE`]: what bare `openosaka debug` prints.
mod allocation;
pub(crate) mod audit;
pub(crate) mod bench;
mod bundle;
pub(crate) mod capture;
mod client;
pub(crate) mod compare;
mod engine;
mod expect;
pub(crate) mod guard;
#[cfg(feature = "window")]
pub(crate) mod jumps;
#[cfg(feature = "window")]
pub(crate) mod live;
pub(crate) mod mcp;
mod params;
pub(crate) mod power;
pub(crate) mod preview;
#[cfg(feature = "window")]
pub(crate) mod record;
#[cfg(feature = "window")]
pub(crate) mod reference;
pub(crate) mod replay;
pub(crate) mod rules;
pub(crate) mod scenario;
#[cfg(feature = "window")]
pub(crate) mod scene;
pub(crate) mod tools;
pub(crate) mod trace;
mod view;
mod world;

/// What `openosaka debug` prints without a subcommand: the commands that answer the usual questions, one line each. An
/// agent that needs something these do not give extends the debug suite instead of writing a script.
pub(crate) const DEBUG_GUIDE: &str = "\
openosaka debug: the developer tools. Find the situation, run the command.

  a user's report (a zip from `openosaka report` or a session folder): openosaka debug replay <zip> --capture-marks --out X
    the frame the player saw at update U, with the player's graphics settings (--set graphics.room_shadows=true ...): openosaka debug replay <zip> --until U --capture-at U
  a visual glitch at an update: openosaka debug capture --seed N --at U1,U2 --variant NAME:KEY=VALUE --out DIR
  physics numbers over time: openosaka debug trace --seed N --updates U --with physics --out FILE
  what a mod's action, script or item looks like: openosaka debug preview --action NAME|--script KEY|--item KEY --out DIR
  a film of it with its sound, one picture an update: openosaka debug record --script KEY|--action NAME|--scenario FILE --out film.mp4
  (--grant KEY gives her an item the script uses, to see it in the room or in her hand)
  every face, or some, on her in one sheet: openosaka debug preview --face all|1,4,<mod>:<slug> --out DIR
  a close-up of her head or feet in any preview: add --close head|feet
  whether a replaced body fits the rig (soles, hair in the body, accessories on the head): openosaka debug audit fit --out DIR
  before and after a change: run `debug capture` or `debug trace` on both builds, then openosaka debug compare A B
    to see it: openosaka debug compare A B --crop X,Y,W,H --out DIR --strip --zoom 4 (A, B and their difference side by side)
  the original layer unchanged (traces of seeds 1, 7, 42 and their frames, byte for byte, with the `original` preset):
    openosaka debug guard --record --baseline DIR on the build to protect, then openosaka debug guard --baseline DIR
  a shader constant's effect without a rebuild: add --tune NAME=VALUE to `debug capture|replay|run|bench` (the `render_tune` tool without values lists the constants with their ranges); capture variants take `tune.NAME=VALUE`
  the room shadows: tools `shadow_stats` (views, tiles, bytes) and `shadow_map` (rigid, moving or occlusion as a PNG) in `debug run` or `debug mcp`, with --set graphics.room_shadows=true
  a press that does not reach a control, or a menu state: tools `menu_open`, `menu_click`, `menu_pointer`, `menu_notice`, `menu_hit_test`, `menu_widgets`, `menu_dump` (text baselines and widget rectangles) and `menu_frame` in `debug run` or `debug mcp`
  performance (time and allocations per update): openosaka debug bench --updates 30000 --json
  where a frame's GPU time goes (shadow maps, scene, presentation, interface): openosaka debug bench --render --gpu-passes --json
  whether one build is faster than another, in alternating rounds: openosaka debug bench --compare OLD NEW --rounds 5 --updates 3000 --render --frame
  energy, wakeups and memory of the headless run (--render adds the adapter): openosaka debug bench --power --json
  where the memory goes, phase by phase, and the time of a GPU rebuild: openosaka debug bench --render --memory --updates 100
  whether releasing the GPU again and again (the wallpaper's idle and battery pauses) makes the process grow: openosaka debug bench --render --memory --release-cycles 30 --updates 20
  energy, wakeups and memory of the window or wallpaper:
    openosaka debug power --pid PID --seconds 60 --json
    openosaka debug power --spawn --seconds 60 --settle 5 --baseline 30 --json -- openosaka-wallpaper
    See `debug power --help` for available sensors and `--threads` for per-thread wakeups.
  the rules a session plays, and what a mod's rule files change: openosaka debug rules dump|diff; the reference and the editor definitions: openosaka debug rules reference|types
  transition or dress regressions: openosaka debug audit transitions --out DIR; openosaka debug audit dress --out DIR
  a picture that jumps or a face that flashes in a scene: openosaka debug audit jumps --script KEY|--action NAME|--scenario FILE --out DIR
  a mod folder in the window while you edit it: openosaka mod dev DIR [--script KEY|--action NAME|--scenario FILE]
  why a script was or was not picked: tool `explain_choices`, or openosaka debug trace --with choices; run a script on demand: tool `force_script`
  interactive probing: openosaka debug mcp; a fixed sequence of calls: openosaka debug run SCENARIO
  a test of a behavior: a scenario whose lines carry `expect` (state fields) or `expect_event`; `debug run` exits non-zero
  to watch a scenario in the window, with sound: openosaka play --scenario SCENARIO [--loop]
  native reference captures: openosaka debug reference --help
  test crash reporting: openosaka debug crash-test
  environment problems: openosaka doctor --json

`openosaka debug --help` lists every subcommand and `openosaka debug tools` the tools of the MCP server and of scenarios.
A missing capability is a new Session Command and tool or a debug subcommand, not a script.
";
