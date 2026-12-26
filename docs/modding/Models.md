# Models

A model file replaces a whole 3D model of the game, for example `models/CLOTH.glb` to change a garment. To only recolour
or retexture something, a [material patch](Material-Patches.md) is simpler.

A model file `models/<NAME>.glb` (or `.gltf`) replaces the model of that name. glTF is an open 3D file format that Blender
and other tools export, and a GLB is glTF in a single file. `<NAME>` is a resource name of the
imported content: list `<content>/base/models/` to see them (`OSAKA`, `CLOTH`, `ETONADRESS`, `ROOM`, `KOTATSU`, `CHAIR`,
`TV`, ...). Names are matched without regard to ASCII case and keep the spelling of the base (see
[Mod Layout](Mod-Layout.md)).

A model with a name the content does not have is a new model. The game draws it only where a rule shows it, for example
as the model of an item ([Rules](Rules.md#models-cards-and-images)).

A simple model needs no modelling tool: `models/<NAME>.shapes.toml` describes it as boxes, spheres, cylinders and other
shapes, and particles are written the same way ([Shapes and particles](Shapes-and-Particles.md)).

Words used here:

- A mesh is the 3D shape of a part of the model.
- A primitive (or submesh) is one piece of a mesh that is drawn with a single material.
- A material says which colour and texture a surface is drawn with.
- A bone (or joint) is a moving point of the skeleton. The skin ties a mesh to its bones.
- A node is an entry of the model's tree. Bones are nodes.

You write standard glTF 2.0. `openosaka mod build` reads it, writes the GLB the game loads, and then checks the result
with the game's own loader and the model contract below. Whatever glTF cannot say goes into `extras.openosaka`, a custom
property (see [Model Extras](Model-Extras.md) and the [Blender Guide](Blender-Guide.md)).

To change only a few materials, meshes or nodes of a model, use a [material patch](Material-Patches.md), a
[mesh patch](Mesh-Patches.md) or a [rig patch](Rig-Patches.md) instead of replacing it. A rig patch and a mesh patch
together put another body on `OSAKA` without shipping the model.

## Replacing a whole model

- A whole-model file replaces the model of every layer below it, and the rig, mesh and material patches of those layers
  are discarded with it. Patches in the same mod, or in mods later in `order.txt`, apply on top of it.
  `openosaka mod list` shows a patch lost this way as a conflict (the mod that replaces the model wins).
- Clothes are separate models bound to the skeleton of `OSAKA` by bone name. To change a garment, replace one small model
  such as `models/CLOTH.glb`; `OSAKA` stays as it is.
- Replacing `models/OSAKA.glb` replaces the whole actor, and the new model must satisfy everything under
  "The actor contract" below. Garments from earlier mods are checked against the old skeleton when they are built, and
  never again against the new one (see [Troubleshooting](Troubleshooting.md)).

## Garments

A model whose skin only has joints that exist in the skeleton of `OSAKA` (the `OSAKA` of the same mod when it ships one,
otherwise the base one) is a garment. Its joints become placeholders for the bones of `OSAKA`, bound by name, and the
model keeps no skeleton of its own. You do not need to flag them, but you can: a node with
`extras.openosaka.external_bone` set to `true` (or `1`) is an external bone as well.

- Every bone a garment material uses must exist in `OSAKA` or in the garment itself. A bone that exists nowhere is
  refused by name.
- If at least one joint is not a bone of `OSAKA`, the model keeps its own skeleton instead.
- `OSAKA` itself (and `OSAKA.meshes`) is never a garment.
- A garment's armature may nest its bones; they all become external roots. An external bone cannot carry `physics`, and outside a
  garment it cannot have children either.

## The actor contract

The model named `OSAKA`, as merged with every patch, must contain these nodes. `mod build` refuses it otherwise and names the
missing one.

- `osakaRoot`
- `DynamicsBone`
- the 16 hair guides: `hairMomiL`, `hairMomiLm`, `hairMomiLe`, `hairMomiR`, `hairMomiRm`, `hairMomiRe`, `hairBackLA`,
  `hairBackLAe`, `hairBackRA`, `hairBackRAe`, `hairBackLB`, `hairBackLBe`, `hairBackRB`, `hairBackRBe`, `hairBackC`,
  `hairBackCe`

Animations bind to nodes by name (see [Animations](Animations.md)), so a replacement actor should keep the node names
the clips drive.

## What the build checks for every model

- Every submesh points at a material and a geometry that exist.
- A material's bone palette has at most 28 joints. A primitive that weights more than 28 distinct joints is refused,
  naming the mesh; split the mesh into parts.
- When the model has its own skeleton, every palette bone is a joint of it.
- A cloth material has a `dynamics_bone` that is a joint of the skin (see "Cloth" below).
- A model that carries `extras.openosaka.physics` data passes the checks of [Secondary Physics](Secondary-Physics.md).
- All of the above is checked on the model as merged with the patches of its own layer and of the layers below, in
  load order.

## Skinning and vertex layouts

The game reads a fixed vertex layout per kind of material. You write ordinary skinned glTF (`JOINTS_0`, `WEIGHTS_0`); the
converter picks the number of weight lanes:

| Primitive | Lanes | Vertex size |
|---|---|---|
| The body mesh (a node with `physics.body`) | always 4 | 64 bytes |
| A cloth of type 6 | 2 | 56 bytes |
| A cloth of type 7 | 3 | 60 bytes |
| Any other skinned primitive | the last lane that carries a weight, at least 2 and at most 4 | 56, 60 or 64 bytes |

`extras.openosaka.influences` (2, 3 or 4) on a primitive overrides the count. When a cloth does not say, it uses the lanes of
its type as long as no vertex weights more joints than the type reads; a vertex that does is refused, naming the cloth
and saying how many joints per vertex it may weigh.

Joint order follows `skin.joints`, and the palette of a primitive is the set of joints that carry weight on it (plus the
cloth's `dynamics_bone`), at most 28.

## Cloth (types 6 and 7)

A garment that swings is a material with `extras.openosaka.cloth` and the `dynamic` shader:

```json
{ "shader": "dynamic", "source_type": 6,
  "cloth": { "kind": 6, "dynamics_bone": "DynamicsBone" } }
```

- `kind` is 6 (two weights per vertex) or 7 (three). `source_type` defaults to the `kind`.
- `dynamics_bone` is the bone the cloth hangs from. It must be a joint of the model's skin; it is added to the palette even
  when no vertex weights it.
- `groups` is optional. Without it the game derives the links of the cloth from the triangles of the mesh (see
  [Secondary Physics](Secondary-Physics.md)). With it, there must be exactly one group per vertex of each geometry the
  material draws, and every target must be a vertex of that geometry.
- The geometry needs at least one link: either one non-empty group, or at least one triangle.
- A cloth geometry has at most 4096 vertices.
- `physics` on the same material tunes how the cloth behaves; it is only accepted on a material that has `cloth`.

Vertex order is kept exactly as written, so `groups` can refer to vertex indices.

## Reading the glTF

A build reads a glTF file by these rules and refuses a file that breaks them.

| Topic | Rule |
|---|---|
| Container | glTF 2.0 as `.glb` or `.gltf`. A `.gltf` may use `.bin` and image files beside it or in a subfolder, or base64 `data:` URIs. A reference that leaves the model's folder (absolute path, `..`, `\`, a drive or scheme, or a symbolic link out of it) is refused. |
| Buffers | at most 64 buffers; only buffer 0 of a `.glb` may use the BIN chunk |
| Vertex order | each primitive keeps its vertex order: nothing is merged, split or reordered. `JOINTS_0` keeps the order of `skin.joints` |
| Primitive mode | `TRIANGLES` (default) and `TRIANGLE_STRIP`. Points, lines, loops and fans are refused. At least 3 indices, and a multiple of 3 for `TRIANGLES`. A primitive without `indices` uses its vertices in order |
| Attributes read | `POSITION` (required), `NORMAL`, `TEXCOORD_0`, `COLOR_0`, `JOINTS_0`, `WEIGHTS_0`. Others (`TANGENT`, `TEXCOORD_1`, ...) are ignored. A missing `NORMAL` becomes smooth normals; a missing `TEXCOORD_0` is zero |
| Component types | positions and normals `FLOAT`; UVs, colours and weights `FLOAT` or normalized `u8`/`u16`; `JOINTS_0` `u8` or `u16`; indices `u8`, `u16` or `u32` |
| Per primitive | at most 65 535 vertices (the game indexes with 16 bits) and 4 Mi (4 194 304) indices |
| `JOINTS_0` and `WEIGHTS_0` | both or neither. A negative weight is refused. A joint with a nonzero weight must exist in the skin |
| Sparse accessors | refused. Export without sparse accessors |
| Skin | one skin per model. A skinned primitive needs a mesh node with `skin` |
| Nodes | names are kept (a node without one becomes `node<N>`). A node cannot have two parents. A node cycle is refused |
| Node transforms | a mesh node gets a transform parent (named like the node; the mesh node under it is named `<name>Shape`), except one under another node that has no transform of its own: it stays a mesh node, which a clip can neither move nor hide. To animate it, put it under an empty node and animate that one. A skinned mesh ignores its node's own transform |
| Materials | `baseColorFactor` becomes the colour, `baseColorTexture` the texture (`texCoord` must be 0). A material without a name is called `material<N>`. A primitive without a material gets a white one named `default` |
| Shader | `extras.openosaka.shader`, else `skinned` when the primitive has `JOINTS_0`, `room` when every primitive has `COLOR_0` and the material has no texture, else `static`. A material used by both skinned and unskinned primitives needs an explicit shader or must be split |
| Colours | `COLOR_0` is only used by `room` materials |
| Images | embedded, `data:` or beside the model. They must be PNG or KTX2 and become `textures/<name>` of the mod, converted as in [Textures and UI](Textures-and-UI.md). The name is the image name, else the file name, else the texture name (a `.png` or `.ktx2` ending dropped, anything outside `[A-Za-z0-9_-]` replaced by `_`). Two images that resolve to the same name are refused |
| Transparency | `alphaMode` is ignored: the game blends when the material's alpha (`baseColorFactor[3]`) is not 1 |
| Ignored | `doubleSided` (both sides of a face are always drawn), emission, samplers, `KHR_texture_transform`, morph targets, the model's own animations, cameras and lights |
| Refused | a required `KHR_draco_mesh_compression`, `EXT_meshopt_compression` or `KHR_mesh_quantization` (listed in `extensionsRequired`) |

## Limits

| Item | Limit |
|---|---|
| Model file, and each buffer or neighbour file | 256 MiB (all buffers together also 256 MiB) |
| Vertices in the whole model | 2 Mi (2 097 152) |
| Indices in the whole model | 8 Mi (8 388 608) |
| Vertices in one primitive | 65 535 |
| Joints in one primitive's palette | 28 |
| Joints in the skin | 65 535 |
| Nodes / meshes / materials / primitives | 100 000 / 10 000 / 10 000 / 100 000 |
| Images / buffers | 1 024 / 64 |
| `extras.openosaka` written as a String | 1 MiB |

The limits on vertices and indices count what the model expands to, which can exceed the file size because several
primitives may point at the same bytes. More limits are in [Limits and Safety](Limits-and-Safety.md).

## Axes

glTF axes and handedness are not converted: positions and normals enter the game as written, with +y up. A rigid model
exported from Blender needs no mirror. The [Blender Guide](Blender-Guide.md#axes) maps Blender's axes to the game's and
lists the export settings.

## What `mod build` does not prove

`mod build` proves names, indices and limits. It does not prove that a model looks right or that hair and cloth behave
well. See [Troubleshooting](Troubleshooting.md).
