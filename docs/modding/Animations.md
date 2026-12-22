# Animations

An animation mod changes how the actor or an object moves. For example, `anims/osakaWalk04.glb` replaces the walk
animation named `osakaWalk04`.

An animation clip is one recorded movement, such as a walk or a pose. A clip is made of tracks. Each track drives one
value, such as the x position of a node, over time. glTF is an open 3D file format that animation tools export, and a
GLB is glTF in a single file.

The file is `anims/<GROUP>.glb`. With the name of a base clip it replaces that clip; list `<content>/base/anims/` for
those names. A replacement can differ in ASCII case and keeps the base spelling. With a distinct name it supplies a clip
that [a Luau action](Rules.md#actions-faces-and-audio-events) can play without replacing a base clip; the action
must use the clip's exact spelling. Only `.glb` files are accepted under `anims/`.

There are three ways to provide one:

1. A glTF animation with standard `translation`, `rotation` and `scale` channels. This is what an animation tool exports.
   `mod build` converts its key times from seconds to frames at 60 Hz. Most mods use this.
2. A file that already carries `OPENOSAKA_scalar_tracks`, the format the game reads. Its times are already in frames;
   `mod build` validates it and copies it as it is, without converting its times. It is the only way to drive things a
   glTF channel cannot express (see below).
3. A JSON file of keys that [`openosaka mod clip compile`](#editing-a-clip-as-json) turns into the second kind. It
   needs no animation tool, and it can start from a clip of the game.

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

To change a clip of the game, write it out, edit it and compile it under a new name:

```sh
openosaka mod clip dump osakaStand01 stand.json
openosaka mod clip compile stand.json my-mod/anims/myStand.glb
```

The output's name is the clip's name, and compiling again overwrites it. To pose her from a few numbers, give only what
moves and take the rest from a frame of a clip with `base`:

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
| `nodes` | By node name: `tx` `ty` `tz`, `rx` `ry` `rz` in degrees, `sx` `sy` `sz`, `visible` (0 hides) |
| `textures` | By texture name: `face` (the [face selector](#the-osaka_face-selector)) and `tu` `tv` `rw` `su` `sv` |
| `materials` | By material name: `alpha` |

A value is a number held for the whole period, or a list of `[frame, value]` keys. Between two keys the value changes
linearly; before the first and after the last it is held; two keys on one frame make it jump there. A face is a number, so
two different faces on two frames would pass through the ones between: write `[[0, 1], [50, 1], [50, 4]]` to switch from
face 1 to face 4 at frame 50.

`mod clip compile` warns about a node neither a model nor a prop's `element` has, in the game's content with the
installed mods. When the output is in a mod's `anims/`, it also knows that mod's models and props, installed or not. A
dump of a base clip can warn too: the game's clips carry some curves for nodes its models do not have.

## `OPENOSAKA_scalar_tracks`

This is the format `mod clip compile` writes and the one a glTF channel cannot express: hiding a node, changing the face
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
