# What a mod contains

A mod holds files in a fixed set of folders. A resource is named by its folder and file name, and the name of a resource
you want to replace is found in the imported content.

Paths are relative to the root of the mod (the folder, or the root of the zip). Folder names are lowercase and fixed,
so `Textures/` is refused: it is not the same as `textures/`.

```text
my-mod/
  mod.toml                      required, see Mod-Manifest
  places.toml                   optional, the spots of the room the mod names
  README.md  LICENSE  ...       optional documentation at the root, ignored
  models/                       models and their rig, mesh and material patches
  anims/                        animation clips
  textures/                     textures of models
  ui/                           UI images, cursors, masks
  sounds/                       sounds
  decor/                        room decoration declarations
  rules/                        Luau rule files
  shaders/                      WGSL shaders
```

## Accepted files

The file extension is not case-sensitive (`.PNG` works). Anything else is refused with a message that lists what is
accepted and says what to do: convert the image to PNG or KTX2, convert the sound to WAV or Opus, export the model as
glTF/GLB.

| Folder | Accepted files | What it becomes | Page |
|---|---|---|---|
| `models/` | `<NAME>.glb` or `<NAME>.gltf` | A whole model replacing `models/<NAME>` of the base content, as a runtime GLB. | [Models](Models.md) |
| `models/` | `<NAME>.meshes.glb` or `<NAME>.meshes.gltf` | A *mesh patch*: only the meshes that change in model `<NAME>`. | [Mesh-Patches](Mesh-Patches.md) |
| `models/` | `<NAME>.rig.toml` | A *rig patch*: nodes of model `<NAME>` moved, hidden or added. | [Rig-Patches](Rig-Patches.md) |
| `models/` | `<NAME>.materials.toml` | A *material patch* for model `<NAME>`. | [Material-Patches](Material-Patches.md) |
| `models/` | `<NAME>.shapes.toml` | The model `<NAME>` made of simple shapes, as a runtime GLB. | [Shapes-and-Particles](Shapes-and-Particles.md) |
| `models/` | `<NAME>.particles.toml` | The model `<NAME>` of a burst of particles that a clip plays. | [Shapes-and-Particles](Shapes-and-Particles.md#bursts) |
| `models/` | `.bin`, `.png`, `.ktx2` | Companion files of a glTF (its buffers and images). They are read by the model that names them and are not resources by themselves. | [Models](Models.md) |
| `anims/` | `<GROUP>.glb` | The animation clip group `anims/<GROUP>`, with exact tracks. | [Animations](Animations.md) |
| `anims/` | `<GROUP>.json` | The same clip group, written as a clip file of keys and poses. | [Animations](Animations.md#editing-a-clip-as-json) |
| `textures/` | `<name>.png` or `<name>.ktx2` | A KTX2 texture `textures/<name>`. | [Textures-and-UI](Textures-and-UI.md) |
| `ui/` | `<name>.png` or `<name>.ktx2` | A KTX2 UI image `ui/<name>`; `ui/clip_<n>` is a mask. | [Textures-and-UI](Textures-and-UI.md) |
| `sounds/` | `<name>.wav` or `<name>.opus` | An Ogg Opus sound `sounds/<name>`, 48 kHz. | [Sounds](Sounds.md) |
| `decor/` | `<slug>.toml` | A room decoration using the corresponding private model and clips. | See below |
| `decor/` | `<slug>.particles.toml` | A whole decoration of particles that fall or drift for ever. | [Shapes-and-Particles](Shapes-and-Particles.md#falling-and-drifting-particles) |
| `rules/` | `<name>.luau` | Luau text that changes the rules. `<name>` is 1 to 64 characters: lowercase letters and digits, and `_` or `-` after the first character. The files run in name order. | [Rules](Rules.md) |
| `shaders/` | `<mod>--<slug>.wgsl` | A WGSL fragment shader, `<mod>` being the mod's own id. | [Shaders](Shaders.md) |

Notes:

- Companion files (a `.bin`, or images next to a `.gltf`) must sit beside the model or in a subfolder of `models/`.
  They are part of the source hash but do not become resources of their own. A model can also embed its images
  (GLB) or carry them as `data:` URIs.
- Two files that produce the same resource are an error, for example `textures/x.png` together with
  `textures/X.ktx2`, or `sounds/HELI2.wav` with `sounds/HELI2.opus`. The message names both files.
- Put files directly in their folder. A file in a subfolder (`textures/sub/x.png`) becomes a resource called
  `textures/sub/x`, which the game never asks for. The base content has no subfolders.
- A mod may hold only `mod.toml`. It installs with a warning because there is nothing to convert.

## Resource names

A resource name is the folder plus the file name without its extension: `models/CLOTH`, `textures/WHITETEX`,
`sounds/HELI2`, `anims/osakaWalk04`. A mod replaces a resource of the base content by using the same name.

### Case

Names are written case-sensitively and found without regard to ASCII case. The spelling of the first
layer that has a resource is the canonical one, and the base content is always first. A mod that writes
`textures/osaka_face_3.png` replaces `textures/OSAKA_FACE_3`, and the resource keeps the base spelling for everything
else. Two mods that provide the same resource: the one later in `order.txt` wins, and `mod list` shows the conflict
([Installing-Mods](Installing-Mods.md)).

### Finding the name of a resource

The imported content is plain files under `<content>/base/`. The first line printed by `openosaka mod list`
(`Content: ...`) is that `base` folder:

| Folder under `<content>/base/` | Holds | Name of the resource |
|---|---|---|
| `models/` | `NAME.glb`: models (the actor `OSAKA`, garments such as `CLOTH`, furniture, props) | `models/NAME` |
| `anims/` | `GROUP.glb`: animation clip groups (`osakaWalk04`, `osakaFuro01`, ...) | `anims/GROUP` |
| `textures/` | `NAME.ktx2` | `textures/NAME` |
| `ui/` | `NAME.ktx2`: splash, cursors, `clip_640`, `clip_800`, `clip_1200` | `ui/NAME` |
| `sounds/` | `NAME.opus`: the 24 cue sounds and the ending music | `sounds/NAME` |

`openosaka mod targets` lists every resource of the content and the installed mods by the name to use, with the size and
format of each image and the length of each clip:

- `openosaka mod targets textures/ROOM_` lists the names that start with that prefix.
- `openosaka mod targets anims/osakaWalk04` (a clip's whole name) also shows the nodes, textures and materials it moves.
- `openosaka mod targets --model ROOM` shows each material with its texture, and the node tree with its joints and the
  bounds of each part in the model's rest pose: the names a patch uses and the space a replacement has to fill.
- `openosaka mod targets items` lists every item with its class, price and the mod that added it.

The images and sounds there are in formats few programs open. `openosaka mod export textures/OSAKA_FACE_1 face.png`
writes a texture or UI image as PNG, and `openosaka mod export sounds/HELI2 heli.wav` a sound as WAV, as the game
plays them with the installed mods. Draw or cut your replacement over them. These files derive from the original game:
keep them for your own use, and do not publish them or ship them in a mod.

After `mod add`, `openosaka mod list` prints `(replaces base)` next to each resource of your mod that the base content
already has. If a resource you meant to replace is not marked, you probably misspelled its name; it was added as a new
resource that nothing uses.

## Places

A spot that rules, clips, decorations and shaders share is written once, in `places.toml` at the root of the mod:

```toml
[tree]
position = [-350, 0, 190]
heading = 60

[door]
position = [130, 0, -330]
```

`position` is `x`, `y` and `z` in [room units](Room-and-Rig.md#the-floor), the floor being `y` 0. `heading` is optional:
the way something there faces, in degrees, 0 looking along `z` and 90 along `x`. A name has up to 32 lowercase letters,
digits and `_`, a letter first, and a mod has at most 128 places.

| Where | How the place `tree` is written |
|---|---|
| [Rules](Rules.md#places) | `places.tree.x`, `.y`, `.z`, `.heading` |
| [Clip JSON](Animations.md#editing-a-clip-as-json) | `"tree.x"` for a number, `"tree"` for a key of `root` |
| `decor/<slug>.toml` | `position = "tree"` |
| [Shaders](Shaders.md#the-file) | `place_tree`, a `vec3<f32>` |

`mod build` puts the numbers in the clips, decorations and shaders, so build the mod again after you move a place.

## Room decorations

Create a starter with `openosaka mod init my-mod ./my-mod --template decor`. A declaration at `decor/<slug>.toml`
places its paired full model at `models/openosaka-mod/<id>/decor/<slug>.glb`, `.gltf` or
[`.shapes.toml`](Shapes-and-Particles.md). Its required `position = [x, y, z]` uses room/world units, with each finite
coordinate in `-10000..=10000`; `position = "tree"` is the spot `tree` of the mod's [`places.toml`](#places).

For an animated decoration, add `cycle_ticks = 120` and one to sixteen ordered `[[animations]]` entries, each with
`clip = "<slug>"` and `weight = <1..=1000>`. A clip lives at
`anims/openosaka-mod/<id>/decor/<slug>/<clip>.glb`. At each cycle the weights determine relative selection odds;
the chosen clip is scaled to the cycle length. A static decoration omits both `cycle_ticks` and `animations`.
Decorations are visual only: they do not change inventory, collisions, actions or saves.
A `decor/<slug>.particles.toml` is a decoration on its own, with no declaration or model beside it
([Shapes and particles](Shapes-and-Particles.md#falling-and-drifting-particles)).

A decoration is always shown unless a rule gives it a condition. A `decor_visibility` rule, named after the
decoration's id `<mod>:<slug>`, shows it only while its `when` returns true, and the sounds of a hidden decoration's
cycle stay silent. This one shows a moth between 19:00 and midnight, once she owns the fan:

```lua
data:extend {
  { type = "decor_visibility", name = "night:moth", when = function(f)
      return f.hour >= 19 and f.active("fan")
    end },
}
```

`when` reads the same facts as a choice's and runs after every update. It draws nothing from the game, so adding one
does not change what she does. `f.draw("name")` answers a value from 0 to 1 that stays the same for a whole hour of the
room's clock and changes at the next one, so `f.draw("cloudy") < 0.3` shows a decoration in about three hours out of
ten.

Models must be rigid, with at least one submesh and no skeleton or physics descriptor. Clips animate only unique
node translation, rotation and scale channels of their paired model. Resources in the private namespace belong to
their declaring mod and cannot be patched by another pack.

A clip may not scale a node to zero. To put a part away between showings, scale its node to almost nothing: a rigid
mesh of a mod that ends up within 0.025 world units of its node's origin is not drawn. A part left small but larger than
that costs a draw in every frame.

## Adding versus replacing

A replacement uses a name that the base content already uses. An added resource needs something that refers to it, such
as a material patch that names a texture, a room decoration that names a private clip, or a Luau action, face or audio
event. Follow an [asset recipe](Asset-Recipes.md) to create the resource and its binding together.

`mod build` and `mod add` warn about what loads and then does nothing, and name the closest existing name when there is
one:

- a new texture that no model material or rule names, a new sound that no `audio_event` plays, a new clip that no
  action or rule names, a new model that no `item_model`, model set or decoration names, and a new `ui/` image;
- a `ui/sticker_<key>` whose `<key>` is not an item;
- a shader that no model material and no `screen_effect` rule names;
- a clip track on a node that no model has, or on a mesh, which has no transform of its own.

They also warn about what loads and then looks wrong:

- a clip that poses her and moves an object within her reach on a track of its own;
- a clip that starts an object of the mod far from where it was, without a `visible` track: the game slides an object
  from where it was to where the next clip has it, and one whose visibility the clip writes is put in place at once;
- an accessory hung from `head` instead of `headAcce`;
- a rig patch on a node whose position a clip writes, the removal of an item of the game, and a sound that clips or is
  much louder than the game's.

Files with the same problem share one warning that names them all.

A warning does not refuse the mod: a mod may bring a resource for another mod to use.

## Where next

Each kind of file has its own page: [Models](Models.md), [Textures-and-UI](Textures-and-UI.md), [Sounds](Sounds.md) and
[Animations](Animations.md).
