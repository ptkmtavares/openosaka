# Mesh Patches

A mesh patch swaps one or a few meshes of an existing model, for example a new hair, and keeps everything else. A mesh is
the 3D shape of a part of a model.

A mesh patch is the file `models/<MODEL>.meshes.glb` (or `.gltf`), for example `models/OSAKA.meshes.glb` with a new hair
mesh `osaka2003EHairShape`. The model name must come before `.meshes`: `models/.meshes.glb` is refused.

The file is a normal glTF model (glTF is an open 3D file format, and a GLB is glTF in one file), read with the rules of
[Models](Models.md) (vertex order kept, one skin, the same limits, `extras.openosaka`).

## What the patch contains

The patch contains only the meshes that change. Everything else in the file is ignored: nodes, transforms and materials the
replaced meshes do not use.

## How meshes are matched

- A mesh of the patch replaces the mesh of the base model with exactly the same name. Mesh names are the glTF `meshes[].name`
  values, not node names. List the meshes of a model by opening `<content>/base/models/<MODEL>.glb` in a glTF tool.
- A mesh that the model does not have, a mesh with no primitives, and the same mesh name twice are errors. Only a
  [rig patch](Rig-Patches.md) of the same mod adds a mesh, which the mesh patch then fills.
- A patch with no meshes is an error.
- The new mesh may have another vertex count and another vertex order. A cloth in the new mesh uses the vertex indices of the
  patch itself.

## Bones

The bones of the new meshes are linked to the bones of the base model by name. When the base model has its own skeleton
(as `OSAKA` does), every bone a material of the patch uses must be a joint of that skin, the joints a
[rig patch](Rig-Patches.md) adds included, or the build fails naming the material and the bone. A patch for a model
without a skeleton (a garment) is checked against `OSAKA` instead.

## Materials, geometries and textures

- A material of the patch that is equal to a material of the model is reused.
- A different material is added. If another mesh of the model still uses a material with the same name but different
  content, the build refuses the patch and tells you to change it with a [material patch](Material-Patches.md) instead.
- A geometry of the patch that has the same name as a geometry used by a mesh that stays is refused. Geometry names default to
  `<mesh name>_<number>`, so they only collide when the names of the meshes themselves do not follow the pattern.
- The geometries and materials that only the replaced meshes used are dropped from the model.
- A texture the new meshes bring (as an image of the glTF) becomes a `textures/<name>` resource of the mod, as for a whole
  model. A texture record with the same name as one of the model but different content is refused.

## No physics in a patch

A mesh patch cannot carry `extras.openosaka.light` either: [lights](Rules.md#lights) belong to nodes, which a mesh patch does
not add.

A mesh patch cannot carry `extras.openosaka.physics` (capsules, volumes, body or cloth profile). The physics description
belongs to the whole model. The `[physics]` table of a [rig patch](Rig-Patches.md#physics) sets the body mesh, the head
mesh, the capsules and the hair; a model that needs volumes or cloth profiles of its own must ship `models/<MODEL>.glb`.
The build refuses a patch file that carries a description.

A patch that replaces the body mesh of a model must keep the 64-byte, four-weight vertices the body skin reads: weight four
bones per vertex, or set `extras.openosaka.influences` to 4 on the primitive. A cloth must keep the vertex size of its type
(see [Models](Models.md)).

## Order

Within one layer, the [rig patch](Rig-Patches.md) is applied first, then the mesh patch, then the material patch, so
`models/OSAKA.materials.toml` can recolour a material that `models/OSAKA.meshes.glb` of the same mod brought in. Across
layers, patches apply in load order, and a mod that replaces the whole model discards the patches of the layers below it
(see [Material Patches](Material-Patches.md), "Layering").

## Hair

Hair is the usual use of a mesh patch: replace `osaka2003EHairShape`. The hair guides (`hairMomiL` ... `hairBackCe`) belong
to the skeleton, so they stay as they are. `mod build` does not judge how the new hair moves; see
[Secondary Physics](Secondary-Physics.md) and [Troubleshooting](Troubleshooting.md).
