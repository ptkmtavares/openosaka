# Blender Guide

You make a model, such as a garment, in Blender and bring it into the game as a mod. Blender is a free 3D modelling
program.

OpenOsaka reads standard glTF 2.0, an open 3D file format that Blender exports (a GLB is glTF in a single file). A custom
property is an extra named value you attach to a material, object or bone in Blender. The `openosaka` custom property
carries what glTF cannot say.

> **What has been tried.** These were exported from Blender 5.3.1 and taken all the way to the game: a rigid model, a new
> skirt that swings, a garment of the game made wider, and an animation of the actor. Other versions may name or default
> the settings differently.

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

The exporter's defaults leave **Custom Properties** and **Apply Modifiers** off. The build still passes, without your
`openosaka` properties and with the unmodified meshes.

### From a script

Call the exporter with these arguments for a model:

```python
bpy.ops.export_scene.gltf(
    filepath="my-mod/models/MYMODEL.glb",
    export_format="GLB",
    export_yup=True,          # +Y Up
    export_apply=True,        # apply modifiers
    export_extras=True,       # keep custom properties such as openosaka
    export_animations=False,
)
```

A custom property set from a script is a string that holds JSON:

```python
material["openosaka"] = json.dumps({"shader": "static"})
```

With `export_apply=True` the exporter reads an evaluated copy of the scene. After a script changes the custom property of
a material that came from an import, call `material.update_tag()`, or the file gets the old value.

Run a script in the background with `--python-exit-code 1`. Without it, Blender exits successfully when the script
fails, and you may build the file of an earlier run.

```bash
blender -b --factory-startup --python-exit-code 1 --python export.py
```

## What the game ignores

- Emission. A surface is drawn from its base colour and texture, so a black material with a green emission is black.
- Backface culling. Both sides of a face are drawn, whatever **Backface Culling** says in the material.

[Models](Models.md) lists the rest of what the reader ignores.

The game reads one skin per model and at most 28 distinct joints per primitive. A mesh that uses more bones must be split into
parts (separate objects with their own materials). See [Models](Models.md) for all the rules and limits.

## Axes

The game reads glTF coordinates as written, and a rigid model needs no mirror. With **+Y Up** on:

| In Blender | In the game |
|---|---|
| +X | +x. From the starting camera, down and to the right |
| +Y | -z. From the starting camera, up and to the right |
| +Z | +y, which is up |

The base models use their own units: for example the capsules of the base body have radii of about 4 to 11 units. Nothing is
rescaled: one Blender unit is one unit of the game, so build a replacement at the scale of the model it replaces.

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

## Make a garment

Model a garment around her body, in the pose the model is stored in, and weight it to her bones.

1. Import `<content>/base/models/OSAKA.glb` with **File ▸ Import ▸ glTF 2.0** and its default settings. The importer
   reports missing image files, since it does not read KTX2; the mesh and the skeleton arrive whole. The skeleton is the
   armature object `osakaRoot`.
2. Model the garment over the body. Name the object after the node it replaces (`miniSkirt` for `models/MINISKIRT.glb`)
   and the material after its material (`miniSkirt_m4`), so that the outfits that draw this garment find it and put
   their own texture on it. `openosaka mod targets --model MINISKIRT` lists both names.
3. Parent the garment to `osakaRoot`, give it an **Armature** modifier with that object, and weight it with vertex groups
   named like the bones. A skirt weighs its two top rows 1 to `koshi` and the rest 1 to `DynamicsBone`: the rows on
   `koshi` are pinned to the hips and the others swing.
