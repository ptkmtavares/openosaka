# What OpenOsaka adds

OpenOsaka plays the original game: the room, the TV shop and the way Osaka lives in it. It exists to bring the game back
on current computers and to let it run as a desktop wallpaper that costs as little as possible. The `original` preset
([Settings](play/Settings.md#presets)) keeps the original's pacing, tables and look, and everything OpenOsaka adds sits on
it. Most additions are settings you can switch off.

## It runs on current computers

- The renderer is built on [wgpu](https://wgpu.rs/). It draws through Vulkan, Direct3D 12 or OpenGL and picks the one
  your machine has, so the game starts on the hardware you own. Without a graphics driver on Windows, it still runs on
  the system's software renderer.
- The window takes any size, follows the monitor's scale factor and fills wider or taller windows, so it looks right on
  modern displays. Touchscreens and trackpads work too.
- The game runs on a fixed clock that does not depend on the frame rate, so it plays the same on a slow or a fast
  display. `game.speed` and the speed presets (`F9`, tray menu) speed it up or slow it down.
- Between visits Osaka keeps her own routine: when you come back, the clock has moved on by the time you were away, so
  the room feels lived in ([Saves](play/Saves.md#osakas-routine-between-visits)).

## A wallpaper that stays out of the way

The [wallpaper](play/Wallpaper.md) runs the same game and renderer behind your windows on Linux (Wayland and X11) and
Windows. A wallpaper is on screen all day, so it is built to cost almost nothing when you cannot see it.

- It stops drawing when you are idle, on battery, in a power-saving mode, when something covers it, and when the session
  is locked. Idle, battery and power saving also free its graphics memory.
- While paused with the sound off, the simulation wakes about once a second, so the processor can sleep.
- Outputs that show the same picture share one drawn scene, so several monitors do not each draw their own copy.
- It asks the system to treat it as background work, so it stays on the efficient cores.
- The mouse works on the visible desktop and never takes a click meant for an application.

## Small on disk and in memory

`openosaka import` converts the original's files once into compact open formats, and the game reads only those. The goal
is a small install and a small footprint in memory, which matters for something that stays open.

- Sound becomes Ogg Opus. The original's sound folder is about 27 MB and the imported one about 2.5 MB. In memory each
  sound is decoded once and shared by every voice that plays it.
- Opaque textures become compressed KTX2, and on a graphics card with BC7 support they stay compressed in graphics
  memory, at a quarter of the size of plain RGBA. Textures that need exact pixels are stored lossless.
- Mipmaps are off by default, which saves about a quarter of the texture memory. Turn them on with `graphics.mipmaps`
  for smoother distant surfaces.
- Models, animations and saves use small, simple layouts: 16-bit indices, animation curves stored as segments, and a
  save of at most 66,344 bytes.

## Light on the GPU, the processor and the battery

- A smaller or lighter picture is one setting away: `graphics.render_scale` draws fewer pixels on a weak GPU, and
  multisampling, FXAA, SMAA and mipmaps stay off until you ask for them.
- Bones are applied on the graphics card and a draw reuses shared buffers, so the processor has less to do per frame.
- The frame cap (`frame.max_fps`) keeps the game from drawing faster than your display needs, and on battery the window
  lowers it further (`frame.battery_fps`) while the game keeps its pace.
- A hidden window builds no frames and sleeps, and sound is muted while hidden, so a game you cannot see does not wake
  your computer.
- The audio stream pauses after silence and the device closes after a while, so an idle game holds no sound device busy.
- The rules and the scene reuse their memory instead of allocating on every update, which keeps the frame time steady
  and gives the system little to clean up.

## The rules are written in Luau

The decisions of the game live in [Luau](https://luau.org/), a dialect of Lua, run by a sandboxed virtual machine. Rust
owns the state, the random numbers and the clock; Luau says what Osaka decides.

- Keeping the rules as readable data makes each one easy to check against the original. Gates and choices name their
  source in the original game, and a rule without one is refused.
- The rules declare the chances of the random draws, the choices and their weights, the action scripts, the items and
  prices, the wardrobe, the shop and ending timing, the lighting and the layout of the settings menu.
- A rule belongs to the original's layer or to OpenOsaka's, which plays only with `game.hidden_content`. That is how the
  `original` preset can stay faithful while the default game adds more.
- The sandbox has only `math`, withholds `math.random`, and limits each call to 2,000,000 instructions and 64 MiB of
  memory. A rule can only draw from the game's own generator, so a game replays exactly, and a broken rule is stopped
  with an error.
- A mod can ship rule files of its own, so a mod can change how the game plays: the draws, the choices, the scripts, the
  items and their models and shop cards, the wardrobe, the shop and ending timing and images, the sound cues, the
  lighting and the clock. The model sets and the model roles are not open to mods.

## Comfort and accessibility

- The menu works from the keyboard (`Tab`, arrow keys, `Enter`, `Space`), and the confirmation for Initialize and Quit
  opens on the safe answer, so a stray `Enter` loses nothing.
- Every control is a binding you can change or turn off, so the game fits your hands and your devices.
- `game.autobuy` buys the shop's offer for you, so playing never needs a click.
- The menu pauses the game, and each motion effect has its own switch (`modern.smooth_transitions`,
  `modern.smooth_lighting`, `modern.smooth_camera`, `modern.interpolation`), so you can calm the picture down.
- Brightness, contrast, saturation, gamma, interface brightness and scale, sharpening and anti-aliasing adapt the picture
  to your eyes and your screen.
- One master volume and an off switch, and a game that goes quiet when hidden.
- Setup uses your system's own dialogs, and the terminal prints plain text, a `fix:` command for each problem and
  `--json` for tools.

## Your progress is protected

A save is days of Osaka's life, so OpenOsaka treats it with care.

- You can keep several named saves, copy one as a backup, and export and import them as files (`openosaka save`).
- A save is never replaced by accident, and one running game owns a save at a time.
- Every write is staged and then published, and the last good save is kept, so an interrupted write cannot leave you
  with half a save. `--recover-backup` restores it.
- Your old `tsu_han.dat` is converted once when you import, so your progress carries over.

## More to see and do

- `game.hidden_content` uses content the original stores and never reaches: Osaka dozes at the kotatsu, wanders, answers
  the doorbell and shows reactions the original never used. The game had more to show.
- Her hair and dress move with her body and the furniture (`modern.secondary_physics`), and animations and lighting blend
  instead of snapping, so she looks alive on a modern display.
- [Mods](modding/Overview.md) replace textures, sounds, models and animations and add room decorations and event sounds,
  so fans can make the room their own. A broken mod is left out with a message and cannot stop the game.
- Presets name a group of settings (`openosaka config preset`), so you can switch between the original's look and yours.

## Setup and help

- The guided setup picks the original game, brings over its save and settings, and imports it with system dialogs, so you
  never need a terminal.
- `openosaka doctor` checks the installation and prints the command that fixes each problem, so most problems end there.
- Every session is recorded in a small journal. `openosaka report` packages it, so a developer can replay your bug
  instead of guessing at it.

## Built to be repeatable and safe

The project is meant to last, so it is built to be checked.

- The same seed, the same build, the same mods and the same inputs give the same result, and the math does not depend on
  your processor ([Compatibility](Compatibility.md#gameplay)). That makes bugs reproducible and replays exact.
- Tests compare the game with behavior captured from the original, so a change cannot quietly alter how it plays.
- The code has no `unwrap` or `panic!` outside tests, `unsafe` blocks state their invariant, and a policy test guards the
  structure of the project. Continuous integration runs on Linux and Windows, and release archives carry checksums and a
  build attestation.
- The importer never modifies your original game, and the game reads only imported content.
- A mod is checked before the game sees it, and its size, names and archive structure are limited
  ([Limits and safety](modding/Limits-and-Safety.md)).

For the reasons behind the project, read [Why OpenOsaka exists](About.md).
