# Architecture

## Bird's-eye view

OpenOsaka is a Rust reimplementation of *Ayumu Kasuga's Mail Order Life*. The goal is the same gameplay (economy, actions, shop, items,
endings) with subtle modernization and optimization. It is not a bit-exact reproduction of the original binaries, and
the original game is never run or shipped. Behavior is kept honest by tests and by maintainer approval for any gameplay
change (see [AGENTS.md](AGENTS.md)).

The data path runs in one direction. The original game is read once by the importer (`openosaka-import`, reached only
through `openosaka import`), which writes open content: GLB models and clips, KTX2 textures, Opus sounds under
`<content>/base`. Optional mods are converted by `openosaka mod add|build` into layers under `mods/.built/<id>`. At
run time `openosaka-content` assembles these into one read-only `ContentStore`, and `openosaka-runtime` builds a world from it:
the simulation (`openosaka-sim`) and the scene (`openosaka-scene`: animation, camera, secondary physics). Frontends drive that
world: the window and headless runs in `openosaka-app` (`play`), the Wayland/Windows wallpaper in `openosaka-wallpaper`, and the
MCP debug server (`openosaka debug mcp`). Rendering (`openosaka-render`, wgpu) turns the presented scene into pixels.

Terms such as *pass*, *update*, *layer* and *profile* are defined in [GLOSSARY.md](GLOSSARY.md). This file names the
code; it does not repeat the rules, which live in [AGENTS.md](AGENTS.md).

## Crate map

