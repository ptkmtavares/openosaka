# Asset recipes

Make a texture, animate a joint, bind a sound, or place a decoration. Keep the files in a source folder; OpenOsaka converts them when you install or build the mod.

## Use a test mods directory

Run the commands from a separate working directory and create an empty file named `recipe-settings.toml` there. Keep your imported content where it is. Add `--content <DIR>` to the commands if the game needs the path to your imported content. Use the same settings and mods directory for each command.

For a source folder you create by hand, put this `mod.toml` at its root. Use the ID and display name for your recipe.

```toml
api = 5
id = "ink-shadow"
name = "Ink shadow"
version = "0.1.0"
```

Check and install that folder as follows. For the other recipes, substitute their source folder and ZIP name.

```sh
openosaka mod build --config recipe-settings.toml --set paths.mods=./recipe-mods --check ./ink-shadow --pack ./ink-shadow.zip
openosaka mod add --config recipe-settings.toml --set paths.mods=./recipe-mods ./ink-shadow.zip
openosaka mod list --config recipe-settings.toml --set paths.mods=./recipe-mods
```

Use a fresh ZIP output path after an edit. Run `mod update` with that ZIP instead of `mod add` once the ID is installed. Restart the game to see the change. For a private test run with no writes to a save, use:

```sh
openosaka play --config recipe-settings.toml --set paths.mods=./recipe-mods --persistence off
```

## Draw a texture and use it on a model

1. In an image editor, draw a soft purple spot on a transparent background. Export an RGBA PNG at `ink-shadow/textures/INK_SHADOW.png`. Make the edge fully transparent so the floor shows through.
2. Run `openosaka mod targets --model OSAKA` with the same content and test settings. Find the material `maruKage_m0`, the round shadow under Osaka. Write `ink-shadow/models/OSAKA.materials.toml`:

```toml
[[material]]
name = "maruKage_m0"
texture = "textures/INK_SHADOW"
```

3. Check, pack and install the mod. In `mod list`, look for `textures/INK_SHADOW` and the material patch. Start the game and look under Osaka's feet. If the texture is listed but nothing changes, check that the patch targets the material and has not been discarded by a later whole-model replacement.

To replace a texture directly, find its logical name in `<content>/base/content.toml` and use the same name for your PNG. A direct replacement needs no material patch. For example, `textures/OSAKA_FACE_1.png` replaces the stock image used by face slot 1 unless a rule remaps it. See [Textures and UI](Textures-and-UI.md) for masks, cursors and image conversion.

## Animate a joint and register an action

Use a one-second head nod to learn the path from a keyframe to a playable action. It drives one joint; it is not a full-body pose.

