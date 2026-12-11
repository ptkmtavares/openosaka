# What a mod contains

A mod holds files in a fixed set of folders. A resource is named by its folder and file name, and the name of a resource
you want to replace is found in the imported content.

Paths are relative to the root of the mod (the folder, or the root of the zip). Folder names are lowercase and fixed,
so `Textures/` is refused: it is not the same as `textures/`.

```text
my-mod/
  mod.toml                      required, see Mod-Manifest
  README.md  LICENSE  ...       optional documentation at the root, ignored
  models/                       models, mesh patches, material patches
  anims/                        animation clips
  textures/                     textures of models
  ui/                           UI images, cursors, masks
  sounds/                       sounds
  decor/                        API 2 room-decoration declarations
  rules/                        API 3 rule files
```

## Accepted files

The file extension is not case-sensitive (`.PNG` works). Anything else is refused with a message that lists what is
accepted and says what to do: convert the image to PNG or KTX2, convert the sound to WAV or Opus, export the model as
glTF/GLB.

| Folder | Accepted files | What it becomes | Page |
|---|---|---|---|
| `models/` | `<NAME>.glb` or `<NAME>.gltf` | A whole model replacing `models/<NAME>` of the base content, as a runtime GLB. | [Models](Models.md) |
| `models/` | `<NAME>.meshes.glb` or `<NAME>.meshes.gltf` | A *mesh patch*: only the meshes that change in model `<NAME>`. | [Mesh-Patches](Mesh-Patches.md) |
| `models/` | `<NAME>.materials.toml` | A *material patch* for model `<NAME>`. It is the only TOML a `models/` folder takes. | [Material-Patches](Material-Patches.md) |
| `models/` | `.bin`, `.png`, `.ktx2` | Companion files of a glTF (its buffers and images). They are read by the model that names them and are not resources by themselves. | [Models](Models.md) |
| `anims/` | `<GROUP>.glb` | The animation clip group `anims/<GROUP>`, with exact tracks. | [Animations](Animations.md) |
| `textures/` | `<name>.png` or `<name>.ktx2` | A KTX2 texture `textures/<name>`. | [Textures-and-UI](Textures-and-UI.md) |
| `ui/` | `<name>.png` or `<name>.ktx2` | A KTX2 UI image `ui/<name>`; `ui/clip_<n>` is a mask. | [Textures-and-UI](Textures-and-UI.md) |
| `sounds/` | `<name>.wav` or `<name>.opus` | An Ogg Opus sound `sounds/<name>`, 48 kHz. | [Sounds](Sounds.md) |
| `decor/` | `<slug>.toml` | An API 2 room decoration using the corresponding private model and clips. | See below |
| `rules/` | `<name>.luau` | An API 3 rule file: Luau text that changes the rules. `<name>` is 1 to 64 characters: lowercase letters and digits, and `_` or `-` after the first character. The files run in name order. | [Rules](Rules.md) |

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

`<content>/base/content.toml` lists every resource of the base content, one entry per resource, with the `logical`
name to use.

After `mod add`, `openosaka mod list` prints `(replaces base)` next to each resource of your mod that the base content
already has. If a resource you meant to replace is not marked, you probably misspelled its name; it was added as a new
resource that nothing uses.

## Room decorations (API 2)

Create a starter with `openosaka mod init my-mod ./my-mod --template decor`. A declaration at `decor/<slug>.toml`
places its paired full model at `models/openosaka-mod/<id>/decor/<slug>.glb` or `.gltf`. Its required
`position = [x, y, z]` uses room/world units, with each finite coordinate in `-10000..=10000`.

For an animated decoration, add `cycle_ticks = 120` and one to sixteen ordered `[[animations]]` entries, each with
`clip = "<slug>"` and `weight = <1..=1000>`. A clip lives at
`anims/openosaka-mod/<id>/decor/<slug>/<clip>.glb`. At each cycle the weights determine relative selection odds;
the chosen clip is scaled to the cycle length. A static decoration omits both `cycle_ticks` and `animations`.
Decorations are visual only: they do not change inventory, collisions, actions or saves.

Models must be rigid, with at least one submesh and no skeleton or physics descriptor. Clips animate only unique
node translation, rotation and scale channels of their paired model. Resources in the private namespace belong to
their declaring mod and cannot be patched by another pack.

## Adding versus replacing

A mod can replace resources the game already uses. A new texture is useful when something refers to it: a material
patch (`texture = "textures/MYTEX"`) or a whole model that carries its own images. API 2 also supports declared
room decorations; an otherwise unreferenced model, sound or animation is not used. See [Overview](Overview.md).

## Where next

Each kind of file has its own page: [Models](Models.md), [Textures-and-UI](Textures-and-UI.md), [Sounds](Sounds.md) and
[Animations](Animations.md).