4. Give the material the `openosaka` property of the [skirt](#example-a-skirt) and an image as its **Base Color**. Without
   an image the garment is white and no outfit can change it.
5. Select the garment and the armature and export with **Include ▸ Selected Objects** on, as `models/MINISKIRT.glb`. The
   armature takes all her bones along, which is right: they exist in `OSAKA`, so the file is a garment.

### Change a garment of the game

Import the garment's own GLB, such as `<content>/base/models/MINISKIRT.glb`, and edit its mesh. Two things of the original
do not survive the trip and stop the build or tie the cloth wrongly:

- The image. Write it as PNG with `openosaka mod export textures/CLOTHCHEERLEADER cheer.png`, open that file in the
  material's **Image Texture** node, and remove `resource` from the material's `openosaka` property.
- `groups` in the `cloth` of the same property. It lists links by vertex number, so remove it when you add, delete or
  split vertices, and the game derives the links from the triangles.

```python
material = bpy.data.materials["miniSkirt_m4"]
block = material["openosaka"].to_dict()
block.pop("resource")
block["cloth"].pop("groups")
material["openosaka"] = block
material.update_tag()
```

The PNG and the edited model derive from the original game: keep them for your own use, and share a mesh and an image of your
own.

## Animate her

1. Set the scene to 60 frames a second. One frame of Blender is then one frame of the game.
2. Import `<content>/base/models/OSAKA.glb` with the default settings. In particular leave **Bone Dir** at **Blender**,
   which keeps the axes of her bones: a clip exported from such an import drives them to within 0.00001 degrees of the
   pose in Blender.
3. Pose the armature `osakaRoot` in **Pose Mode** and key every bone the clip should hold, not only those that move. A bone
   without keys takes the rest pose of the model, which is not how she stands.
4. Select the armature and export with **Include ▸ Selected Objects** and **Animation** on, as `anims/<Clip>.glb`. Turn off
   **Optimize Animations ▸ Force Keeping Channels for Bones**: with it on, the file also holds every bone you did not
   key, those of her hair included.
5. Give the clip an [action](Rules.md#actions-faces-and-audio-events) with `zero_root = false`, which plays it where she
   stands and keeps the way she faces. With `zero_root = true` she turns to heading 0, because the bones say nothing about
   where she is.

The importer brings her in the rest pose. This script stands her as the first frame of a clip does. Write the clip out
with `openosaka mod clip dump osakaStand01 stand.json`:

```python
import json
import math

import bpy
from mathutils import Euler, Matrix, Vector

rig = bpy.data.objects["osakaRoot"]
nodes = json.load(open("stand.json"))["nodes"]
Y_UP = Matrix.Rotation(math.radians(-90), 4, "X")


def first(value):
    return value[0][1] if isinstance(value, list) else value


for bone in rig.pose.bones:
    keys = nodes.get(bone.name)
    if keys is None:
        continue
    parent = bone.bone.parent
    above = parent.matrix_local.inverted() if parent else Y_UP
    rest = above @ bone.bone.matrix_local
    place, turn, _ = rest.decompose()
    turn = turn.to_euler("XYZ")
    place = Vector([first(keys.get("t" + a, place[i])) for i, a in enumerate("xyz")])
    angles = [math.radians(first(keys["r" + a])) if "r" + a in keys else turn[i] for i, a in enumerate("xyz")]
    bone.matrix_basis = rest.inverted() @ Matrix.LocRotScale(place, Euler(angles), None)
    bone.rotation_mode = "QUATERNION"
    bone.keyframe_insert("location", frame=0)
    bone.keyframe_insert("rotation_quaternion", frame=0)
```

Key what moves at later frames too. A clip lasts until its last key, and the build refuses one with none after frame 0.
Then export it, here from a script:

```python
bpy.ops.export_scene.gltf(
    filepath="my-mod/anims/myWave.glb",
    export_format="GLB",
    export_yup=True,
    use_selection=True,       # select the armature first
    export_animations=True,
    export_optimize_animation_keep_anim_armature=False,
)
```

Her face, the visibility of objects and textures are not in a glTF animation: change the face from the
[rules](Rules.md#actions-faces-and-audio-events), or write the clip as [JSON](Animations.md#editing-a-clip-as-json).
For a short gesture, a clip file of poses needs no Blender at all.

## Check it

1. Put the exported file in `my-mod/models/<NAME>.glb` with a `mod.toml` (see [Mod Manifest](Mod-Manifest.md)).
2. Convert and check it:

   ```bash
   openosaka mod add ./my-mod
   ```

   The errors name the file, the node or the material.
3. Start the game and look at the model. The build proves names and limits; only the game shows whether the placement,
   scale and the motion of the cloth and hair are right (see [Troubleshooting](Troubleshooting.md)). With a debug-enabled
   build, [`openosaka debug preview`](Asset-Recipes.md#see-what-a-mod-adds) draws an item or an action of the mod without
   opening the game. Look at a skirt while she sits too, for example with `--action chair00`.

After editing the model, convert it again:

```bash
openosaka mod build <id>
```
