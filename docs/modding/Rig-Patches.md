# Rig Patches

A rig patch changes the node tree and the skeleton of an existing model: it moves, turns, scales and hides nodes, and
adds joints and meshes. With a [mesh patch](Mesh-Patches.md) it puts another body on `OSAKA` while the mod holds only
what you made. A whole `models/OSAKA.glb` carries the meshes of the original game, so a mod that ships one cannot be
shared.

A rig patch is the file `models/<MODEL>.rig.toml`, for example `models/OSAKA.rig.toml`.

## A small example

This mod gives her a cowlick on a bone of its own and hangs her arms a little further from her body:

```text
cowlick/
  mod.toml
  models/OSAKA.rig.toml
  models/OSAKA.meshes.gltf
```

`mod.toml`:

```toml
api = 5
id = "cowlick"
name = "Cowlick"
version = "1.0.0"
```

`models/OSAKA.rig.toml`:

```toml
# Her shoulders, 0.05 rig units further out than `mod targets` shows them.
[[node]]
name = "sholderL1"
position = [0.1963, -0.1679, 0.2896]

[[node]]
name = "sholderR1"
position = [-0.1963, -0.1679, 0.2896]

# A bone on top of her head.
[[joint]]
name = "cowlick"
parent = "head"
position = [0.0, 2.2, 0.0]

# The mesh of the cowlick, whose triangles the mesh patch holds.
[[mesh]]
name = "cowlickShape"
```

`models/OSAKA.meshes.gltf`, one brown triangle weighted to the new bone:

```json
{
  "asset": { "version": "2.0" },
  "scene": 0,
  "scenes": [{ "nodes": [0, 1] }],
  "nodes": [{ "name": "cowlick" }, { "name": "cowlickShape", "mesh": 0, "skin": 0 }],
  "skins": [{ "joints": [0] }],
  "meshes": [{ "name": "cowlickShape", "primitives": [{
    "attributes": { "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 }, "indices": 3, "material": 0 }] }],
  "materials": [{ "name": "cowlick", "pbrMetallicRoughness": { "baseColorFactor": [0.2, 0.12, 0.08, 1.0] } }],
  "buffers": [{ "byteLength": 102, "uri": "data:application/octet-stream;base64,AACAvpqZEUFmZua+AACAPpqZEUFmZua+MzOzPpqZIUFmZua+AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAAABAAIA" }],
  "bufferViews": [
    { "buffer": 0, "byteOffset": 0, "byteLength": 36 }, { "buffer": 0, "byteOffset": 36, "byteLength": 12 },
    { "buffer": 0, "byteOffset": 48, "byteLength": 48 }, { "buffer": 0, "byteOffset": 96, "byteLength": 6 }
  ],
  "accessors": [
    { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
    { "bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4" },
    { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" },
    { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }
  ]
}
```

Install it and look at the nodes of the merged model:

```sh
openosaka mod add cowlick/
openosaka mod targets --model OSAKA
```

The listing shows `cowlick [joint]` under `head`, and `cowlickShape` beside the meshes of her body.

## Nodes

A `[[node]]` entry changes a node the model has. Every key but `name` is optional, and a key left out keeps what the
model has.

| Key | Type | Meaning |
|---|---|---|
| `name` | string, required | The node, as `openosaka mod targets --model <MODEL>` lists it. |
| `position` | three numbers | Where the node rests relative to its parent, in the model's units. `mod targets --model` prints the present one as `at [x, y, z]`. |
| `rotation` | three numbers | The rest rotation in radians about x, y and z, composed as in a [clip](Animations.md). |
| `scale` | three numbers, above zero | The rest scale. |
| `hidden` | true or false | `true`: this node and what is under it is not drawn at rest. A clip or a rule that shows the node shows it. `false` draws a node the model hides. |

Moving, turning or scaling a joint does not move the skin that is bound at rest: every joint at and below it gets a new
inverse bind. When she moves, the skin turns about the new place of the joint. Meshes that are not skinned move with
their node.

