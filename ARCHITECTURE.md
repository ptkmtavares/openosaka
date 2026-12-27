# Architecture

## Bird's-eye view

OpenOsaka reimplements *Ayumu Kasuga's Mail Order Life* in Rust. The simulation owns gameplay;
modern pacing, interpolation, lighting and secondary physics change presentation, not the authoritative game state.

`openosaka import` is the only route from the original corpus to the game. It converts assets to GLB, KTX2 and Ogg
Opus under `<content>/base`; `openosaka mod add|build` converts mod sources separately under `mods/.built/<id>`.
`ContentStore` resolves the base plus fresh built layers. The runtime builds a simulation and a scene from that store;
the app and wallpaper drive it, and wgpu renders only the prepared scene.

Vocabulary: [GLOSSARY.md](GLOSSARY.md). Repository and gameplay approval rules: [AGENTS.md](AGENTS.md).

## Crate map

Arrows point from a crate to its workspace dependencies (runtime edges only). Dashed edges are feature-gated.

```mermaid
graph TD
    app --> config & content & rules & runtime & sim
    app -. import .-> import
    app -. window .-> desktop & input & menu & render & scene
    app -. wizard .-> desktop
    app -. debug .-> scene
    wallpaper --> config & content & desktop & input & render & runtime & scene
    input --> config & render & runtime
    menu --> config & content
    config --> core
    runtime --> config & content & core & rules & scene & sim
    runtime -. audio .-> audio
    render --> config & content & scene
    audio --> content
    import --> content & core & rules & sim
    scene --> content & core & rules
    sim --> content & core & rules
    rules --> content
    content --> core
```

