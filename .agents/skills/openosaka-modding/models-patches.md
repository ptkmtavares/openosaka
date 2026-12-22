# Models and patches

Read [`Models.md`](../../../docs/modding/Models.md), [`Model-Extras.md`](../../../docs/modding/Model-Extras.md) and [`Blender-Guide.md`](../../../docs/modding/Blender-Guide.md). Use the material and mesh patch pages for their exact matching and merge rules. [`Room-and-Rig.md`](../../../docs/modding/Room-and-Rig.md) gives axes, the room and rig scales, facing, furniture positions and how to read `mod targets --model`.

- Recolour, change material parameters, or point an existing material at a different image with a [material patch](../../../docs/modding/Material-Patches.md). Match the material by name and verify that an added texture has a consumer.
- Use a [mesh patch](../../../docs/modding/Mesh-Patches.md) for targeted geometry or hair mesh replacement. Match nodes, materials and palette bones as the patch contract specifies. Compare the merged model, not the patch in isolation.
- Use a whole model for rig or physics changes, or when replacing the actor, room, furniture, props or entire garment. Retain required actor nodes, driven joints and cue nodes. Check axes, skin weights, bone palettes, external bones and `extras.openosaka`; garment binding relies on the actor's bone names. Use [Secondary physics](physics.md) for model descriptors.
- From Blender, export with `export_apply` and `export_extras` on ([Blender Guide](../../../docs/modding/Blender-Guide.md#from-a-script)); the defaults drop modifiers and `openosaka` properties without a build error. The game ignores emission and draws both sides of a face. Skinned garments and actor clips from a real export are untested: capture them.
- A source glTF can have companions under `models/`. Include all its buffers and images, or export a self-contained GLB. Keep authoring files outside the package unless the importer accepts them.

Verify the merged model in its intended load order. Inspect a pose that exercises the changed joints, existing garments with a new actor, or the actual ownership, shop or room state that displays the model.
