# Animations

An animation mod changes how the actor or an object moves. For example, `anims/osakaWalk04.glb` replaces the walk
animation named `osakaWalk04`.

An animation clip is one recorded movement, such as a walk or a pose. A clip is made of tracks. Each track drives one
value, such as the x position of a node, over time. glTF is an open 3D file format that animation tools export, and a
GLB is glTF in a single file.

The file is `anims/<GROUP>.glb` or `anims/<GROUP>.json`. With the name of a base clip it replaces that clip; list
`<content>/base/anims/` for those names. A replacement can differ in ASCII case and keeps the base spelling. With a
distinct name it supplies a clip that [a Luau action](Rules.md#actions-faces-and-audio-events) can play without
replacing a base clip; the action must use the clip's exact spelling. `anims/` takes `.glb` and `.json` files.

There are three ways to provide one:

1. A glTF animation with standard `translation`, `rotation` and `scale` channels. This is what an animation tool exports.
   `mod build` converts its key times from seconds to frames at 60 Hz. Most mods use this.
2. A file that already carries `OPENOSAKA_scalar_tracks`, the format the game reads. Its times are already in frames;
   `mod build` validates it and copies it as it is, without converting its times. It is the only way to drive things a
   glTF channel cannot express (see below).
3. A [JSON clip file](#editing-a-clip-as-json) of keys and poses, which becomes the second kind. It needs no animation
   tool, and it can start from a clip of the game.

Imported base clips also contain glTF preview channels in seconds. If your imported base content was made by an earlier
version, reimport it to regenerate the previews, and rebuild glTF animation mods so their key times are converted to frames.

## Converting a glTF animation

The input file must have exactly one animation. Every channel targets a node by name. A node is a named item of a model,
such as a bone.

Animations bind to the nodes of whatever model has a node with that name when the game runs. A node that exists in the file
but not in the model is accepted and does nothing; `mod build` warns when no model has a node of that name.

What is accepted:

- paths `translation`, `rotation` and `scale`; interpolation `LINEAR` (default) or `STEP`;
- keys with non-negative, strictly increasing times in seconds and finite values; all key accessors `FLOAT` (normalized
  integers are not supported), not sparse, in buffer 0 (the BIN chunk of the `.glb`);
- named nodes: two different animated nodes with the same name, or two channels for the same node and path, are refused;
- the clip period is the largest key time, and it must be greater than zero. After conversion to 60 Hz frames, clips used by
  an action must have a period of at least 1 frame and less than 2 147 483 648 frames; this is checked when the world is built.

What is refused, with a message that names the channel: `CUBICSPLINE` interpolation, a `weights` channel (morph targets) or any
other path, sparse accessors, a zero-length quaternion, key times that do not increase, values that are not finite, an
animation with no channels, a file with more than one animation, a file with no animation at all, and a node that has no name.
Key times that overflow or become equal when converted to frames are also refused; move the keys farther apart.

### It is an approximation

The game holds a rotation as three Euler angles in radians (composed `Rz · Ry · Rx`) and interpolates each linearly. glTF
interpolates a quaternion instead (a different way of writing a rotation), so the two do not match exactly.

The converter therefore resamples every rotation channel until the converted rotation is within 0.05 degrees of the one in
the file (it aims a little under it: 0.04 degrees), subdividing each interval where the error is worst. It limits a curve to
16 384 segments per component and refuses the file when a rotation needs more ("smooth or simplify the curve").

Translation and scale are linear in both worlds and are copied as they are.

Other details of the conversion:

- Only the components of the channels the file has become tracks (translation 0-2, rotation 3-5, scale 6-8). The target model
  keeps its own value for the components you do not animate; nothing is pinned to a rest pose.
- Before the first key and after the last one the value is held, so every curve covers the whole period.
- `STEP` holds a value and then jumps; the jump is written as a very short ramp (1/1000 of the interval) that ends on the next key.
- Limits on the work: at most 2^20 keys per accessor and 4 Mi keys in a file.

A converted clip drives joints correctly because `mod build` looks up, for each animated node name, whether the base models have
a plain node or a skin joint of that name and writes the matching `target_type` (4 or 11). A name no base model has is written as
a plain node.

## Editing a clip as JSON

A clip file is JSON. Saved as `anims/<Clip>.json` in a mod, it is compiled by `mod build` (and so by `mod add`) into the
clip `<Clip>`. To change a clip of the game, write it out and edit it under a new name:

```sh
openosaka mod clip dump osakaStand01 my-mod/anims/myStand.json
```

The file is compiled with what its mod brings: the elements of its props, the nodes of its models and
[rig patches](Rig-Patches.md), its sounds and the places of its `places.toml`. `mod clip compile` turns the same file
into a GLB without building the mod:

```sh
openosaka mod clip compile my-mod/stand.json my-mod/anims/myStand.glb
```

The output's name is the clip's name, and compiling again overwrites it. It reads the mod's own names only when the
output is in the mod's `anims/`. Keep one of `anims/<Clip>.json` and `anims/<Clip>.glb`, not both.

To pose her from a few numbers, give only what moves and take the rest from a frame of a clip with `base`:

```json
{ "period": 180, "base": "osakaStand01@0",
  "nodes": {
    "spine1": { "rx": [[0, -1], [50, -1], [80, -12], [95, 22], [120, 22], [150, -1]] },
    "head":   { "rx": [[0, 0], [50, 0], [80, -22], [95, 28], [120, 25], [150, 0]] } },
  "textures": { "osaka_face": { "face": [[0, 1], [50, 1], [50, 4], [80, 4], [80, 8], [95, 8], [95, 3], [125, 3], [125, 1]] } } }
```

This file is a sneeze: she leans back, snaps forward with her eyes squeezed shut and straightens up. A positive `rx` on
her head or spine bends it forward.

| Key | Meaning |
|---|---|
| `period` | Length in frames at 60 Hz |
| `base` | `"<clip>@<frame>"`: every value of that clip the file does not give, held at that frame |
| `ease` | [How a value travels](#easing) between two keys when a key does not say: `linear` unless given |
| `nodes` | By node name: `tx` `ty` `tz`, `rx` `ry` `rz` in degrees, `sx` `sy` `sz`, `visible` (0 hides) |
| `textures` | By texture name: `face` (the [face selector](#the-osaka_face-selector)) and `tu` `tv` `rw` `su` `sv` |
| `materials` | By material name: `alpha` |
| `poses`, `body` | [Named poses](#poses) and when she takes each |
| `root` | [Where she is](#moving-through-the-room) in the room |
| `hands`, `feet` | [Targets for her wrists](#hands-and-feet), and ankles that stay on the floor |
| `mouth` | [Her mouth](#mouth), moved by a voice |
| `effects` | [Bursts of particles](Shapes-and-Particles.md#bursts), such as confetti or smoke |

A value of `nodes`, `textures` and `materials` is a number held for the whole period, or a list of `[frame, value]`
keys. Before the first key and after the last it is held; two keys on one frame make it jump there. A face is a number,
so two different faces on two frames would pass through the ones between: write `[[0, 1], [50, 1], [50, 4]]` to switch
from face 1 to face 4 at frame 50.

Node values are in the units of the clips of the game. A position of one of her joints is in rig units, 16.66 room units
each, and is the whole position, not an offset: `osakaStand01` has her hips, `koshi`, at `ty` 4.37.

Compiling warns about a node neither a model nor a prop's `element` has, in the game's content with the installed mods
and in the mod itself. A dump of a base clip can warn too: the game's clips carry some curves for nodes its models do
not have.

### Easing

A key can name how the value travels from the key before it: `[frame, value, "smooth"]`. The top-level `ease` sets it
for the keys that do not. It applies to the keys of `nodes`, `textures`, `materials`, `body`, `root` and `hands`.

| Ease | The value |
|---|---|
| `linear` | moves at a steady rate |
| `smooth` | starts and stops gently |
| `in` | starts gently |
| `out` | stops gently |
| `hold` | stays as it was, then jumps at the key |

The game interpolates linearly, so an eased passage becomes several linear segments, within 0.2 degrees for an angle and
0.05 room units for a position at every frame.

### Numbers from places

Any number of a clip file can be a string that names a number of the mod's `places.toml`: `"tree.x"`, `"tree.y"`,
`"tree.z"` or `"tree.heading"`. The file names spots of the room, in room units and degrees:

```toml
[tree]
position = [40, 0, 90]
heading = 90
```

### Poses

`poses` names poses and `body` says when she takes each, as `[frame, pose]` keys:

```json
{ "period": 120, "base": "osakaStand01@0",
  "poses": { "bow": { "spine1": { "rx": 30 }, "spine2": { "rx": 15 } } },
  "body": [[0, "stand"], [40, "bow", "smooth"], [80, "bow"], [120, "stand", "smooth"]] }
```

A pose is one of:

- a table of node values, such as `{ "spine1": { "rx": 30 } }`;
- `"<clip>@<frame>"`, the pose a clip of the content has at that frame;
- `{ "base": "<clip>@<frame>", "nodes": { .. } }`, such a frame with some values changed.

`stand` is the pose of `base`, which `body` needs; a pose takes from it every value it does not give. Every value the
poses change blends from key to key, and an angle turns the shorter way round. A track of `nodes` wins over `body` on the
same value.

### Moving through the room

`root` takes her from spot to spot. A key holds the name of a place or a table of `x`, `y`, `z` (room units) and
`heading` (degrees: 0 faces `+z`, 90 faces `+x`); a value a key leaves out stays as the key before had it, and starts
at 0. The heading turns the shorter way round.

```json
"root": [[0, "door"], [30, "door"], [150, "tree", "smooth"], [200, { "x": 40, "z": 40, "heading": 180 }]]
```

A clip that keeps her on one spot can name it alone: `"root": "tree"`.

`root` writes the position and heading of `osakaRoot` and replaces what `base` or a pose has there. It slides her: add
`"feet": "step"` to have her walk. She goes straight, through furniture if it is in the way.

Play a clip with `root`, `room` targets or places with `zero_root = true`, so its positions are those of the room. The
clip puts her on its first spot at once, so walk her there first (`a.emit("walk", x, z)`). When the next action starts,
she stands where the clip left her.

### Hands and feet

`hands` moves a wrist to a target and bends the arm to get there. Each of `left` and `right` is a list of
`[frame, target]` keys:

```json
"hands": { "left": [[20, null], [40, { "her": [20, 110, 25], "palm": [-1, 0, 0] }, "smooth"], [80, null]] }
```

`null` leaves the hand where the pose has it. Between `null` and a target the hand travels as the key's ease says.
A target is one of:

| Target | The wrist goes to |
|---|---|
| `{ "room": [x, y, z] }` | that point of the room |
| `{ "her": [x, y, z] }` | that point from where she stands, turned with her: `x` to her left, `y` up from the floor, `z` ahead |
| `{ "place": "tree", "offset": [x, y, z] }` | the place, moved by `offset` along the axes of the room |

A target can also give `palm`, the direction the palm faces, and `elbow`, the direction the elbow points (out, down and
back without it). Both are directions of her for a `her` target and of the room for the others. `room` and `place`
targets need `root`, which says where she stands. Her arm is about 38 room units from shoulder to wrist. A target out of
reach gets the arm stretched towards it and a warning with the frame and the distance missed.

`feet` is one of:

- `"planted"`: both ankles stay where the first frame has them while her hips and body move;
- `"step"`: the feet stay down and take turns to follow `root`, 20 frames a step. Her hips lower where a straight leg
  would not reach the floor. Leave her standing for some 30 frames at the end, so the last step lands.

`feet` turns the joints of her legs, so `nodes` cannot set their angles. `hands` and `feet` need `base`.

### Coming from another clip

With `modern.smooth_transitions` on, the game takes her from whatever she was doing to frame 0 of your clip, for your own clips
and for a [replaced Osaka](Replacing-Osaka.md) of other proportions as for the game's own. You draw no lead-in. What helps:

- Start and end on the pose you mean. The blend goes to the first frame of the clip and starts from what she shows last.
- When both poses stand on the floor, her feet step to where the first frame puts them. Put the soles on the floor
  (height 0) in the clip, or the game takes the pose for one that does not stand and blends the joints alone.
- When frame 0 puts her far from where she was, she glides there in under half a second. Queue a `walk` before the clip to
  have her go there, or set `teleports` on the [action](Rules-Reference.md) to cut the picture.

### Mouth

`mouth` opens and closes her mouth with the loudness of a voice:

```json
"mouth": [{ "sound": "hello", "frame": 24, "closed": 5, "half": 10, "open": 1 }]
```

`sound` is a name under `sounds/`, WAV or Opus, of the mod or of the content. `frame` is when it starts. `closed`,
`half` and `open` are [face numbers](#the-osaka_face-selector), the slot of a face of the mod among them. A frame below
15% of the loudest is closed, below 50% half open, else open. No shape lasts less than 4 frames, and the mouth is closed
after the sound. `mouth` sets her face for the whole clip, so `textures` cannot set `osaka_face`'s `face` beside it.

`mouth` does not play the sound. Play it from the rules on the same frame, with an
[event of the action](Rules.md#events-of-an-action).

### A complete example

She comes from the door to a spot by the tree, bows, holds out her hand, says hello and bends her knees. The mod has
four files besides its `mod.toml`: `sounds/hello.wav`, a voice of about a second and a half, and these three.

`places.toml`:

```toml
[door]
position = [-60, 0, 60]

[tree]
position = [40, 0, 90]
heading = 90
```

`anims/greetTree.json`:

```json
{ "period": 340, "base": "osakaStand01@0", "ease": "smooth",
  "poses": {
    "crouch": { "koshi": { "ty": 3.6 }, "spine1": { "rx": 25 } },
    "bow": { "spine1": { "rx": 30 }, "spine2": { "rx": 15 } } },
  "root": [[0, "door"], [20, "door"], [140, "tree"]],
  "feet": "step",
  "body": [[0, "stand"], [150, "stand"], [175, "bow"], [190, "bow"], [215, "stand"],
           [300, "stand"], [320, "crouch"], [340, "stand"]],
  "hands": {
    "right": [[205, null],
              [230, { "place": "tree", "offset": [28, 100, 20], "palm": [0, -1, 0] }],
              [260, { "her": [-30, 115, 25], "palm": [0, 0, 1] }],
              [285, { "her": [-30, 115, 25], "palm": [0, 0, 1] }],
              [310, null]] },
  "mouth": [{ "sound": "hello", "frame": 232, "closed": 5, "half": 10, "open": 1 }],
  "nodes": { "head": { "rz": [[215, 0], [240, 12], [280, 12], [300, 0]] } } }
```

`rules/greet.luau`:

```lua
data:extend {
  { type = "audio_event", name = "greet:hello", sound = "hello", trigger = "manual" },
  -- `mouth` moves her lips; the rules play the sound on the same frame.
  { type = "action", name = "greet:tree", kind = "clip", group = "greetTree", zero_root = true,
    events = { { frame = 232, sound = "greet:hello" } } },
  { type = "script", name = "greet:tree", run = function(a)
    a.emit("walk", places.door.x, places.door.z)
    a.cue("greet:tree")
    a.cue("stand")
  end },
}
```

Install it and draw frames of the clip:

```sh
openosaka mod add greet
openosaka debug preview --action greet:tree --whole --out preview
```

## `OPENOSAKA_scalar_tracks`

This is the format a clip file compiles to and the one a glTF channel cannot express: hiding a node, changing the face
or fading a material. Skip it unless you write GLB files yourself.

The game reads exact curves from the glTF extension `OPENOSAKA_scalar_tracks` at the root of the GLB:

```json
{
  "extensionsUsed": ["OPENOSAKA_scalar_tracks"],
  "extensions": {
    "OPENOSAKA_scalar_tracks": {
      "group": "osakaWalk04",
      "period": 72.0,
      "tracks": [
        { "target": { "node": "osakaRoot" }, "target_type": 4, "component": 0,
          "curve": "osakaRoot.tx", "mode": 0, "segments": 3 }
      ]
    }
  }
}
```

| Key | Meaning |
|---|---|
| `group` | The clip name. It must equal the spelling the game asks for (the base content's), or the file is refused |
| `period` | Length of the clip in frames at 60 Hz; finite and greater than zero. For an action, it must be at least 1 frame and less than 2 147 483 648 frames; this is checked when the world is built. Write every curve so that its segment durations add up to the period |
| `tracks` | A non-empty list |
| `target` | A single-key object: `{"node": name}`, `{"material": name}` or `{"texture": name}` |
| `target_type` | The kind of record the track drives (see the table below) |
| `component` | Which scalar of the target the track drives |
| `curve` | A non-empty name for the curve (any text; it appears in messages) |
| `mode` | Must be `0` |
| `segments` | The index of an accessor of type `VEC3`, component type `FLOAT`, one `(duration, delta, base)` triple per segment |

In the example, `segments` is an accessor index; the buffer, views and accessors are left out.

A segment covers `duration` frames and its value is `base + (t - start) / duration * delta`, where `start` is the sum of the
durations before it. All three numbers must be finite, and a curve needs at least one segment. Extension times are native
frames and are never converted by `mod build`.

For the action, shop and ending groups whose controllers require a common period, `mod build` rejects tracks whose
durations add up to different frame counts. This includes the optional hidden-content action. Decoration clips and
custom groups keep their existing rules.

Pairs of `target_type` and `component` the game drives:

| Target | `target_type` | `component` | Drives |
|---|---|---|---|
| node | 4 (plain node) or 11 (skin joint) | 0, 1, 2 | translation x, y, z |
| node | 4 or 11 | 3, 4, 5 | rotation x, y, z, in radians (Euler, composed `Rz · Ry · Rx`) |
| node | 4 or 11 | 6, 7, 8 | scale x, y, z |
| node | 4 or 11 | 13 | the node's render gate: 0 hides the node and everything under it |
| texture | 3 | 14 | the frame selector of the face texture (see below) |
| texture | 3 | 15 to 19 | texture UV channels, in order `tu`, `tv`, `rw`, `su`, `sv` |
| material | 1 | 20 | the material's transparency |

The `target_type` of a node track has to match the kind of the node in the model that plays the clip (4 for a plain node, 11 for
a skin joint), or the game refuses the track. Use only the pairs above.

A clip converted from a glTF animation only has node components 0 to 8. To drive a render gate, the face selector or a material,
compile the clip from [JSON](#editing-a-clip-as-json) or write the extension yourself.

## Animation markers

For something one action of the mod does, write [its `events`](Rules.md#events-of-an-action). A marker is for a clip
that several actions play, or for an action of the game.

An `animation_marker` names a point on an existing or mod-provided character clip. Its `clip` is the exact animation
resource name without `anims/` or `.glb`. Its `frame` is a positive whole number strictly below the clip period in
60 Hz frames. Name the marker `<mod-id>:<slug>`.

Bind a marker to an existing script with `marker_script`. For example, with a sound at `sounds/tap.wav`:

```lua
data:extend {
  { type = "animation_marker", name = "example:step", clip = "osakaWalk04", frame = 12 },
  { type = "audio_event", name = "example:tap", sound = "tap", trigger = "manual" },
  { type = "script", name = "example:react", run = function(a)
    a.sound("example:tap")
  end },
  { type = "marker_script", name = "example:step-reaction",
    marker = "example:step", script = "example:react" },
}
```

The marker, binding and script names use the qualified `<mod-id>:<slug>` form. Frame 12 is an example point, not a
measured foot contact. Crossings fire only when the clip advances, in playback order; binding names break ties at the
same point. Reactions still run with autonomy off, but not while the simulation is paused.

The script uses the same actor operations as other [scripts](Rules.md#actions-faces-and-audio-events). It runs after the
animation controller advances. Sound requests and expression cues are applied on that update; queued actions start no
earlier than the next update. Asset and prototype declarations still run when the mod loads.

## Sound cues

A cue is a named sound event of the game. Cue nodes fire sounds: they are nodes of the animated models named after a cue.

When the render gate of one of them (component 13) is nonzero, the game plays the cue's sound every update while it stays
open, and then visits the node's children. A gate of zero ends the visit. The 18 cue nodes and their sounds:

| Node | Cue | Sound (`sounds/<name>`) |
|---|---|---|
| `lightSaberSound` | `lightSaber` | `S_001` |
| `teleporterSound0` | `teleporterIn` | `ESP_001` |
| `teleporterSound1` | `teleporterOut` | `ESP_000` |
| `congaSound0` | `conga0` | `CONGA1` |
| `congaSound1` | `conga1` | `CONGA3B` |
| `congaSound2` | `conga2` | `CONGA4` |
| `congaSound3` | `conga3` | `CONGA2` |
| `otamaSound` | `otama` | `OTAMA` |
| `bodyBladeSound` | `bodyBlade` | `HELI2` |
| `doorOutSound` | `doorOut` | `LF001_EL` |
| `doorInSound` | `doorIn` | `LF010_EL` |
| `chairSound0` | `chair0` | `KO` |
| `chairSound1` | `chair1` | `GA` |
| `furoSound0` | `furo0` | `ZABAR` |
| `furoSound1` | `furo1` | `PITYA_1` |
| `furoSound2` | `furo2` | `PITYA_2` |
| `furoSound3` | `furo3` | `HANAUTA_1` |
| `tvBrokenSound` | `tvBroken` | `BAKUHATU` |

The remaining cues (`tvJingle`, `tvRegi`, `chime`, `kettei`, `cancel`, `open`) have no node and are played by the game itself.
To replace the sound files, see [Sounds](Sounds.md). The 24 cue sounds and the music member `ED_MIX_MASTER` must always exist.

A replacement model for something that carries cue nodes must keep those node names.

## The `osaka_face` selector

The face selector is a texture track on `osaka_face` (`target_type` 3, component 14). Values 1 through 12 select
`textures/OSAKA_FACE_1` through `textures/OSAKA_FACE_12` unless a rule changes the image.
[Face rules](Rules.md#actions-faces-and-audio-events) can register additional selector slots; a face that a track
selects states its `slot`. An unregistered value is clamped to 1 through 12. Only scalar tracks can write this selector.

## What is not checked

`mod build` proves that a converted clip decodes. It cannot tell whether the clip looks right, so check a new walk or pose in the game.
