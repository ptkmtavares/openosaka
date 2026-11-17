//! `openosaka debug`: the developer suite. Everything that drives a world goes through one thread (`engine`) that
//! owns the session, so the MCP server (`mcp`), scenarios (`scenario`) and the other commands share one vocabulary of
//! tools (`params`, `tools`) and one JSON view of the state (`view`).
//!
//! - `engine`: the world thread: its requests, answers and offscreen frame capture.
//! - `client`: the blocking handle on that thread for the commands that run on the main thread.
//! - `params`: the tool parameters and their mapping to requests; `tools`: tool names to requests, `debug tools`.
//! - `scenario`: `debug run`, the JSON-lines scenario files; `mcp`: the MCP server over stdio.
//! - `bundle`: a recorded session (folder or report zip) read into memory; `replay`: `debug replay` and the cursor
//!   that feeds a recording back into a world.
//! - `trace`, `capture`, `compare`, `bench`: `debug trace|capture|compare|bench`; `world` is the world the first two
//!   (and nothing else) start and drive: `world_start`, the options, the scenario, steps and frames.
//! - `allocation`: the binary's counting global allocator, which `bench` reads to report allocations per update and frame and
//!   (`--memory`) the heap each phase of loading adds.
//! - `audit`: `debug audit transitions|dress`, the two audits of `openosaka-runtime` as commands.
//! - `power`: `debug power` and `debug bench --power`: CPU package energy (RAPL), GPU power, and the CPU time, wakeups and
//!   memory of a process, with every unreadable source reported as unavailable.
//! - `reference` (needs `window`): `debug reference`, the original source fixtures replayed through the GPU renderer.
//! - [`DEBUG_GUIDE`]: what bare `openosaka debug` prints.
mod allocation;
pub(crate) mod audit;
pub(crate) mod bench;
mod bundle;
pub(crate) mod capture;
mod client;
pub(crate) mod compare;
mod engine;
pub(crate) mod mcp;
mod params;
pub(crate) mod power;
#[cfg(feature = "window")]
pub(crate) mod reference;
pub(crate) mod replay;
pub(crate) mod scenario;
pub(crate) mod tools;
pub(crate) mod trace;
mod view;
mod world;

/// What `openosaka debug` prints without a subcommand: the commands that answer the usual questions, one line each. An
/// agent that needs something these do not give extends the debug suite instead of writing a script.
pub(crate) const DEBUG_GUIDE: &str = "\
openosaka debug: the developer tools. Find the situation, run the command.

  a user's report (a zip from `openosaka report` or a session folder): openosaka debug replay <zip> --capture-marks --out X
  a visual glitch at an update: openosaka debug capture --seed N --at U1,U2 --variant NAME:KEY=VALUE --out DIR
  physics numbers over time: openosaka debug trace --seed N --updates U --with physics --out FILE
  before and after a change: run `debug capture` or `debug trace` on both builds, then openosaka debug compare A B
  performance (time and allocations per update): openosaka debug bench --updates 30000 --json
  energy, wakeups and memory of the headless run (--render adds the adapter): openosaka debug bench --power --json
  where the memory goes, phase by phase, and the time of a GPU rebuild: openosaka debug bench --render --memory --updates 100
  whether releasing the GPU again and again (the wallpaper's idle and battery pauses) makes the process grow: openosaka debug bench --render --memory --release-cycles 30 --updates 20
  energy, wakeups and memory of the window or the wallpaper: openosaka debug power --pid PID --seconds 60 --json, or
    openosaka debug power --spawn --seconds 60 --settle 5 --baseline 30 --json -- openosaka-wallpaper --content DIR --persistence off
    (what each machine gives: cpu package W from RAPL on Intel and AMD CPUs, needs read access to
     /sys/class/powercap/*/energy_uj, the report says how; gpu W from amdgpu hwmon power1_*, Intel discrete energy1_input,
     or nvidia-smi when installed; an integrated GPU draws inside the cpu package W and a software adapter (llvmpipe,
     lavapipe) on the CPU, both shown as n/a with the adapter; cpu %, wakeups and RSS need Linux's /proc; on Windows and
     macOS every source is reported unavailable and the run succeeds. `debug power --help` has the table; --threads lists
     the wakeups and CPU time of every thread of the process, to tell its own threads from the driver's.)
  transition or dress regressions: openosaka debug audit transitions --out DIR; openosaka debug audit dress --out DIR
  interactive probing: openosaka debug mcp; a fixed sequence of calls: openosaka debug run SCENARIO
  environment problems: openosaka doctor --json

`openosaka debug --help` lists every subcommand and `openosaka debug tools` the tools of the MCP server and of scenarios.
A missing capability is a new Session Command and tool or a debug subcommand, not a script.
";
