# Blender Guide

You make a model, such as a garment, in Blender and bring it into the game as a mod. Blender is a free 3D modelling
program.

OpenOsaka reads standard glTF 2.0, an open 3D file format that Blender exports (a GLB is glTF in a single file). A custom
property is an extra named value you attach to a material, object or bone in Blender. The `openosaka` custom property
carries what glTF cannot say.

> **Not yet tested.** The mod reader has been tested with glTF files that imitate what Blender writes, not with a real
> Blender export taken all the way to the game. Treat this guide as the intended workflow and check the result in the game.
> Whether a model exported from Blender needs a mirror to look like a base model is **unknown** (see "Axes" below).

## Export settings

Use **File ▸ Export ▸ glTF 2.0** and choose either format:

- **glTF Binary (`.glb`)**: one file.
- **glTF Separate (`.gltf` + `.bin` + textures)**: put all the files in the mod's `models/` folder (or a subfolder of it).
  The reader takes them from beside the model and does not install them as separate resources.

Settings that matter (names are those of recent Blender versions and may differ in yours):

| Setting | Value |
|---|---|
| Include ▸ **Custom Properties** | on. Without it the exporter drops the `openosaka` property and the build sees nothing |
| Transform ▸ **+Y Up** | on |
| Mesh ▸ Normals, UVs | on (a missing normal becomes a smooth normal; a missing UV is zero) |
| Mesh ▸ Vertex Colors | only for `room` materials |
| Mesh ▸ Apply Modifiers | on, so the mesh you see is the mesh you export |
| Animation | off for a model, on for an animation file |
| Armature / skinning | export the armature and skin; at most four influences per vertex (the exporter's default) |

The game reads one skin per model and at most 28 distinct joints per primitive. A mesh that uses more bones must be split into
parts (separate objects with their own materials). See [Models](Models.md) for all the rules and limits.

## Axes

The axes and handedness of glTF are not converted. The working assumption is +Y up and a model that faces -Z after
export. Whether the game needs a mirror for a Blender (right-handed, Z-up) model to look like a base one is **unknown**.
Export a small test model first (a garment is a good one), put it in a mod and look at it.

The base models use their own units: for example the capsules of the base body have radii of about 4 to 11 units. Nothing is
rescaled, so build a replacement at the scale of the model it replaces.

## The `openosaka` custom property

Blender cannot create nested custom properties, so the information is written as JSON text:

1. Pick the element: a material, an object, or a bone (see "Where" below).
2. In its **Custom Properties** panel, add a property. Name it exactly `openosaka`.
3. Set its type to String and its value to the JSON of the block, written with double quotes.

The reader accepts the String form everywhere `extras.openosaka` is accepted (up to 1 MiB; the error names the element when
it is not valid JSON or not an object). It also accepts `1` and `0` wherever a boolean is expected, which is what Blender writes for
checkboxes and integer properties. See [Model Extras](Model-Extras.md) for every key.

### Where

| Blender | What it becomes | What to put there |
|---|---|---|
| **Material** tab ▸ Custom Properties | `materials[].extras` | the shader and the cloth description, and the cloth `physics` profile |
| **Object** tab ▸ Custom Properties | `nodes[].extras` of that object | `physics.volume`, `physics.body`, or a capsule on an empty or mesh |
| **Bone** tab ▸ Custom Properties, in **Pose Mode** | `nodes[].extras` of that bone | `physics.capsule` of the bone |

The reader does not read properties on mesh data and on the armature data.

### Example: a skirt

On the skirt's material, a String property `openosaka` with this value:

```json
{
  "shader": "dynamic",
  "source_type": 6,
  "cloth": { "kind": 6, "dynamics_bone": "DynamicsBone" },
  "physics": { "class": "skirt", "clearance": 0.05 }
}
```

Requirements for it to build:

- the skin of the skirt has a joint called `DynamicsBone` (the bone the skirt hangs from) and the other joints are bones of
  `OSAKA`, so the model is a garment (see [Models](Models.md));
- every vertex weighs at most two joints (type 6). For a type 7 skirt use `"source_type": 7` and `"kind": 7` with at most three;
- the mesh has triangles: `groups` is left out because Blender cannot write vertex indices, and the game derives the links from the
  triangles and welds the vertices split along UV seams (see [Secondary Physics](Secondary-Physics.md)).

All profile fields are optional. `{"class": "skirt"}`, or no `physics` key at all, gives the default skirt.

### Example: a body capsule on a bone

On the bone `sholderL1` of the armature, in Pose Mode, a String property `openosaka`:

```json
{ "physics": { "capsule": { "to": "udeL1", "radius": 5.7, "meets": ["dress"], "ignore_skin": 1 } } }
```

This is a capsule from `sholderL1` to `udeL1`, with the garment ignoring the skin of the arm below it. Leave out `radius` to
let the game derive it from the skin.

### Example: the body mesh and a volume

On the object of the body mesh:

```json
{ "physics": { "body": 1 } }
```

On the object of a piece of furniture whose box should block the garment:

```json
{ "physics": { "volume": { "top": 6.0 } } }
```

If an `OSAKA` model carries any `physics` blocks, it replaces the built-in capsules and the body mesh too, so describe all of them
(see [Secondary Physics](Secondary-Physics.md)).

## Check it

1. Put the exported file in `my-mod/models/<NAME>.glb` with a `mod.toml` (see [Mod Manifest](Mod-Manifest.md)).
2. Convert and check it:

   ```bash
   openosaka mod add ./my-mod
   ```

   The errors name the file, the node or the material.
3. Start the game and look at the model. The build proves names and limits; only the game shows whether the orientation,
   scale and the motion of the cloth and hair are right (see [Troubleshooting](Troubleshooting.md)).

After editing the model, convert it again:

```bash
openosaka mod build <id>
```