| Crate (`openosaka-…`) | Owns | Must not depend on |
|---|---|---|
| `core` | Checked bytes, scalar source math, curves, file I/O and stack formatting | Other workspace crates |
| `content` | Asset types, native saves, resource layering and shared GLB, texture and sound readers | Importer, platform, GPU or audio I/O |
| `rules` | The sandboxed Luau VM, the data stage that declares prototypes in it, the layers of gameplay, the rules that carry functions (gates, choices, replacements, action scripts) and the plain tables the built-in rules declare (items, registry, wardrobe, sound cues, the shop's and the ending's timing, the scene's asset catalogs and model roles, the overlay lighting, the settings menu's layout, the world's lighting) | Workspace crates other than `content`, simulation, scene or platform code |
| `config` | Settings, shared CLI arguments and user paths | Workspace crates other than `core` |
| `desktop` | Branded icon decoding, native tray menus, native file and message dialogs and Windows executable handoff | Simulation, runtime or renderer |
| `sim` | Gameplay state, action dispatch, RNG, economy and the game clock | Scene, runtime, importer, or platform and presentation code |
| `scene` | Animation, camera, overlays, secondary physics and immutable presentation snapshots | Simulation, runtime, importer or GPU/windowing |
| `audio` | Content sound loading and playback, through a device or pulled by a recording | Simulation, scene, runtime or importer |
| `render` | GPU devices, resources, shaders and presentation targets | Simulation, runtime or importer |
| `input` | What the pointer events of every frontend become in the game's input: one set of press, drag, wheel and lost-pointer rules over neutral types | Simulation, importer, windowing or platform code |
| `menu` | The OpenOsaka in-game menu: its state, rules and egui drawing, and the window input it reads | Simulation, runtime, renderer or importer |
| `runtime` | World composition, pass scheduling, session commands, persistence, records and audits | Importer, renderer or frontend crates |
| `import` | Original file parsers, import conversions and mod builds | Runtime, renderer, platform code or scene at runtime |
| `app` | Public CLI, gameplay window, headless runs and debug adapter | Wallpaper as a library; it launches the executable |
| `wallpaper` | Linux Wayland, Linux X11 and Windows wallpaper event loops | Importer or app code |
| `testkit` | Integration fixtures and disposable test directories | Production dependencies |
| `tidy` | Workspace policy tests, including the allowed dependency graph | Other workspace crates |

## Code map

Paths in this table are relative to each crate's `src/`, except for `tidy`.

| Crate | Modules by responsibility |
|---|---|
| `core` | `bytes`, `curve`, `fs`, `math`, `text` |
| `content` | `store`, `layers` (resource resolution); `model`, `anim`, `texture`, `sound`, `ui`, `vertex`, `cue` (assets); `contract`, `physics`, `patch` (validation and overlays); `save`, `native_save`, `error` |
| `rules` | `vm` (the sandbox, the budgets and the error type), `stage` (the data stage: `data:extend`, `data:modify`, `data:remove`, and the order of the prototypes), `registry` (the prototype types, which reader owns each, and the documentation of the types open to mods), `reference` (the reference page and the Luau definitions, written from the registry), `dump` (the prototypes of a ruleset and the difference between two), `assets` (the scene nodes, textures, models and clip groups a mod's prototypes name, checked against the content), `read` (strict readers of a prototype's fields), `layer`, `ruleset` (`Ruleset`: the rules of a session as a value, with or without the files of mods), `resolve` (the rules of the mods a content store applies, leaving out the mods whose rules do not load), `declared` (`Rules`: the gates, choices, replacements, action scripts and command names the files of `rules/` declare, with the functions they carry), `tables` (the plain prototypes the same files declare) |
| `config` | `keys` (the registry: `keys/` has one module per settings section), `scope` (which frontend reads a key, and where its value is stated), `defaults`, `options`, `settings` (the resolved settings of one frontend and the parser), `sections` (the grouped `window`, `game`, `audio`, `wallpaper`, `debug`, `graphics`, `color`, `frame`, `drag` and `controls` structs of `Settings`), `binding` (keys, buttons, the wheel and modifiers a control names), `paths`, `write`, `cli`, `error` |
| `desktop` | `lib` (icon), `tray` (Linux StatusNotifierItem and Windows notification area), `dialogs` (native file dialogs, message boxes and progress window), `handoff` (companion executable), `windows_error` (Windows error dialogs) |
| `sim` | `simulation`, `scheduler`, `world` (updates); `actor`, `clothing`, `root`, `walk`, `predicate` (actor state); `controller`, `registry`, `action`, `callbacks` (dispatch); `script`, `choice` (the run stage of the rules of `openosaka-rules`: the facts a choice's functions read, the commands a script queues, and the weighted picks over them), `tables` (the plain tables of `openosaka-rules` as the simulation uses them); `shop`, `supplier`, `items`, `ending`, `sound`, `audio_event`, `original` |
| `scene` | `scene` (assembly and preparation), `animation`, `camera`, `overlay`, `physics`, `debug` (reference replay), `error` |
| `audio` | `content` (cue/music loading), `pcm` (members as sources), `output` (device or pulled), `menu`, `pulse`, `voice` |
| `render` | `context`, `pool`, `presenter`; `frame`, `stage`, `group`, `readback`; `draws`, `layout`, `constants`, `pipelines`, `splash`, `cutout` (the see-through window cut); `resources`, `transcode`, `uploads`, `validate` |
| `runtime` | `world` (build, shared mailbox, passes, transitions, session); `pacer`, `background`, `power`, `allocator`; `persistence`, `journal`, `build_info`, `debug` (transition, dress and fit audits) |
| `import` | `original`, `source` (corpus readers); `game_source` (the game as a folder), `game`, `progress`, `manifest`, `write`, `error`; `model`, `vertex`, `anim`, `texture`, `sound`, `wav`, `ui`, `legacy_save` (conversion); `modpack` |
| `app` | `cli`, `config_cmd`, `doctor`, `report`, `import`, `open` (`openosaka PATH...`: the game, a mod or a saved game by what is in the path), `wizard` (the guided setup: native dialogs choose the folder of the original game and import it), `mods`; `simulate` (headless and window); `cursor`, `menu`, `shape`, `png`, `ppm`; `debug` including the always-parsed `debug/args.rs` |
| `input` | `router` (which input a key or button is, for the window and the wallpaper), `notches` (wheel fractions), `mouse` (the whole mouse of a surface frontend) |
| `menu` | `model` (state, actions and rules), `catalog` (what each setting is called and which widget it takes), `view` (egui drawing), `motion` (tweens), `input` (window events and the clipboard), `panel_keys` (the back, peek and search keys), `capture` (waiting for a key binding), `host` (the requests and replies the app answers), `fonts`, `tokens` |
| `wallpaper` | `cli`; `presentation` (the wallpaper itself, the same on every window system: outputs, pause, frame cap, settings, mouse, tray); `backend` (one adapter per window system: `wayland`, `x11`, `windows`, with `winit_loop` for the last two, `unix` for the Linux ones and `pulse` for other programs' sound on Linux) |
| `testkit` | `fixtures`, `scratch` |
| `tidy` | `tests/it/{graph,layout,fixtures,errors,names,scan,support}.rs` |

## Runtime threads and data flow

```mermaid
sequenceDiagram
    participant F as Frontend event loop
    participant S as Shared mailbox
    participant W as Engine pass thread
    participant G as Presenter and GPU
    F->>S: publish input, pause and present deadline
    W->>S: read control state
    W->>W: advance due callbacks, prepare scene when needed
    W->>S: publish Frame, send Wake::Pass
    F->>S: take latest frame
    F->>G: draw and present
    F->>S: finish with normal or fatal verdict
    W->>W: finalize only on normal end
```

- Modern pacing launches `openosaka_runtime::spawn_passes` in the app and both wallpaper frontends. The world is built
  on its owner thread; the frontend only consumes published `Frame`s. The saves the updates ask for are written by a
  thread of that run, so a busy disk does not stop the game; the save at the end waits for them. Original pacing runs
  the world on the app event loop, saves there, and advances one callback per presented frame.
- `Session::with` is the scoped, caller-paced driver. `step` advances time, `command` applies inputs, and
  `state`, `drain_events`, `physics` and `frame` observe the same world. The MCP server forwards requests to a single
  owner thread; only JSON-RPC reaches stdout. Replay consumes the recorded inputs and checks its RNG and pose digests.
- Profile saves and session records are separate: [`persistence`](crates/openosaka-runtime/src/persistence.rs) validates
  and publishes the progression of one save; [`saves`](crates/openosaka-runtime/src/saves.rs) manages the named saves of the
  saves directory (a save is a profile folder; renaming or deleting one takes its lock first);
  [`journal`](crates/openosaka-runtime/src/journal.rs) records inputs and checks without driving gameplay.

Policy details live where they run:

- [Frame cadence and hidden batches](crates/openosaka-runtime/src/world/passes.rs),
  [power caps](crates/openosaka-runtime/src/power.rs) and [background scheduling](crates/openosaka-runtime/src/background.rs).
- [Idle output and device lifetime](crates/openosaka-audio/src/output.rs), and
  [wallpaper pause policy](crates/openosaka-wallpaper/src/presentation/pause.rs) and
  [its pause and frame-cap decisions](crates/openosaka-wallpaper/src/presentation/throttle.rs), and
  [which input a key or button is, and what the wallpaper's pointer events become](crates/openosaka-input/src/router.rs).
- [Render scale and UI composition](crates/openosaka-render/src/frame.rs),
  [shared scene targets](crates/openosaka-render/src/group.rs), and
  [compressed texture upload](crates/openosaka-render/src/transcode.rs).

## Invariants

- Same seed, same build, same inputs: same simulation. Registry and action-script order can define gameplay.
- Only the importer reads original assets and legacy saves. At runtime, `ContentStore` uses imported and built
  content only; stale or broken mod layers do not reach the world. If a composed world fails to build,
  `with_world` reports the problem and retries base-only once.
- The rules of a session are a value (`Ruleset`). The runtime builds it from the built-in rules and the rule files of the
  applied mods, leaves out a mod whose rules do not load or name an asset the content lacks, and
  `with_world_recovering` starts the world again without a mod whose rule file a failure while playing names.
- Presentation never feeds interpolated data back into the actor, authoritative camera inputs or save state.
  Core, content, sim and scene have no platform, windowing or GPU dependencies.
- The app and wallpaper share runtime and rendering, not platform window shells. The renderer owns backend policy;
  its [`context`](crates/openosaka-render/src/context.rs) selects Vulkan first and handles platform fallbacks.
- Compile-time features remove heavy dependencies and frontends. Runtime settings select gameplay pacing and
  presentation options. Every CLI command parses in every build; compiled-out requests warn and exit nonzero
  when there is nothing else to run.

## Where visual defects hide

A scene that looks right standing still can fail in these situations. Check the ones a change can reach.

| Situation | What to look at |
|---|---|
| Blend from one clip to the next | Hair and dress keep their motion; shadows keep their shape |
| The actor tied to a prop (chair, Segway, kotatsu) | Hands, seat and prop move together, also while entering and leaving the action |
| Leaving by the door, teleporting, coming back | No trail between the two places; the shadow leaves with the actor |
| Lamp on and off, dusk and dawn | Shadows and colours change without a jump |
| Another window size, aspect ratio or text size | Overlays, menu spacing and anything at the edge of the view |
| High `game.speed` | Cloth, limbs and frame time |
| Window unfocused, covered or clipped | Sound, pause and the first frame after returning |
| Empty and full room, mods that replace the body or the room | Occlusion, clothes, accessories and contacts |

## Where to change X

| Change | Start here |
|---|---|
| Action, need, item, shop or ending | [`sim`](crates/openosaka-sim/src/lib.rs); a change to the original layer needs evidence and approval ([AGENTS.md](AGENTS.md)) |
| Original formats or mod conversion | [`import`](crates/openosaka-import/src/lib.rs); native contracts live in [`content`](crates/openosaka-content/src/lib.rs) |
| Setting or `--set` option | [`config::keys`](crates/openosaka-config/src/keys.rs), one module per section in `keys/`; use the shared settings CLI arguments |
| Preset (a named group of settings) | [`config::presets`](crates/openosaka-config/src/presets.rs); the built-in `original` is its `ORIGINAL_TEXT`, and `default` is derived from it |
| Menu page, widget or label | [`menu`](crates/openosaka-menu/src/lib.rs): state in `model`, names in `catalog`, drawing in `view`; the app answers its requests |
| Hair, dress or body contacts | [`scene::physics`](crates/openosaka-scene/src/physics.rs) |
| Room shadows | [`render::shadow`](crates/openosaka-render/src/shadow.rs) |
| Room lighting and time of day | [`world.luau`](crates/openosaka-rules/rules/world.luau) for the values, [`sim::world`](crates/openosaka-sim/src/world.rs) for the blend by hour; the lights of mods are [`lights`](crates/openosaka-scene/src/scene/autonomous/lights.rs) in `scene` |
| Sound cue | [`sound.luau`](crates/openosaka-rules/rules/sound.luau) for the game, [`menu_audio`](crates/openosaka-app/src/simulate/window/menu_audio.rs) for the menu; playback in [`audio`](crates/openosaka-audio/src/lib.rs) |
| Gate, choice, item table or action script | the built-in files in [`rules/`](crates/openosaka-rules/rules), read by [`rules`](crates/openosaka-rules/src/lib.rs) |
| Save contents or named saves | [`persistence`](crates/openosaka-runtime/src/persistence.rs) and [`saves`](crates/openosaka-runtime/src/saves.rs) in `runtime`; the format in [`native_save`](crates/openosaka-content/src/native_save.rs) |
| Animation, contact or overlay | [`scene`](crates/openosaka-scene/src/lib.rs); presentation transitions start in [`runtime::world`](crates/openosaka-runtime/src/world.rs) |
| New debug command that changes the world | [`Session::command`](crates/openosaka-runtime/src/world/session.rs), then the [`debug` adapter](crates/openosaka-app/src/debug.rs) |
| Audit or original reference replay | [`runtime::debug`](crates/openosaka-runtime/src/debug.rs) or [`scene::debug`](crates/openosaka-scene/src/debug.rs) |
| Window or wallpaper behavior | [`simulate/window`](crates/openosaka-app/src/simulate/window.rs) or [`wallpaper`](crates/openosaka-wallpaper/src/presentation.rs), with window system code in [`wallpaper::backend`](crates/openosaka-wallpaper/src/backend.rs); GPU work belongs in [`render`](crates/openosaka-render/src/lib.rs) |

Build and test commands: [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md).