A node the listing does not mark `[joint]` carries what is below it, skinned meshes included: moving or scaling
`headAcce` takes all her hats along, and `hairBone` the hair weighted to the guides. For a mesh patch that weights a mesh to joints
below such a node, write the vertices where they are before the rig patch moves the node.

Some names are mesh nodes, marked `[mesh]` in the listing. An entry cannot name one; name the node above it, for
example `osaka2003E` for her body and `osaka2003EHair` for her hair. Her skinned body and hair hang under those nodes,
so hiding a joint hides the rigid meshes under it and leaves the skin bound to it.

The game places and scales `osakaRoot`, so no entry may move, turn or scale it or the node above it.

A clip that writes a node's position puts the node back there while it plays. The clips of the original write the
positions of `koshi`, `head`, `osakaRoot` and the middle and end hair guides. `mod build` warns about a moved node and
names a clip that writes its position. A clip that writes a rotation likewise replaces the rest rotation.

## Joints

A `[[joint]]` entry adds a joint to the skin.

| Key | Type | Meaning |
|---|---|---|
| `name` | string, required | A name the model does not have. |
| `parent` | string, required | The node it hangs from: a joint, or a node below one. It may be a joint an earlier entry adds. |
| `position` | three numbers, required | Where it rests relative to its parent. |
| `rotation` | three numbers | As for a node; `[0, 0, 0]` when left out. |

A new joint binds where it rests. Write the vertices a mesh patch weights to it where they are when the model rests, in
the model's space, as the vertices of `OSAKA` are written. A clip of the mod can drive the joint by its name, and a
garment of the mod can be weighted to it.

## Meshes

A `[[mesh]]` entry adds a mesh. It is the only way to add one: a [mesh patch](Mesh-Patches.md) alone only replaces
meshes the model has.

| Key | Type | Meaning |
|---|---|---|
| `name` | string, required | A name the model does not have. |
| `parent` | string | The node it hangs from. When left out, `OSAKA` takes it beside the nodes of her body and hair. |
| `hidden` | true or false | `true`: not drawn at rest. A rule or a clip that shows the node shows it. |

The entry adds a node of that name with the mesh below it. The `.meshes.glb` or `.meshes.gltf` of the same mod must hold
a mesh of that name (`meshes[].name`), or the build fails. Its weights, materials and textures follow the rules of a
[mesh patch](Mesh-Patches.md). The nodes of the patch file are not read, so the vertices of a mesh without a skin are
relative to the parent.

## Physics

| Key | Type | Meaning |
|---|---|---|
| `[physics]` | table | Takes `body_mesh`, `head_mesh`, `capsules` and `hair`. Each block it names replaces that block of what the [secondary physics](Secondary-Physics.md) reads about the model, and the others stay. A `head_mesh` may be a hidden `[[mesh]]`. See [the `hair` table](Secondary-Physics.md#the-hair-table) and [the head](Secondary-Physics.md#head). |

## Order

Within one layer the rig patch is applied first, then the mesh patch, then the [material patch](Material-Patches.md).
Across layers, patches apply in load order, so a later mod can name the nodes an earlier one added. A mod that replaces
the whole model discards the patches of the layers below it.

## What is refused

`mod add` and `mod build` name the entry and change nothing when:

- a `[[node]]` names a node the model does not have, or a mesh node;
- a `[[joint]]` or a `[[mesh]]` takes a name the model has, or one the game reserves (`rootTrans`, `renderRootMain`,
  `osaka_mdl_root` and names starting with `__openosaka_`);
- a parent is not a node of the model, or the parent of a joint is neither a joint nor below one;
- a `[[mesh]]` gets no triangles from the mesh patch;
- the file has an unknown key, a name listed twice in one kind of entry, a number that is not finite, a scale that is
  not above zero, more than 1024 entries of one kind, or a name longer than 256 bytes;
- the `[physics]` table has another key, a value out of range, or names something the merged model does not have.

The merged model is then checked against the model contract (see [Models](Models.md)).