1. Create `head-nod/mod.toml` using the manifest above with `id = "head-nod"` and `name = "Head nod"`.
2. In your animation editor, create one animated node named `head` to match the actor joint. In Blender you can use an Empty. Key its local rotation at the start, halfway through and at the end: neutral, a small forward nod, neutral. Keep the translation and scale unkeyed. Export just that node and one animation in glTF Binary format as `head-nod/anims/head-nod--nod.glb`. Use linear interpolation. See [glTF animation conversion](Animations.md#converting-a-gltf-animation) for the supported channels and times.
3. Write `head-nod/rules/nod.luau`:

```lua
data:extend {
  { type = "action", name = "head-nod:nod", kind = "clip", group = "head-nod--nod", zero_root = false },
}
```

4. Check and install the folder or ZIP. `mod list` should show `anims/head-nod--nod` without `(replaces base)` and `+ action` for `head-nod:nod`. This registers the clip for playback; it does not change what Osaka picks on her own.
5. With a debug-enabled build, save these two lines as `try-nod.jsonl` outside the mod:

```jsonl
{"tool":"set_autonomy","args":{"enabled":false}}
{"tool":"force_action","args":{"action":"head-nod:nod","params":["1000t"],"timing":"now"}}
```

```sh
openosaka debug capture --config recipe-settings.toml --set paths.mods=./recipe-mods --seed 7 --scenario try-nod.jsonl --at 2,30,55 --out ./nod-frames --sheet
```

Compare the middle frame with the early and late ones. If the action starts but the pose is static, check the exported node name and whether the GLB contains rotation keys. For an autonomous trigger, follow [Rule recipes](Rule-Recipes.md#give-osaka-a-branch-of-her-own). For exact face or visibility tracks, see [Animations](Animations.md#openosaka_scalar_tracks).

## Make an effect and play it on an event

```sh
openosaka mod init --config recipe-settings.toml --set paths.mods=./recipe-mods stand-tap ./stand-tap --template sound-event
```

The starter includes a short tone at `stand-tap/sounds/openosaka-mod/stand-tap/tap.wav` and a rule in
`stand-tap/rules/sound.luau`:

```lua
data:extend {
  { type = "audio_event", name = "stand-tap:tap", sound = "openosaka-mod/stand-tap/tap",
    trigger = "action-start", action = "stand" },
}
```

1. Record or synthesize a short sound and export it as PCM WAV. Replace `tap.wav` with your file, keeping the name. This binding plays the effect when the `stand` action starts.
2. Check and install the package. To trigger it without waiting for Osaka's autonomous choices, copy the scenario from the animation recipe and set `action` to `stand`. Save as `try-tap.jsonl`.

```sh
openosaka debug trace --config recipe-settings.toml --set paths.mods=./recipe-mods --seed 7 --scenario try-tap.jsonl --updates 10 --with events --out ./tap-trace.jsonl
```

3. Find the `mod_sound` event for `stand-tap:tap` in the trace. Start the game with sound on and listen when she stands to check the sound itself.

For a stock sound replacement, export under that sound's logical name in `sounds/` and omit the event binding. For a sound explicitly queued by a Luau script, use a named [audio event](Rules.md#actions-faces-and-audio-events). [Sounds](Sounds.md) lists the formats and selectors.

## See what a mod adds

With a debug-enabled build, one command draws an action, a script or an item with the installed mods. Osaka stands on
open floor facing a camera that does not move:

```sh
openosaka debug preview --action head-nod:nod --duration 1000 --config recipe-settings.toml --set paths.mods=./recipe-mods --out ./nod-preview
```

`sheet.png` holds the frames side by side, each numbered with its update after the start and cut to the space she moved
through. `sheet.json` names the frames and the mods that applied or were left out, and `frames/` keeps every frame
whole.

- `--script KEY` draws a script of the rules, walks included.
- `--item KEY` puts an accessory or clothes on her and turns her to four sides, numbered in degrees. For a room object
  it draws the room without it and with it, cut to what changes.
- `--face LIST` holds faces on her as she stands, one cell each, numbered with the face's number: numbers or rules names
  separated by commas, or `all` for every face the rules declare, a mod's included. The cells are close-ups of her head
  unless `--whole` or `--close` says otherwise.
- `--close head` or `--close feet` cuts every cell to her head or her feet, follows them from frame to frame and enlarges
  the cell. The cut follows the body the content draws, so a replaced body is framed too. Long hair below the chin is
  left out of the head.
- `--grant KEY` gives her an item first; repeat it for more than one. A script that uses a room item shows nothing of it
  without this.
- `--count N` or `--frames 1,30,60` chooses the frames, `--turn DEG` turns her away from the camera, `--at X,Z` stands
  her elsewhere and `--whole` keeps the whole picture. `openosaka debug preview --help` lists the rest.

For something she holds, look at her hands in frames from the take to the put-back, from the side as well: a contact
sheet of the whole room is too small to show a thing floating beside her fingers.

## Find jumps and flashing faces

A pose that snaps, a thing that appears a frame early or a face that shows for one update is easy to miss at full speed.
`openosaka debug audit jumps` plays a scene one update at a time, without a window, and lists them. With the
[tanuki leaf](Example-Mods.md#tanuki-leaf) installed in `recipe-mods`:

```sh
openosaka debug audit jumps --script tanuki-leaf:monkey --grant tanukiLeaf --config recipe-settings.toml --set paths.mods=./recipe-mods --out ./jumps
```

It takes `--script KEY`, `--action NAME` (with `--duration MS`) or `--scenario FILE`, and writes `jumps-audit.md`,
`jumps-audit.json` and two pictures for each line, the update before and the one after:

```text
| update | kind | action | frame | amount | where | before | after |
| 539 | cut: accessory | - | - | 5.1, around 0.2 | 256,144,64,48 | u539-before.png | u539-after.png |
```

- `jump`: a square of the picture changed much more in one update than in the updates around it. `amount` is how much,
  then how much that square changed around it. `where` is the square: `x, y, width, height` of the pictures. A move of
  fewer than 4 pixels, and one that goes on for three updates or more, is not a jump.
- `face`: a face that shows for one or two updates only, too short to be read.
- `cut`: a change that is meant, with its reason: a teleport, a speech balloon, a screen effect, the room light, the TV
  shop, the ending, her clothes, an accessory or an item. These do not count.

The command exits with status 1 when it finds a jump or a flashing face. Not every jump is the fault of your mod: the
game itself turns her at once when a walk begins. Look at the two pictures. The camera follows her, so a part of her
that vanishes can go unnoticed; `--option automatic_camera=false` holds the camera still.

## Turn a check into a test

A scenario is a file with one call per line. A line may also say what the call must answer: `expect` names fields of
the game's state, and `expect_event` names fields of one of the events the call reports (`world_step` and
`events_drain` report events). Save this as `test-tap.jsonl` to fail if the tap stops playing:

```jsonl
{"tool":"world_start","args":{"seed":7}}
{"tool":"set_autonomy","args":{"enabled":false}}
{"tool":"force_action","args":{"action":"stand","params":["500t"],"timing":"now"}}
{"tool":"world_step","args":{"passes":10},"expect":{"action":"stand"},"expect_event":{"kind":"mod_sound","detail":{"binding":"stand-tap:tap"}}}
```

```sh
openosaka debug run test-tap.jsonl --config recipe-settings.toml --set paths.mods=./recipe-mods
```

The run stops at the first call that is refused or does not meet its expectations, prints what it expected and what it
got, and exits with a non-zero status. Only the fields you name are compared. An array must hold every element you list,
so `"expect":{"items":["milk"]}` passes when Osaka owns milk and more; `[]` requires an empty array. The `list_*` calls
and `events_drain` answer a list, so their `expect` is a list too: `"expect":[{"key":"milk"}]` of `list_items` passes
when one of the items has that key.
`openosaka debug tools` lists the calls and their arguments.

The same file plays in the game's window, with sound, to watch what the test checks:

```sh
openosaka play --scenario test-tap.jsonl --loop --config recipe-settings.toml --set paths.mods=./recipe-mods
```

A `world_step` of N passes lets the window play N updates before the next call, so give the last one enough time to
watch: 180 passes are three seconds. `--loop` runs the calls after `world_start` again each time they end; without it
the game goes on by itself after the last call. The first call must be `world_start`, which also picks the seed, the
time of day and the canvas; the window saves nothing unless it names a `profile`. Calls that draw or list, such as
`frame_capture`, are left out, and a call that is refused or misses its expectations closes the window with an error.

## Film a scene

`openosaka debug record` films a script, an action or a scenario with its sound. It draws one picture for every update
of the game, 60 a second, and mixes the game's own sound to the same length, so the film is exact however long your
machine takes to draw it. Film the tap of the recipe above, or the action it is bound to:

```sh
openosaka debug record --action stand --out stand.mp4 --config recipe-settings.toml --set paths.mods=./recipe-mods
openosaka debug record --scenario test-tap.jsonl --updates 180 --out tap.mkv --config recipe-settings.toml --set paths.mods=./recipe-mods
```

- `--action NAME` and `--script KEY` stand her up, switch her own choices off and film until she is idle again.
  `--grant KEY` gives her an item first and `--seed N` picks the world.
- `--scenario FILE` films every update its `world_step` calls run, with the rules of `play --scenario` above.
- `--updates N` films that many updates, stepping on after the script, action or scenario ends: 180 are three seconds.
  `--skip N` leaves the first N updates out; the world and the sound still run through them.
- `--size 1280x720` sets the size of the picture, 1920x1080 by default. The room fills it as `display.fit` says, and the
  graphics, sound volume and `audio.enabled` settings apply.

With [`ffmpeg`](https://ffmpeg.org) on your `PATH`, `--out` names an `.mp4`, `.mkv` or `.webm` film, and both sides of
`--size` must be even. When `--out` names a folder, you get `frame-000001.png` onwards and `sound.wav` (48 kHz
stereo, 800 samples a picture) there; without `ffmpeg`, `--out tap.mkv` writes them to the folder `tap`. `record` does
not overwrite a film or the pictures of an earlier one.

## Place a decoration

```sh
openosaka mod init --config recipe-settings.toml --set paths.mods=./recipe-mods room-marker ./room-marker --template decor
```

Check and install `room-marker` once before changing it. Move the marker by editing `position` in `room-marker/decor/marker.toml`. Replace its paired GLB under `models/openosaka-mod/room-marker/decor/` with a rigid model of your own. If you keep its clips, preserve the node names they animate. To make a static decoration, remove `cycle_ticks` and the `[[animations]]` entries and omit the unused clips. Rebuild and check the placement in the room. To show it only at some hours, or while she owns something, give it a [condition](Mod-Layout.md#room-decorations). Use a [room item](Rules.md#items-clothes-the-shop-and-the-ending) instead if she should buy it in the shop.