Normal dependencies of the default feature set (`cargo tree --workspace --offline -e normal --depth 1`). Dashed edges
exist only when the named Cargo feature is on; see [Cargo features](#cargo-features).

```mermaid
graph TD
    core[openosaka-core]
    content[openosaka-content]
    config[openosaka-config]
    scene[openosaka-scene] --> content
    scene --> core
    sim[openosaka-sim] --> content
    sim --> core
    audio[openosaka-audio] --> content
    render[openosaka-render] --> content
    render --> core
    render --> scene
    render --> config
    runtime[openosaka-runtime] --> content
    runtime --> core
    runtime --> scene
    runtime --> sim
    runtime --> config
    runtime -.->|audio| audio
    import[openosaka-import] --> content
    import --> core
    import --> sim
    app[openosaka-app] --> runtime
    app --> content
    app --> config
    app -.->|import| import
    app -.->|window| render
    app -.->|window| scene
    app -.->|window| sim
    app -.->|debug| rmcp[rmcp, external]
    wall[openosaka-wallpaper] --> runtime
    wall --> content
    wall --> render
    wall --> scene
    wall --> config
```

Test fixtures are not drawn; test helpers read `OPENOSAKA_CONTENT` and do not import the importer. `openosaka-testkit` is a dev-dependency of the crates whose tests need it and is not drawn either. Test variables: [Testing](#testing).

Rules enforced by the manifests and checked by `crates/openosaka-tidy/tests/policy.rs`:

- Only `openosaka-app` depends on `openosaka-import`. Nothing else reaches importer code.
- `openosaka-content`, `openosaka-scene`, `openosaka-sim`, `openosaka-audio`, `openosaka-render` and `openosaka-wallpaper` do not depend on
  `openosaka-import`.
- The parsers of the original formats (`openosaka_import::original`) are the importer's: the game links only the native profile
  codec (`openosaka_content::native_save`). The runtime never reads the legacy save: `openosaka import` converts it with
  `openosaka_import::legacy_save::to_native_image` and installs the image with `openosaka_runtime::install_profile_image`.

| Crate | Owns | Must not depend on |
|---|---|---|
| `openosaka-core` | `math` (bit-exact SDK matrix math and the one vector module), `curve` (cached HGA curve sampling), `fs` (`replace_file`, `replace_dir`: the crash-safe replacement the importer's `order.txt`, `base` and mod-layer swaps use), `text` (`StackText`: formatting into an array, for the paths that must not allocate) | any other `osaka-*` |
| `openosaka-content` | `ContentStore`: `<content>/base` plus fresh mod layers in `mods/order.txt` order; case-insensitive lookups; the sound `Member`/`AudioError` types; the source cue table `CUES` shared with the importer; `VertexLayout`/`vertex_layout` (the qualified source vertex layouts) and `OSAKA_ROOT_SCALE` (`contract`); `save` (`ItemKey`, `SavedItem`, `ProgressView`: keyed item states and the persisted progression view) and `native_save` (the profile image codec, `OPENOSV` v1) | any other `osaka-*`; original formats, importer; platform, GPU, audio |
| `openosaka-config` | settings file (`content`, `mods`, and the other keys), CLI helpers, `Backend`/`Fit`/`Mode`/`Pacing` | any other `osaka-*` |
| `openosaka-sim` | verified simulation: RNG, controller, actors, shop, item registry (`registry/table.rs`), action parameters (`action/params.rs`: a `Command` is a `Copy` value whose `Params` are at most eight typed tokens in an array, so queueing an action allocates nothing) | import, render, runtime, audio, config; platform |
| `openosaka-scene` | asset ownership, camera, pose, secondary physics, `PreparedScene` (its draws, palettes, lights and cloths are `FrameVec`s: shared by the frames that hold them, and taken back by the next `prepare` once every frame is gone; the scene reserves those vectors, the row templates, the shop, ending and menu workspaces and the cloth outputs when it is built, so a presented frame allocates nothing, the first ones included), `BlendPlan` (`BlendPlan::for_assets` reserves its storage for the largest frame pair) | import, sim, render, runtime, audio, config; GPU, windowing |
| `openosaka-audio` | PCM playback of content sound members (`Audio`, rodio/cpal); `load_content_members` reads the cues from the store. The ending track (24 MiB of PCM) is not among them: the runtime starts `Audio::load_music` at the `LoadMusic` event, which decodes it on its own thread, `play_music` takes the result (joining only a decode still running) and `unload_music` frees it | import, sim, scene, render, runtime |
| `openosaka-import` | one-time importer. `import_game` turns the original packs (`source::SourcePacks`) into `<content>/base` (GLB, KTX2, Ogg Opus), reading them with the checked parsers of `original` (HGM, HGA, TGA, packs, PE resources, the legacy save). `legacy_save` converts `tsu_han.dat` into a native profile image through the `openosaka-sim` item registry. `modpack` (`add`, `build`, `list`) validates mods against `openosaka-content`'s loaders and the model contract. Mod inputs: PNG and KTX2 textures, WAV sounds (own strict parser; Opus passes through), glTF/GLB models, and glTF animations with TRS channels converted to `OPENOSAKA_scalar_tracks` | scene (dev only), render, runtime, audio, config; platform |
| `openosaka-render` | wgpu `GpuContext`, `Presenter`, shaders (`shaders/scene.wgsl`), pipelines, splash. `GpuContext::headless` plus an offscreen `Presenter` read pixels back without a window. `GpuPool` (`pool.rs`) holds the contexts of a wallpaper run: an output attaches to the first context that can present to it, else the pool creates one (`GpuProfile::Wallpaper`) and reports the present mode the surface took; the wallpaper frontends print what it returns, the renderer never prints. The scene target is not the presenter's: presenters of one context whose content rectangles have the same extent and clip-x factor share one (`group.rs`: the colour and depth target, the constants packed for it, the frame it holds), and `GpuContext::draw_shared` draws a frame into it once for all of them, each presenter then only running its own present pass over it; `draw` always draws | import, sim, audio, runtime |
| `openosaka-runtime` | the autonomous world built from a `ContentStore` (`with_world`, with a base-only retry when a mod layer breaks the world). The pass thread and the `Shared` mailbox. `background` (the OS hook that tells the system when the game is background work: Linux timer slack and nice, Windows EcoQoS). `power` (what the system says about power, on battery and power saver: Linux sysfs, Windows `GetSystemPowerStatus`, a fixture tree for tests; and `frame_cap`, the cap that follows from it). Persistence (profile saves with a lock). The session journal (`journal.rs`: the header, the per-update inputs and state digests of a play session, the retention, the crash hook; the world records into it through `WorldSpec::journal`). `Session` (see below). `build_info` (version, commit, profile, features; `build.rs` reads the commit). The library never prints: the stdout lines of a run (`window`, `pacing`, `audio`, `profile:`, `seed`, `camera`, the headless digests, the update rate) go to the `Console` the frontend passes in `WorldSpec::console`, and a `Session` passes none | import, render; windowing, GPU |
| `openosaka-app` | the clap command tree (`cli.rs`), the window frontend (`play`), headless and capture runs, the `import` and `mod add|build|list` subcommands, and `debug` (`debug mcp` is a stdio MCP server that drives one `Session` on a dedicated thread) | `openosaka-wallpaper` |
| `openosaka-wallpaper` | the optional Wayland and Windows wallpaper executable | import; nothing may depend on it |
| `openosaka-tidy` | repository policy tests (`tests/policy.rs`): the workspace-crate graph, the approved external dependencies and features, the source-file size ratchet, and that the tier-2 variables are read only through `openosaka-testkit` | any other `osaka-*`; nothing may depend on it |
| `openosaka-testkit` | test helpers (dev-dependency only): the disposable `Scratch` directory under the system temp dir with the process-wide gate for tests that spawn children, and the readers of the four tier-2 variables | any other `osaka-*`; nothing may depend on it except as a dev-dependency |

## Cargo features

Every optional module is a Cargo feature. All are in `default`, so the default build is the full game. A build without
a feature leaves its dependencies out (`cargo check -p <crate> --no-default-features`). Workspace dependencies on
`openosaka-runtime`, `openosaka-scene` and `openosaka-import` set `default-features = false`; each consumer names what it needs.

| Crate | Feature | Gates | When left out |
|---|---|---|---|
| `openosaka-runtime` | `audio` | `openosaka-audio` (rodio/cpal), `Autonomous.audio`, `AudioSetup` | sound stays off; the menu Sound control reports the missing feature; sim audio events are drained and dropped |
| `openosaka-import` | `mods` | `modpack`, `zip`, `png` | no `mod add|build|list` |
| `openosaka-app` | `audio` | forwards `openosaka-runtime/audio` | as `openosaka-runtime` |
| `openosaka-app` | `window` | `openosaka-render`, `openosaka-scene`, `openosaka-sim`, `winit` (window handles through `winit::raw_window_handle`), `x11rb`, `png` (the F12 bug mark's screenshot), and the window, present, splash, hud, input, menu, cursor and shape modules | headless only: `play --headless`, `import`, `mod`, `debug mcp` without frame capture |
| `openosaka-app` | `import` | `openosaka-import`, the `import` subcommand | no `import` |
| `openosaka-app` | `mods` (needs `import`) | `openosaka-import/mods`, the `mod` subcommand | no `mod` |
| `openosaka-app` | `wallpaper` | the `mode=wallpaper` plugin launcher | `mode=wallpaper` runs as an ordinary window |
| `openosaka-app` | `debug` | `rmcp`, `tokio` (one current-thread runtime), `schemars`, `serde`, `serde_json`, `png`, `openosaka-scene` (the menu overlay `debug bench --overlay menu` prepares), the `debug` subcommands (`debug mcp` in `src/mcp/`; `debug reference` in `src/debug/reference.rs` also needs `window`), the counting global allocator (`src/debug/allocation.rs`: one relaxed load per allocation until a `debug bench` run enables it; it counts allocations and, for `debug bench --memory`, the net heap since counting began), the memory report of `debug bench --memory` (`src/debug/bench/memory.rs`: the heap, the resident set split by what backs it, the GPU allocator and the time of each phase of loading, and with `--render` of a dropped and rebuilt offscreen renderer), and the power measurement (`src/debug/power.rs` and `power/`, behind `debug power` and `debug bench --power`: CPU package energy from the RAPL zones of `/sys/class/powercap` found by their `name`, GPU power from `hwmon` `power1_*` / `energy1_input` then `nvidia-smi` when installed, and the CPU time, context switches and RSS of a process from `/proc`, per thread with `--threads` to tell the project's threads from the driver's; the package and GPU figures are system-wide, a source that cannot be read is reported as unavailable and never fails the run, and an integrated or software adapter (`GpuContext::adapter_kind`) is reported as "n/a" because its cost is in the CPU figures) | no `debug` subcommands and the system allocator; `frame_capture` and `debug reference` also need `window` and return an error naming the feature without it; `debug bench --render` (each frame drawn offscreen) also needs `window` and warns `compiled_out` without it; without `window` the power report cannot name the adapter |
| `openosaka-wallpaper` | `audio` | forwards `openosaka-runtime/audio` | as `openosaka-runtime` |

A request for a module that the build left out prints
`warning: <request> is unavailable: this build has no `<feature>` feature` on stderr (`compiled_out` in
`crates/openosaka-app/src/main.rs`; `openosaka-runtime` words its own `audio=on` warning). The run continues without the module
where it can (`audio=on`, `mode=wallpaper`). `import`, `mod`, the `debug` subcommands, the reference tool and a window run exit non-zero,
because there is nothing else to run. `autobuy`, `simulation_speed` and `pacing_mode` are runtime configuration, not features.

The `report` subcommand, the crash report and the F12 bug mark's screenshot are always compiled: `zip` is an unconditional
dependency of `openosaka-app` and `png` comes with `window` or `debug`.

The modern presentation and physics are always compiled; the settings keys `smooth_transitions`, `smooth_lighting`,
`secondary_physics` and `interpolation` choose between them and the original behavior at run time (`false` is the original;
`VisualOptions::original()` turns all of them off). In `openosaka-runtime`: `world/transition.rs` (the transition policy:
`Transition`, over the inertialized nodes of `world/visual.rs`), `world/lighting.rs` (lamp transition),
`world/presentation.rs` (the one interface `Autonomous::pass` speaks to), `PreviousFrame`/`Frame.previous`, `publish_span`,
`MAX_BLEND_TICKS` and the `set_secondary_physics` call. In `openosaka-scene`: `secondary_solver.rs` (`Solver`: the shared hair
and dress solver, position-based Verlet with Gauss-Seidel links, drag and a pull toward a rest position),
`scene/colliders.rs` (the collider world's types: `ColliderWorld`, `Contact`, `Lengths`, `SecondaryStats`, `Penetration`),
`scene/colliders/world.rs` (`ColliderWorld`: fitted body capsules, the room boxes, the body skin and the epoch refresh),
`scene/colliders/shapes.rs` and `scene/colliders/volumes.rs` (the geometry of a body capsule and of a room box),
`scene/colliders/garment.rs` (`Garment`: one hair or dress's candidate pairs, pins and skin
lists, found from the world and projected against it), `scene/colliders/witness.rs` (`BodyWitness`: a collider world of its
own kept for observers, with `secondary_physics` on or off), `scene/body_skin.rs` (`BodySkin`: the skinned body mesh the dress
is held outside of), `scene/modern_hair.rs` (`ModernHair`), `secondary/cloth/modern.rs` (the modern dress:
`DynamicCloth::update_modern`, its `ModernCloth` state; the shared skeleton is `DynamicCloth::update_with`),
`AutonomousScene::{set_secondary_physics, secondary_stats, hair_guides_head_local, hair_roots_head_local, body_skin,
hair_penetration, cloth_penetrations, body_witness, observe_body}`, and `blend.rs`, `scene/blend_plan.rs` (`BlendPlan`),
`PreparedCloth::blend_into` (`secondary/prepared.rs`). With the keys off the original hair (`secondary/hair.rs`) and dress
(`secondary/cloth.rs`, `secondary/cloth/source.rs`) run alone, and the presented pose and lighting are the authoritative ones, bit for bit.

The transition and dress audits (`openosaka_runtime::audit`: the option structs, `transition_audit`, `dress_audit` and the
`AuditError` they return) are always compiled into `openosaka-runtime`, where they stay: `world/transition_audit/` and
`world/dress_audit/` are hubs (the data model, the constants and the entry point) with one child per concern (the trace,
the scoring, the drivers, the gates, the report, the geometry, ...). Nothing else of them is public; `openosaka debug audit`
is the only thing that calls them.

`scene/reference/` (the replay of the original source fixtures) is always compiled into `openosaka-scene`; `openosaka debug
reference` (needs `debug` and `window`) drives it through the GPU renderer.

## Mods and content layers

`ContentStore` is layered: `content/base`, then the converted mod layers `mods/.built/<id>` listed in `mods/order.txt`.
The `mods=` settings key sets the mods directory, which defaults to `mods` next to `content`. The runtime reads only
converted layers, and only when `build.toml` matches the BLAKE3 hash of the mod's source. A missing, stale or invalid
layer is left out with a warning; `openosaka mod build <id>` rebuilds it. Mods enter only through
`openosaka mod add|build` (`openosaka-import::modpack`). Nobody edits `.built/` by hand, and the game never converts a mod.
Names are looked up ASCII case-insensitively, and the base spelling is kept.

A mod can pass `mod build` and still break the assembled world. `openosaka_runtime::with_world` then prints the error with
the layer ids to stderr and retries once on `ContentStore::base_only` (`WorldInput::fallback` carries the message).
A mod model may carry its own secondary-physics descriptor in `extras.openosaka.physics` (`openosaka_content::physics::PhysicsDef`):
a cloth profile on a material that has `cloth`, a capsule, volume or body block on a node. `extras.openosaka` may be an object
or a String of JSON (what Blender can author, at most 1 MiB, booleans as 1/0). `modpack::model_in` validates the blocks with
the `openosaka-content` parsers and re-emits them; `decode_glb_model` assembles `ModelAsset::physics` (`None` falls back to the
embedded `physics_base.json` entry of the same name, `Some` replaces it wholesale) and `validate_model` checks its counts and
names. A mod's collider that names something its model lacks is skipped with a warning (`Physics::skipped`), never a failure.
The end-to-end mod tests (mods installed on the imported base) are in `crates/openosaka-app/tests/it/mods_end_to_end.rs`.

## Runtime threads and data flow

```mermaid
sequenceDiagram
    participant P as pass thread (world/passes.rs run_passes)
    participant S as Shared mailbox (world/shared.rs)
    participant F as frontend presenter
    participant G as GpuContext::draw
    F->>S: set_present_due_us (the wallpaper; the window sets it to MAX while hidden)
    P->>S: read present_due_us
    P->>P: Autonomous::pass (always); prepare scene only near the due time
    P->>S: publish Frame, wake(Wake::Pass)
    S-->>F: wake
    F->>S: take latest Frame (skip if unchanged)
    F->>G: draw(&mut Presenter, assets, scene, overlay)
```

- `present_due_us` is `0` by default, which means "prepare every pass". The pass thread skips the scene preparation
  for passes that are far from the next presentation and keeps the simulation running. `u64::MAX` means nothing will
  be presented. The window sets it while it is hidden: `WindowEvent::Occluded` (X11, Windows, macOS) or, on Wayland,
  where winit emits neither `Occluded` nor a minimized state, a redraw that went unanswered for
  `REDRAW_UNANSWERED` (`simulate/present.rs`). The window asks for a frame callback with the commit itself
  (`Presenter::set_pre_present`, run right before `SurfaceTexture::present`), at most every
  `FRAME_CALLBACK_EVERY`, and only in modern pacing without a capture; a compositor that throttles a hidden window's
  callbacks (some answer about once a second) then stops delivering `RedrawRequested`. The next `RedrawRequested` or
  `Occluded(false)` sets it back to `0`; the simulation and its speed are never affected.
- While nothing is shown (`present_due_us` is `u64::MAX`, or the presenter has been silent for `STALE_PRESENT_US` past its
  due time), no capture runs and nothing is audible (`Autonomous::audible`: no audio engine, no open device, volume 0, or
  the engine muted), the pass thread sleeps up to `HIDDEN_BATCH` (1 s) on the `Shared` pause condvar and then runs every
  update that came due in one pass, building no frame: one wakeup a second instead of one per update. The world and the
  frame that follow are those of one-update passes (`world/tests/hidden.rs`). A show (`Shared::set_present_due_us`), stop, a
  menu command, a pause request or a speed change ends the sleep at once, and the updates already due run before it is
  acted on. The sleep itself loses no update: a stall is dropped beyond `MAX_CATCH_UP_BATCHES` batches counted after it, as
  always. Audible sound keeps per-update pacing, because batched cues would move in time.
- Mute while hidden (`audio.mute_when_hidden`, default true). Before every pass the pass thread tells the world whether the
  presenter is hidden (`Autonomous::set_hidden`); a world with the setting mutes its engine then (`Audio::set_muted`: the
  voices stop, new ones are refused, the output stream pauses). Unmuting starts nothing, so a cue that came due while hidden
  is never played late and the next cue after the show plays at once; the updates owed at a show run muted. Music is the
  exception: every music voice carries a `Track` (`openosaka-audio` `voice.rs`), a clock that runs while the game is not
  paused, whether the engine plays the track or a muted one plays it silently. Muting keeps the tracks and stops their
  players, `PlayMusic` while muted starts a track silently (up to one batch late, as the updates it comes with run at the
  next pass), `StopAll` and `UnloadMusic` end it, and unmuting starts each unfinished track again from the frame its clock
  has reached. The muted engine is not audible, so a hidden window with sound on batches and takes the `Hidden`
  background level like a silent one. The simulation raises its audio events the same way either way
  (`world/tests/audio.rs`). `false` keeps today's behavior.
- Idle output stream (`openosaka-audio` `output.rs`). The engine builds its own cpal stream over a rodio mixer (rodio's
  device sink keeps the stream private) with the configuration rodio's sink used, so that it can pause and close it: after
  every pass the world calls `Audio::idle`, which pauses the stream once nothing has played for `AUDIO_IDLE_PAUSE` (3 s) and
  drops it, closing the device, after `AUDIO_IDLE_CLOSE` (30 s); the next voice, or the game's resume with paused voices,
  starts the stream or opens the device again (`Output::resume`, the search `Audio::open` does; a voice paused with the game
  keeps the device open). A backend that refuses to pause keeps running and is not asked again (it still closes). A device
  that cannot be opened again is one `warning:` line and the engine is silent, as one that never had a device. A paused
  stream removes the mixer's wakeups of about 120 a second; a closed device also removes the audio client's two threads,
  which keep waking about 19 times a second each as long as the stream exists. A paused game (the menu open) blocks the
  pass thread in `Shared::apply_pause`, which runs no passes; there the wait is timed (`Shared::wait_paused`): the engine's
  `idle` answers how long from now it can change something (the pause or the close due, or a menu cue to be found ended,
  polled every `VOICE_POLL`; `None` once the device is closed) and the thread sleeps exactly that long unless a request, a
  command, the stop or a speed change wakes it first, so a paused game's stream pauses and its device closes without a
  wakeup in between. A menu cue still plays: it opens the device again (the sound of the menu waits for that open).
- Frame cadence (`Frames::plan` in `world/passes.rs`). A presenter that shows fewer frames than there are updates (a cap of
  48 or less: `Shared::set_present_interval`, set from `wallpaper.fps` and `display.max_fps`, lowered to `display.battery_fps` while power is saved) while nothing is audible gets
  one pass thread wake per frame instead of one per update: the wallpaper's pass thread sleeps to the update boundary where
  per-update pacing builds the next frame (estimated from the due time it just served, as the presenter re-arms it after
  presenting) and runs the updates owed in one pass; the window, which takes the newest frame whenever it is ready, passes
  once per frame's worth of updates within `publish_span`. At the original rate the frames are those of per-update pacing
  (never more than one update older); the simulation, a capture run, audible sound and the default cap of 60 are unchanged.
- Background priority (`openosaka_runtime::background`). The same state asks the OS to schedule the game as background work:
  the pass thread applies a `Level` before every pass and again when a hidden sleep ends, through one `Background` per thread
  that calls the platform `Hook` only when the level changes (a refused call is one `warning:` line). A shown window is
  foreground and asks for nothing; a hidden one (nothing shown, nothing audible) asks for `Level::Hidden` and gives it back at
  the show; the wallpaper rests at `Level::Background` and goes to `Hidden` while paused. Linux: per-thread timer slack
  (`PR_SET_TIMERSLACK`: 2 ms background, 50 ms hidden, reset to the default for the foreground) and, for the wallpaper only,
  nice 5 above the thread's own value (relative: a session at nice -4 puts it at 1; a thread cannot lower its nice value without privilege, so a window never raises it); the wallpaper's event loop gets
  the 2 ms slack and its children inherit it. Windows: the process's EcoQoS (`SetProcessInformation(ProcessPowerThrottling)`),
  with ignored timer resolution only while hidden. macOS: nothing. `openosaka debug power --threads` lists each thread's nice value.
- Shared scene target (`openosaka-render` `group.rs`, the wallpaper's outputs). A presenter's scene target is not its own:
  presenters of one `GpuContext` whose content rectangles have the same extent and clip-x factor (`GroupKey`: width,
  height, `x_scale`; the surface size, its position of the rectangle and the output's present pass are per presenter) hold
  one `SceneGroup` (found by `Groups::acquire`, freed with its last presenter): the colour and depth target, the constants
  packed for that extent and the frame it holds (producer and revision of the scene and of the overlay). `draw_shared` draws a
  frame into the group once, by the first member that presents (a member that is occluded or outdated draws nothing), and
  every member then only runs its present pass over the group's target; outputs of other extents, fits or contexts are other
  groups. The wallpaper's outputs show the same frame at the same revision, so the images are those each output drew for
  itself (`outputs_of_one_context_draw_the_images_they_draw_alone`); `draw` never reuses a frame, and a presenter's readback
  fails once another member drew another frame into the target.
- Render scale and shared scenes (`openosaka-render` `frame.rs`, `stage.rs`, `RenderOptions`; keys `display.render_scale` and
  `wallpaper.share_scene`, read at startup). The scene target of a group is `scene_extent` of the content rectangle: the
  rectangle itself at scale 1.0, else `round(scale x rectangle)`. At 1.0 nothing changes: the present pass is the exact
  `textureLoad` copy and `draw_shared`'s frames are those of the commit before the option. Below 1.0 the group is
  `world_only`: it draws the scene's draws up to `PreparedScene::interface_start` (the 3D view) and the present pass
  (`fs_resample`) stretches it over the rectangle with linear filtering. The 2D interface (the shop's and the ending's tail of
  draws, and the window's menu overlay) is not drawn small: a frame that has one goes into the presenter's own full-size
  `Stage` (resampled view, then the interface at the stage's size with its own constants, then a copy to the surface), a frame
  without one is stretched straight to the surface; an offscreen presenter always uses the stage. The ending's fade mask and
  credits backdrop are sorted among the view's draws and stay in the small target. Readback is what the player sees (the stage,
  made on demand, which is why `GpuContext::readback_rgba` takes `&mut self`), so `debug capture` and `debug bench --render` follow the key; clicks, `canvas_region` and picking read the
  rectangle and the surface and do not depend on it. `wallpaper.share_scene` lets presenters whose scenes have the same
  projection and shape (within a pixel) and at most twice the size join the largest group, whatever its size: one scene per
  frame, resampled by each smaller output's present pass (a presenter looks for a larger group when the context has made one
  since it last looked). Both are presentation only: the simulation, the clicks and the saved state are unchanged.

## Session driver and MCP

`openosaka_runtime::world::session::Session<'s>` is a scoped, headless driver of one world. It borrows the loaded content,
so it cannot outlive it. `Session::with(content, config, |session| ...)` builds the world, runs the closure with the
session, and ends the world when the closure returns. Its methods:

- `step(ticks)`: advances the world by `ticks` ticks at the session speed (nothing while paused).
- `command(command)`: applies a command now. It shows in `state()` at once; inputs reach the simulation at the next update.
- `state()`: the world as it is now.
- `drain_events()`: takes the events recorded since the last call, as a draining iterator (the log keeps its storage; events that are not consumed are dropped with the iterator).
- `physics()`: the presentation physics summary (`world/physics.rs`): per-garment reach, pinned and loose points, the presented body's distance from the authoritative one, and the collider world's `SecondaryStats`. `WorldState::reach` derives from the same pieces.
- `frame()`: the presented scene of the current state. It chains `Frame::previous` (the frame handed out before, if it was 1 to `MAX_BLEND_TICKS` updates earlier), so `BlendPlan` and the cloth blend run headless when it is called once per tick.

A session has no pass thread. Passes run inside `step`, so the caller controls time.

`openosaka debug mcp` is an adapter over `Session`, not a second simulation. The MCP tool handlers (`crates/openosaka-app/src/mcp/server.rs`)
send a `Request` over an `mpsc` channel to one dedicated thread named `openosaka-world` (`mcp/worker.rs`). That thread owns the
session, builds each world with `Session::with`, and handles requests in order. `world_start` while a world runs replaces
it: the running world ends, then the new one starts on the same thread. `frame_capture` renders the current state
offscreen through `GpuContext::headless` on the same thread. The MCP server runs on a current-thread tokio runtime on
the main thread. Only the protocol may reach stdout; diagnostics go to stderr.

Replay (`crates/openosaka-app/src/debug/{bundle,replay}.rs`) reuses the same thread. A `Bundle` is a session folder or an `openosaka report` zip (`header.json`, `journal.jsonl`, `start.osaka`, `marks/`, `crash.json`). `world_start` with a `StartRequest::replay` builds the world from the header instead of the request: the settings map rebuilds the `Settings` (so `display.resolution`, `game.hirahira`, `display.camera`, `modern.*` and, for a window run only, `window.clip` reach the `SessionConfig`), the recorded seed and start time apply, and a recorded `start.osaka` is replayed from a temporary profile folder. `Request::ReplayTo(update)` then steps the session to each journal entry and feeds it back (`Command::Pointer`, `Command::Menu`) or compares it (the `Check` entries against `WorldState::rng` and `pose_digest`). The entries are ordered by update with the state check first, because the journal file writes the check of update `u + 1` before the input of update `u`. A world that was stepped past an entry refuses (`start the replay again`); a divergence is reported as `first_divergence`, never skipped. The tools are `openosaka debug replay` and MCP `world_replay`.

## Invariants

- Same seed, same build: the simulation is deterministic within one build.
- Gameplay is preserved (economy, actions, shop, items, endings). Behavior tests cover it. Gameplay changes need an
  maintainer approval first (see [AGENTS.md](AGENTS.md)).
- No platform, windowing or GPU dependency in `openosaka-core`, `openosaka-content`, `openosaka-sim`, `openosaka-scene`.
- The importer is reachable only from `openosaka-app`. The runtime reads only imported content (`<content>/base`) and freshly
  built mod layers.
- Table order in `openosaka-sim/src/registry/table.rs` is behavior.
- MCP is an adapter over `Session`. It never runs a second simulation, and nothing but protocol goes to MCP stdout.
- A compiled-out request prints a warning; it never fails silently.

## Direction

The workspace is being migrated incrementally, crate by crate, with gameplay preserved and the tree green after every
commit. The sections above describe what exists today; this one is the target the migration moves toward.

| Crate | Owns after the migration | Change from today |
|---|---|---|
| `openosaka-core` | math (the matrices and the one vector module), `curve`, `fs` (the crash-safe file and directory replacement), `text` (`StackText`, `write!` into an array) | none |
| `openosaka-content` | `ContentStore`, layers, asset types, the vertex layouts, the save types and the native profile codec | none |
| `openosaka-import` | the importer, with the original-format parsers (`original`) | `modpack` and the catalog split into smaller modules |
| `openosaka-config` | settings, keys, paths, the shared `cli` arguments; the only reader of user-directory environment variables | none |
| `openosaka-sim`, `openosaka-scene` | as today; the scene with the `modern-*` code always compiled | god modules split; the reference replay (`scene/reference/`) stays in the scene |
| `openosaka-audio`, `openosaka-render` | as today | none |
| `openosaka-runtime` | world loop, session, persistence, journal, and the two audits (`audit`) | the stdout output left it (the world writes its console lines to the frontend's `Console`); the large modules are split by concern |
| `openosaka-app` | CLI, window frontend, `import`/`mod`/`debug`/`report` commands; `debug audit` and `debug reference` drive the audits and the replay of the libraries | none |
| `openosaka-wallpaper` | the wallpaper executable | none |
| `openosaka-tidy` | repository policy tests | none |
| `openosaka-testkit` | the shared test helpers | none |

Rules of the target:

- Every library exposes typed error enums (hand-written `Display` and `Error`, no error crate), never `String` or
  `Box<dyn Error>` in `pub` signatures; `openosaka-tidy` checks it and lists the files that still break it.
- Libraries do not print to stdout.
- The audits and the reference replay stay in the crate that owns the data they read, behind `openosaka debug audit` and
  `debug reference`: no internal item becomes `pub` for them, and the app stays a binary.
- Cargo features only remove a heavy or platform dependency or a frontend (`window`, `audio`, `import`, `mods`, `debug`,
  `wallpaper`); `modern-*`, `audit`, `reference` and `report` are gone (always-compiled code or runtime configuration).
- No source file is over 1000 lines.
- The window shell stays per frontend. The app's window and the Windows wallpaper repeat about 30 lines of winit
  scaffolding (event loop, window attributes, handle extraction); a crate for them would cost more than it saves.
  What the frontends share lives where it belongs: the GPU pool in `openosaka-render` (`GpuPool`) and the frame cap's
  schedule in `openosaka-runtime` (`pacer::Pacer`, the window's and the wallpaper's).

## Decision rationale

- **Cargo features, not traits, for optional modules.** Audio, the window, the importer and MCP have heavy, platform-specific
  dependencies; a feature removes them at compile time.
- **`Session` is scoped.** `Session::with` borrows the content and ends the world when it returns. The scene is
  single-threaded and not `Send`, so the MCP thread owns it. A scope makes it impossible to keep a session that outlives its content.
- **The importer is isolated.** It is the only code that knows the original formats (`openosaka_import::original`) and the legacy save. Keeping it out of
  the runtime crates means the game never converts data at run time, and a change to the importer cannot change what
  the game reads.
- **wgpu, Vulkan first, GL fallback, Direct3D 12 on Windows.** `Backend::Auto` tries Vulkan, then GL; on Windows Vulkan,
  Direct3D 12 on a hardware adapter, GL, then Direct3D 12's software adapter (WARP), the order `plan` in
  `openosaka-render/src/context.rs` holds. Direct3D 12 compiles its shaders with FXC (the system's `d3dcompiler_47.dll`),
  so nothing is shipped beside the executable; DXC would need `dxcompiler.dll` and `dxil.dll`, or the `static-dxc`
  feature and its own crate.
- **Wallpaper prepares near presentation.** A wallpaper is mostly idle. Scene preparation runs only near the next
  presentation time, so the pass thread keeps the simulation going at low cost (while nothing is shown and nothing is
  audible, in one batch a second).
- **One pause policy for both wallpaper frontends.** `openosaka-wallpaper/src/pause.rs` holds the conditions that pause
  presentation (`Conditions`), the settings that let three of them through (`Policy`: `wallpaper.pause_on_battery`,
  `wallpaper.pause_on_power_saver`, `wallpaper.pause_on_fullscreen`) and the one reason reported (`PauseReason`); each
  frontend only fills `Conditions` from what its OS can observe. A locked session, a display that is off and idleness
  (`wallpaper.idle_pause_s`) have no switch of their own. Linux: idleness from `ext-idle-notify-v1` (which also covers a
  locked session: a client cannot observe another client's lock), the battery from `/sys/class/power_supply` and the
  power-saving mode from `/sys/firmware/acpi/platform_profile` (`openosaka_runtime::power`; `--sysfs-root DIR` points both at a fixture
  tree; read every `POWER_POLL`, 10 s, and only for the conditions whose setting is on), a covered output through
  the compositor's frame callbacks (`linux/cover.rs`: an answer that takes 0.4 s or more says the surface is not shown;
  the wallpaper then pauses, asks again with empty commits that draw nothing, and draws when an answer is prompt).
  Windows: shell and power notices plus `GetLastInputInfo` every `POLL_INTERVAL` (`windows/logic.rs`
  maps them onto `Conditions`). A pause is only ever applied after every output has presented one frame (`Wall::warm`,
  `App::warm`), so a wallpaper that starts on battery shows its first frame and pauses on it. A pause that lasts (idleness,
  battery, the power-saving mode) also drops the `GpuContext` and the presenters and rebuilds them on the next present
  (`PauseReason::releases_gpu`), so such a wallpaper holds no GPU memory; the others keep the context. A software adapter
  (`GpuPool::has_software_adapter`: any context whose `adapter_kind` is `Software`) never releases: its textures are process
  memory the allocator keeps (a release returned about 3 MiB of 190 MiB after the first), so it would only add a CPU rebuild
  per resume. The window has no release and is not affected.
- **One frame cap on battery for both frontends.** `display.battery_fps` (default 30, 0 = none) lowers the presentation cap
  while the computer runs on battery or in the power-saving mode; `openosaka_runtime::power::frame_cap` is the one rule (the
  user's cap, lowered to the battery cap, never raised). The power state is read through `openosaka_runtime::power`, which both
  frontends already depend on and where the OS hooks live (`background`), so the platform-free crates stay clean and the crate
  graph is unchanged: Linux reads sysfs (a fixture tree through the hidden `--sysfs-root`), Windows `GetSystemPowerStatus`.
  The window (`simulate/battery.rs`) reads it at the start and every `power::POLL` (10 s, folded into the event loop's control
  flow) and follows it only with modern pacing and no capture: original pacing makes the frame rate the game speed, so a cap
  would change the gameplay. Every cap (`display.max_fps` and this one in the window, `wallpaper.fps` and this one in the
  wallpaper) is scheduled by the one `openosaka_runtime::pacer::Pacer`, a nominal time grid that advances by the interval and
  not from the end of the previous present, so a renderer that takes a while to draw still presents at the cap's rate while it
  keeps up. The wallpaper (`FrameCap` in `common.rs`) applies the cap to its per-output `Pacer`s and the pass thread's frame
  cap together (Linux: on the same power poll as the pause; Windows: on the power notices); a wallpaper whose pause for the
  condition is on is paused then, so the cap shows only with the pause turned off. The simulation keeps its rate.
- **The renderer owns texture pixels.** `SceneAssets` keeps each texture as a KTX2 `TextureImage` (size, alpha flag and the
  path of its file in the content store; the encoded bytes are read to check the texture and then dropped);
  `openosaka-render` reads the file and decodes the levels it samples when it uploads, and again when a context is rebuilt.
  The decodes run on a few scoped worker threads (`render/src/transcode.rs`, at most four, a bounded lookahead); the upload
  stays on the calling thread in catalogue order, so the result and the first reported failure are those of a sequential load.
  A simulation that never draws (headless, MCP without a capture) decodes no pixels. The consequence: a KTX2 texture
  that does not decode fails at the first draw, not at `SceneAssets::resolve`, and a texture file that goes away while the
  game runs fails the next GPU rebuild. The importer therefore decodes every
  texture it writes (`import_game`), and `mod add|build` decodes every mod texture, so a content directory built by
  this tree is already checked before any run.
- **BC7 for the textures stored as UASTC (`display.texture_compression`, default `auto`).** UASTC blocks are rewritten as BC7
  blocks without going through pixels (`TextureImage::transcode_bc7`, `Bc7Texture`), so the GPU holds about half of the
  texture bytes and the CPU decodes no RGBA for them. `GpuContext` asks the device for `TEXTURE_COMPRESSION_BC` only when the
  setting allows it, the adapter has it and the adapter is not a software rasterizer (`AdapterKind::Software`: its textures are
  system memory either way); `SceneResources` then uploads a texture as `Bc7RgbaUnorm` when it is UASTC and both sides are
  multiples of 4, and as `Rgba8Unorm` (the pixels the content decodes to) otherwise: lossless textures, odd sizes, a device
  without the feature. The overlay's resources (the window's menu) and the splash always use RGBA8. `off` and a software
  adapter give the RGBA8 frames of the build before BC7, byte for byte; `auto` on a supporting adapter differs by at most
  7 of 255 on a colour channel (51 dB PSNR or better on the plain room, the shop and the ending).

## Where to change X

- **Settings key:** `crates/openosaka-config/src/lib.rs` (`Settings`, `Default`, `parse`, `describe`, the key table in the crate docs), `crates/openosaka-config/src/write.rs` if written back; help text in `crates/openosaka-app/src/main.rs` and `USAGE` in `crates/openosaka-wallpaper/src/common.rs`.
- **Sim action or registry entry:** `crates/openosaka-sim/src/registry/table.rs` (entries), `registry.rs`; action behavior in `crates/openosaka-sim/src/actor/actions.rs`; callbacks in `crates/openosaka-sim/src/callbacks/{actions,effects}.rs`.
- **Action script (the commands a selected key queues):** `crates/openosaka-sim/src/action/table.rs` (`SCRIPTS`: one list of `Step`s per key); a new step kind goes in `Step` and `run` in `crates/openosaka-sim/src/action.rs`. The draw order of a script is the order of its steps, and `crates/openosaka-sim/tests/it/action_table.rs` digests the commands and RNG state of every key: a deliberate script change updates the recorded digest.
- **Session command:** `crates/openosaka-runtime/src/world/session/command.rs` (`Command`), applied by `Session::command` in `world/session.rs`.
- **Session observation of physics and transitions:** `crates/openosaka-runtime/src/world/physics.rs` (`Physics`, `ClothPiece`, `BodyDeviation`; `Session::physics`), shown by MCP `world_state` in `view.rs`.
- **What the actor shows at a pose boundary:** `crates/openosaka-runtime/src/world/transition.rs` (`Transition::present`, `Step`; `KoshiBasis`, `KoshiShift`, `PoseBoundary`), with the node math in `world/visual.rs` (and its children `visual/{quat,hermite,frames}.rs`). `Autonomous::pass` only calls it. A real teleport (a door or teleporter action, `openosaka_sim::registry::Entry::teleports`) that relocates the body (the instance steps more than `RELOCATION_MIN`, or koshi pops out of the room) is a cut for every bone, prop and the instance (presented = authoritative at that update); every other boundary, the bed and the chair included, blends. `present` returns the presented instance and a `BodyEvent` (`openosaka_scene::secondary`): `Glide` while the layer carries the body from where it was to the authoritative pose (smoothing on, the update is no reset of the layer, and the presented instance or a presented bone differs from the authoritative one), `Authoritative` when the presented pose is the authoritative one bit for bit. The scene hands it to its cloth updates through `AuthoritativePose::body`; the dress decides its reset and its carry from the presented pose and this event alone (`DynamicCloth::update_with`), the scene keeps no second, authoritative pose. `transition_audit/` (tier 2, `--ignored`) measures it (pose, garment reach, body deviation) over natural play, the action builders' own queues (`natural-sequence`) and the forced pair matrix; the first two are gated strictly, the forced matrix only for `introduced` and `defect` rows (module docs).
- **MCP tool:** `crates/openosaka-app/src/mcp/server.rs` (the `#[tool]` method), `params.rs` (its parameters), `worker.rs` (the `Request` variant and `handle`), `view.rs` (the JSON shape).
- **Scene draw or shader family:** `ShaderFamily` in `crates/openosaka-scene/src/scene/prepared.rs`; shaders in `crates/openosaka-render/src/shaders/scene.wgsl`; pipelines in `crates/openosaka-render/src/pipelines.rs`; per-draw constants in `crates/openosaka-render/src/constants.rs`.
- **Wallpaper scheduling:** pass side in `crates/openosaka-runtime/src/world/passes.rs` and `world/shared.rs`; the pause policy in `crates/openosaka-wallpaper/src/pause.rs` and the power state in `crates/openosaka-runtime/src/power.rs`; Linux presenter in `crates/openosaka-wallpaper/src/linux.rs` and `linux/{wall,idle}.rs`; the pacer (`Pacer`, the nominal frame grid of a frame cap, shared by the window and both wallpaper frontends) in `crates/openosaka-runtime/src/pacer.rs`; Windows in `crates/openosaka-wallpaper/src/windows/app.rs`.

## Testing

[AGENTS.md](AGENTS.md) defines the test tiers and the commands to run them. Tier 1 needs no local files. Tier 2 tests are
`#[ignore]`d and need local data, given through environment variables:

- `OPENOSAKA_CONTENT`: the imported content directory (`<content>/base`). Read by unit-test helpers in `openosaka-scene`, `openosaka-sim`, `openosaka-render`, `openosaka-runtime`, and by `openosaka-app`, `openosaka-audio` and `openosaka-content` tests.
- `OPENOSAKA_ORIGINAL`: the original game directory, read-only. Used by `openosaka-import`'s tests and by tests that load `tsu_han.dat`.
- `OPENOSAKA_RUNTIME`: the local fixture tree (source fixtures, frozen references). Read only; tests never regenerate it.
- `OPENOSAKA_REVERSE`: reverse-engineering evidence (the `verification/<name>.json` receipts and captures). Read only by `openosaka-sim` tests (`tests/it/common.rs`, `ending_draws.rs`, `shopping.rs`, `sound_cues.rs`, `tv_overlay.rs`).

The scratch directories and the four readers live in `crates/openosaka-testkit` (`Scratch`, `content()`, `original()`, `runtime()`, `reverse()`, `fixture_root`): a test never reads those variables itself. A missing variable or path fails naming it.

Test locations: `crates/openosaka-runtime/tests/it/session.rs` and `session_debug.rs` (the `Session` driver), `visual_physics.rs` (dress, body and blend through the `Session`: tier 2, compared with the same run with the modern presentation off),
`crates/openosaka-runtime/tests/it/presented_frames.rs` (the frames and blends a presenter draws repeat exactly for a seed and a reused blend scene equals a fresh one: runs of this build compared with each other, nothing recorded), `content_cutover_parity.rs` (the face selector and node visibility of every flow and clip against the observations of the original frozen in `$OPENOSAKA_RUNTIME/content-cutover/reference.json`), `secondary_physics.rs` and its children (the hair and the dress through the `Session`: motion, contacts, the skin, the fit, the contract of the setting), `crates/openosaka-app/tests/it/mods_end_to_end.rs` (mods on the imported base), and `crates/openosaka-app/tests/it/mcp.rs` (MCP end to end). The two audits are library entry points (`openosaka_runtime::audit`: option structs, `transition_audit` and `dress_audit` returning the report files and the failed gates, or an `AuditError`) run by `openosaka debug audit transitions|dress` with one flag per knob; two `#[ignore]` tests of the runtime library run them with the default options, `--lib transition_audit -- --ignored` and `--lib dress_audit -- --ignored`: `crates/openosaka-runtime/src/world/transition_audit/` (the discontinuities of the presented pose at animation boundaries, writes `transition-audit.md` and `.json`) and `world/dress_audit/` (what the eye sees of the dress against the body capsules and the skinned body mesh, for `modern`, `modern-nosmooth` and `original`; writes `dress-audit.md` and `.json`).

The one tier-1 gameplay suite is `crates/openosaka-sim/tests/it/synthetic_world.rs`: it writes a synthetic content store (one
clip per registry group, a two-transform OSAKA) to a temp directory and runs the real `Simulation` on it (seeded
determinism, clock, debug setters, shop purchase, ending start). The `Session` world cannot be built that way: it loads 40
models and 232 textures with source-specific node, geometry and texture names, so everything that needs a `Session`
(command validation, MCP tools) is tier 2.

Compiled-out requests are tier 1 and run only in the builds that leave the feature out: `world/build.rs` (`audio=on`) as a
`--lib` unit test, and `crates/openosaka-app/tests/it/compiled_out.rs` (`import`, `mods`, `debug`, `window`, `wallpaper`) as one
test per feature (a build with `debug` but without `window` also refuses the reference tool). CI's `features` job runs them with
`cargo test -p openosaka-runtime --no-default-features --lib` and
`cargo test -p openosaka-app --no-default-features --test it compiled_out::`.
