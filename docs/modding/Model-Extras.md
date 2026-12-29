# Model Extras

`extras.openosaka` tells the game something about a model that the glTF file format cannot say. For example, it marks a
material as a swinging skirt. A model that is only recoloured or retextured does not need it. glTF is an open 3D file
format (a GLB is glTF in one file), and every element of it has a free-form `extras` field for extra data.

glTF cannot describe everything the game needs from a model: which shader (the way a surface is drawn) a material uses, how a
garment hangs, where the body capsules are (a capsule is a segment between two bones with a radius, used for collisions).
That information lives in the `extras` of the element, under a property named `openosaka`:

```json
{ "name": "cloth_mat",
  "extras": { "openosaka": { "shader": "dynamic", "source_type": 6,
                             "cloth": { "kind": 6, "dynamics_bone": "DynamicsBone" } } } }
```

The importer writes it for the base models and the mod reader preserves it. In a mod you write it yourself, usually only for
the few things you want to control; every key is optional unless said otherwise.

## Object or String

`extras.openosaka` may be an object or a String that holds the JSON of an object. The String form exists because Blender
cannot create nested custom properties: in Blender you create a String property named `openosaka` and type the JSON into it (see the
[Blender Guide](Blender-Guide.md)). A String longer than 1 MiB, one that is not valid JSON, and one whose JSON is not an
object are refused, and the error names the material, node or primitive.

Wherever a block takes a boolean you may write `true`/`false` or `1`/`0` (Blender exports checkboxes as integers).

Keys outside the tables below are ignored at this level, but the blocks `physics` and the cloth profile refuse keys they do not know.

## `asset.extras.openosaka`

| Key | Type | Meaning |
|---|---|---|
| `textures` | list | Texture records of the model: `{ "name", "filename", "logical", "fields": [6 integers] }`. Written by the importer. Without it, the game builds one record per glTF texture from its name. You normally do not write it |
| `source_model` | string | Written by the importer; not read |

## Material: `materials[].extras.openosaka`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `shader` | `"room"`, `"static"`, `"skinned"` or `"dynamic"` | inferred: `skinned` when a primitive using it has `JOINTS_0`; `room` when every primitive has `COLOR_0` and the material has no texture; else `static` | The vertex layout and the way the game draws the material. Any other value is refused |
| `source_type` | integer | `room` 5, `static` 1, `skinned` 4, `dynamic` the cloth `kind` (or 7 without one) | The material type of the original game. It selects layouts: 6 and 7 are the two dynamic cloth types, 4 is the body material |
| `extra` | four numbers | none | The four extra floats of the original's material record, passed on to the renderer as they are |
| `resource` | string | the name of the material's texture (`__NOTEX__` without one) | The name of the texture record the material points at, one of the model's or of OSAKA's. `mod build` refuses any other |
| `effect` | string | none | A [shader](Shaders.md) of the mod, `<mod>--<slug>`, that colours this material. It must be in `shaders/` of this mod or of an earlier one |
| `maps` | list of one or two strings | none | [More textures](Shaders.md#more-textures) for the shader of `effect`, each `textures/<name>` of this mod or of an earlier layer |
| `cloth` | object | none | Makes the material a swinging garment: `{ "kind": 6 or 7, "groups": [[...], ...], "dynamics_bone": "name" }`. `kind` and `dynamics_bone` are required in it. `groups` is optional: one list of vertex indices of the same primitive per vertex; without it the game derives the links from the triangles (see [Secondary Physics](Secondary-Physics.md)) |
| `physics` | object | none | The behaviour profile of this cloth; only allowed on a material that has `cloth`. See [Secondary Physics](Secondary-Physics.md) |

The converter writes `transparency` (it is `1 - alpha`) and the game does not read it; set the alpha in the glTF `baseColorFactor`.

## Primitive: `meshes[].primitives[].extras.openosaka`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `geometry` | string | `<mesh name>_<number>` | Name of the geometry. [Secondary Physics](Secondary-Physics.md) volumes refer to it, and the messages use it. At most 256 bytes when a volume names it |
| `influences` | 2, 3 or 4 | see [Models](Models.md) | Weight lanes the primitive uses |
| `palette` | list of integers | the joints that carry weight, in joint order (plus the cloth's `dynamics_bone`) | Explicit order of the bone palette, as indices into `skin.joints`; every weighted joint must be in it; at most 28 entries |

The importer and tools that write glTF directly write these three. Do not count on being able to set a custom property
on a primitive from Blender; the converter infers all three.

## Node: `nodes[].extras.openosaka`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `rest` | nine numbers | from the node's `matrix` or `translation`/`rotation`/`scale` | The exact rest pose `[tx, ty, tz, rx, ry, rz, sx, sy, sz]`, rotation as Euler angles in radians. It is the value of the components a clip does not animate. A skinned mesh node ignores its own transform |
| `attribute` | integer | 1 | The node's attribute word in the original game. Mesh nodes are written with 2. `visible` is written as `attribute != 0` by the converter and is not read |
| `external_bone` | boolean | false | The node is a placeholder for the bone of the same name of `OSAKA`. A skin that only has bones of `OSAKA` makes this automatic (see [Models](Models.md)) |
| `physics` | object | none | A body capsule, a room volume, the body mesh or the head mesh of this node. See [Secondary Physics](Secondary-Physics.md) |
| `light` | object | none | A coloured point light at this node: `{ "color": [r, g, b], "radius": R }`, both required and no other key. `color` is three numbers from 0 to 1, `radius` a number above 0 and at most 10000, in room units. See [Lights](Rules.md#lights) |

A node that has a mesh is written as a transform node and a mesh node under it named `<name>Shape`
([unless it has no transform of its own](Models.md#reading-the-gltf)). The capsule of its `physics`
stays on the transform (the bone) and `volume`, `body` and `head` go to the mesh node. Its `light` stays on the transform, whose
x scale a clip can animate. An external bone cannot carry `physics` or `light`.

For GLBs already in the game's format, a transform node without `rest` may use `translation` and `scale`, but must
not contain `rotation` or `matrix`; supply `rest` for those transforms. The mod converter supplies it for ordinary glTF.

## What the reader does with the rest

- A GLB written by `openosaka import` (its `asset.generator` starts with `openosaka-import`) is in the game's format already and is only
  validated, unless any `extras.openosaka` in it is a String, in which case it goes through the reader like any other glTF.
- A mesh patch (`<MODEL>.meshes.glb`) is read the same way but cannot carry `physics` or `light`.

For worked examples, see the skirt in the [Blender Guide](Blender-Guide.md) and the physics blocks in
[Secondary Physics](Secondary-Physics.md).
