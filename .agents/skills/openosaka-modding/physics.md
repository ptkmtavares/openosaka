# Secondary physics

Read [`Secondary-Physics.md`](../../../docs/modding/Secondary-Physics.md), [`Models.md`](../../../docs/modding/Models.md) and [`Model-Extras.md`](../../../docs/modding/Model-Extras.md) before editing model extras.

- Choose the descriptor part that controls the effect: node capsules, room volumes, body or head contact mesh, material cloth profile, or the `hair` table (`hang` for the guides, `strands` for joints the mod adds). Check live guides and contact geometry for hair; do not invent tuning fields absent from the format.
- When a model supplies an explicit descriptor it replaces that model's built-in descriptor as a whole. Inventory the capsules, volumes and body geometry to keep before writing even one block. The `[physics]` table of a [rig patch](../../../docs/modding/Rig-Patches.md#physics) replaces only the blocks it names; volumes and cloth profiles need the whole model. A mesh patch carries no physics.
- Give long hair a `hang` and watch it through an action that lies down. Hair and strands move only with `secondary_physics` on.
- Model a garment around the body in the shared bind pose: the skin hold ties each body vertex to the cloth in front of it there. Set `drape` to `null` on a garment that must not follow the thighs.
- Keep target bones, material palettes, cloth links and vertex layouts compatible. A descriptor that validates in its source model may still have a collider skipped when the actor cannot resolve a bone in the merged world.

Render a movement that reaches the contact under test and inspect the physics summary and stderr for missing bindings. Confirm cloth pins, body or room contacts and hair guides where relevant.
