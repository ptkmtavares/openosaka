# Secondary Physics

Secondary physics makes the hair or clothes of your own model swing and not pass through the body or the furniture, for
example a skirt hung from the waist. A garment with no `physics` is simulated with the default `skirt` profile; set
`physics` to change that.

Hair and clothes react to the body and to the room. The game describes the things they react to with a small set of data
carried in `extras.openosaka.physics` (see [Model Extras](Model-Extras.md); `extras` is the free-form data field of a glTF
file, a common 3D format):

- capsules: the body, a segment between two bones with a radius (a bone is a moving point of the skeleton);
- volumes: the furniture, the box of a mesh of the model (a mesh is the 3D shape of a part);
- the body: the skinned mesh a garment is held outside of;
- the head: the mesh the hair is held outside of;
- cloth profiles: how one garment behaves.

All lengths are in the world units of the models.

## Replacement rule

A model that carries any `physics` block replaces the game's built-in description for its name as a whole (the built-in ones
are for `OSAKA`, `ROOM`, `KOTATSU` and `CHAIR`). A model without `physics` keeps the built-in one.
A mod that replaces `OSAKA` and writes `physics` for one capsule therefore loses all the other built-in capsules, the
volumes and the body mesh. Describe the whole thing, or none of it. The [`[physics]` table](Rig-Patches.md#physics) of a rig
patch is the exception: it replaces only the blocks it names.

A garment with no `physics` is simulated with the default `skirt` profile.

## Where each block goes

| Where | Block | Meaning |
|---|---|---|
| a material that has `cloth` | `physics: { ... }` | the cloth profile of that material (see below) |
| a node (a bone, an empty or a mesh) | `physics.capsule` | a capsule from the bone of this node to the bone `to` |
| a node with a mesh | `physics.volume` | the box of the node's mesh is a volume of the room |
| a node with a mesh | `physics.body` | this mesh is the body the garment is held outside of |
| a node with a mesh | `physics.head` | this mesh is the head the hair is held outside of |

A node's `physics` block accepts only the keys `capsule`, `volume`, `body` and `head`. The last three on a node without a mesh are
refused. `physics: {}` is a valid explicit empty description (it replaces the built-in one with nothing).

### Capsule

`physics.capsule` is `{ "to": "boneName", "radius": 5.0, "meets": ["dress"], "ignore_skin": false }`:

| Key | Meaning |
|---|---|
| `to` | Required. The bone at the other end. Both bones (this node and `to`) must exist in the model |
| `radius` | Optional, 0.01 to 100. Without it the game derives the radius from the skin of the actor when it loads: the 90th percentile of the distance, in the bind pose, of the vertices this bone carries the most, to the segment. It needs at least 8 such vertices and a bind matrix on both bones, otherwise the capsule is skipped with a warning |
| `meets` | Optional list with `"hair"` and/or `"dress"` (at most two). It says who collides with the capsule. Without it the capsule is for the dress, and a garment that has a point pinned to the body inside the capsule does not collide with it (a skirt hung from the waist cannot collide with the waist). With a list, the list is taken as written, with no such exception; the hair never has the exception |
| `ignore_skin` | Optional boolean. With `true`, the garment's hold on the body skin ignores the skin carried by the two bones of the capsule and every bone below them in the skeleton (for an arm: the hand and the fingers) |

A model has at most 26 capsules.

### Volume

`physics.volume` on a node with a mesh makes every geometry of that mesh a volume of the room. Its value is:

- `"whole"` (or `true`): the whole bounding box of the geometry;
- `{ "top": t }`: only the top `t` units, `t` from 0.01 to 100 (the box reaches below its own bottom when the mesh is flatter than `t`);
- `{ "cut": "whole" }` or `{ "cut": { "top": t } }`: the same two forms, written the long way.

A model has at most 64 volumes. A volume follows the node of its mesh, so furniture that the game hides or moves takes it along.
The world as a whole also holds 64 volumes; the base ones are placed first and a mod's volume that does not fit is skipped with a warning.

### Body

`physics.body: true` (or `1`) marks the mesh of the node as the body skin. A model has one; a second one is refused. The body
mesh must have the 64-byte, four-weight vertices of the base body (the converter writes them for a marked mesh of a whole model;
see [Models](Models.md)). A [mesh patch](Mesh-Patches.md) that replaces the body mesh has to keep that layout.

### Head

`physics.head: true` (or `1`) marks the mesh whose triangles on the `head` joint hold the hair out. Without one the game reads
those triangles from the body mesh. The hair is pushed along the normals of this mesh, so a face whose normals are bent for an
even light pushes it the wrong way: give the hair a head of its own with true normals. The mesh works while it is
hidden, so it can be a plain hull that is never drawn. A model has one; a second one is refused.

## Cloth profile

`physics` on a material with `cloth` is a profile. Every field is optional, and `class` only fills in the defaults: a field you
write wins.

| Field | Range | Default (`skirt`) |
|---|---|---|
| `class` | `"skirt"` or `"free"` | `"skirt"` |
| `meets` | list of `"hair"`, `"dress"` (at most 2) | `["dress"]` |
| `clearance` | 0 to 2 | 0.05 |
| `friction` | 0 to 1 | 0.5 |
| `stick` | 0 to 16 | 4.0 |
| `max_push` | 0.1 to 16 | 1.5 |
| `drag` | 0 to 2 | 0.5 |
| `passes` | whole number, 1 to 4 | 1 |
| `compression` | 0 to 1 | 0.05 |
| `retain` | 0 to 1 | 0 |
| `gravity` | `"shared"` or `"world"` | `"shared"` |
| `drape` | object or `null` | see below |
| `swing` | object or `null` | see below |
| `silhouette` | a number, an object or `null` | see below |
| `skin` | object or `null` | see below |
| `sleep` | object | see below |

On a profile, `meets` lists which capsules (by their tag) the garment collides with. `clearance` is the thickness the cloth keeps from a
surface, `friction` and `stick` set how contacts rub, and `max_push` and `drag` bound how deep a body shape may push a point.

`"free"` is a free garment such as a ribbon: world gravity (`"world"`), and no `drape`, `swing`, `silhouette` or `skin`. Everything
else is the skirt's.

An object field overrides the preset's block field by field. `null` switches the block off. For a `free` garment, writing one of
these four blocks switches it on, starting from the skirt's values.

| Block | Fields (range) | Skirt values |
|---|---|---|
| `drape` | `hold` (0 to 1), `lag` (0 to 4) | 0.15, 2.2 |
| `swing` | `frequency` (0 to 1), `damping` (0 to 4), `carry` (0 to 1), `slack` (0 to 1000), `limit` (0 to 1000), `sharpness` (whole, 0 to 8) | 0.12, 0.7, 0.5, 0.5, 2.0, 2 |
| `silhouette` | a number is the `distance`; or an object with `distance` (0 to 1000) and `rigid_near` (0 to 1000) | 10, 18 |
| `skin` | `offset` (0 to 16), `rows` (1 to 16), `tightness` (0 to 16) | 1, 3, 1.1 |
| `sleep` | `motion`, `moved`, `drift` (each 0 to 16), `after` (whole, 0 to 1000), `swing` (`[offset, speed]`, each 0 to 16) | 0.05, 0.02, 0.1, 3, [0.3, 0.02] |

`drape` hangs the garment from the pose: the hips carry it, and a thigh raised more than 20 degrees lifts the part below its hip
joint, so a skirt lies on the lap when she sits down and falls again when she stands. `hold` is the share of the way to that
place a point is drawn in one update, and `lag` is how far the hem leans behind her when she moves, as a multiple of the
`swing`. A garment modelled wider than 40 degrees from the vertical, such as a tutu, hangs at 40 degrees. Set `drape` to `null`
for a garment that does not follow the legs, such as a cape: it then hangs by gravity, its links and its contacts alone.

`skin` holds the garment outside the body it covers. The game finds that skin once, in the bind pose (the pose the model was
bound to the bones in): each vertex of the body mesh is tied to the triangle of cloth in front of it, within 20 units, and that
triangle is kept `offset` units off the vertex, or closer when it was modelled closer. Model the garment around the body in the
same bind pose: cloth that is inside the body there covers nothing. `rows` and `tightness` let the capsules hold the rows next
to the pins closer to the body than the rest.

`gravity: "shared"` is the original's gravity plus the force of the leg helpers; `"world"` is the original's constant gravity
alone. The model has at most 64 profiles. A profile for a material that has no `cloth` is refused.

`mod build` refuses unknown keys, wrong types, numbers out of range and non-finite numbers, naming the material or
the node.

A skirt is the right start for any garment that hangs from the body. Change one field at a time and look at the result in the game.

## Links without `groups`

A cloth with no `groups` (the normal case from Blender, which cannot write vertex indices) gets its links when the game builds it:

- every edge of every triangle becomes a link, once; degenerate and repeated triangles are discarded;
- vertices the exporter duplicated (UV seams, hard edges) that sit at the same place (within 0.01 units of the mesh) and have the
  same bones and weights are welded by links of zero length, so the garment does not tear along the seam.

The mesh needs at least one triangle. If you list `groups`, the game uses what it says instead (and its length must match the
vertices). Use `groups` for links the mesh does not give you, such as a brace between two rows. A cloth geometry has at most
4096 vertices.

## Refusals and warnings

`mod build` refuses, naming the material or node:

- unknown keys, wrong types, out-of-range numbers;
- more than 26 capsules, 64 volumes or 64 profiles in a model; names longer than 256 bytes;
- a cloth with more than 4096 vertices, or with no link at all (`groups` with no target, or no `groups` and no triangle);
- a `dynamics_bone` that is not in the material's palette;
- a cloth of type 6 whose vertices are not 56 bytes (weigh at most two joints per vertex) or of type 7 whose vertices are not
  60 bytes (three);
- a body mesh that does not have 64-byte vertices;
- a capsule, volume, body, head or strand of hair that names a bone, geometry or mesh the model itself does not have;
- `physics` in a mesh patch (use the whole model).

`mod build` checks the description against its own model. When the game builds the world, it skips a collider that a mod's
description names and the actor cannot resolve, and prints one line on the terminal (standard error) for each:

```text
warning: <mod>/<model>: collider capsule <from>-><to> skipped: bone <name> is missing
```

The rest of the physics runs. The same happens for a capsule whose radius cannot be derived and for a volume that does not fit
in the 64 of the world. On a base model the same condition is an error, since the built-in description has to resolve.

## Hair

The hair hangs on the 16 guides that [the actor contract](Models.md#the-actor-contract) names. A guide strand starts at a root
the head carries. At rest the two front strands (`hairMomiL`, `hairMomiR`) keep the place they were modelled in and the five back
ones hang straight down from their roots, all in the frame of the head: when she lies down, the hair lies with her head. Short hair
looks right that way. Long hair stands off the head like a stick, and `hang` lets it fall.

### The `hair` table

A [rig patch](Rig-Patches.md) sets it:

```toml
[physics.hair]
hang = { hairMomiL = 1.0, hairMomiR = 1.0 }

[[physics.hair.strands]]
joints = ["ponytail1", "ponytail2", "ponytail3"]
radius = 4.0
hang = 1.0
```

| Key | Meaning |
|---|---|
| `hang` | How much of the head's tilt a guide strand does not follow, 0 to 1, by the name of its root: `hairMomiL`, `hairMomiR`, `hairBackLA`, `hairBackRA`, `hairBackLB`, `hairBackRB`, `hairBackC`. 0, the default, follows the head. With 1 the strand rests as it does under an upright head, whatever way she leans; it still turns with her |
| `strands` | Up to 16 strands of the model's own, beside the guides |

A strand of the model's own is a chain of 2 to 16 joints of the skin, each the child of the one before. The parent of the first
one carries it: usually `head`, but a ribbon can hang from a hand. The other joints swing like the guides, with the same wind from the
electric fan and the same contacts, and each joint is turned to point at the next. Weight the mesh to the joints; the last joint
only marks the tip, so weight nothing to it.

| Key | Meaning |
|---|---|
| `joints` | Required. The names from the root to the tip. A guide of the game's hair, a joint that holds a guide, a joint in two strands, two joints at one place and a strand whose root is under a guide or under another strand are refused |
| `radius` | Required, 0 to 32. How far the strand keeps from a surface, in room units: 16.66 of them are one rig unit |
| `hang` | 0 to 1, as above. The default is 1 |

Put the joints in the middle of the hair they carry: a chain that runs straight to the tip of a curved tail passes through the
arms, which push the whole tail out.

Look at a long strand while she lies down: `debug preview --action roll03`, or `--script sleep --option automatic_camera=true`,
which follows her to bed. With a `hang` of 1, a strand longer than the head is high rests under the floor or inside the
mattress, and the contact bows it up into an arc; a smaller `hang` lays it along her.

Both need the setting `secondary_physics`. Without it the guides move as in the original game and the joints of a strand of the
model's own keep the pose they were modelled in.

### Contacts

The game measures the strip vertices carried by each guide strand. The front strands use their thickness toward the
contact for body collisions and keep their full half-width for room collisions. The back strands use a fraction of
their half-width in both cases. The widths of the guide strands cannot be set from glTF.

The loose guides and the middle of each segment also collide with the head. This surface comes from triangles in the
descriptor's [head mesh](#head), or its body mesh when it names none, whose vertices are carried primarily by the `head` joint. The
roots stay pinned. If the model
has no such skin, the hair still collides with the capsules and room volumes.

A strand whose root is inside a room volume (inflated by the strand's half-width) is not held out of that volume. This is
what lets the hair of a head lying on the bed or kneeling at the floor settle instead of shaking between the root and the
surface: it lies on the surface as far as it can and may cross it.

## What `mod build` does not prove

`mod build` checks names, indices and limits. It does not check that hair or cloth behaves well. A hair mesh with a stray
vertex far away, or a skirt with the wrong dynamics bone, can still look wrong. See [Troubleshooting](Troubleshooting.md).
