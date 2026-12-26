# Replacing Osaka

A mod can put a character of yours in the room in Osaka's place. Her clips move it, the twelve faces are yours, and the mod
holds only what you made.

The [`mannequin`](Example-Mods.md#mannequin) example does all of it: a wooden doll with twelve faces, a ponytail that
falls and a wardrobe of its own. Its script places every part by the joints of the skeleton, so you can change the shapes and
build it again.

## What to ship

Ship a [rig patch](Rig-Patches.md) and a [mesh patch](Mesh-Patches.md), not `models/OSAKA.glb`. A whole model that keeps
her accessories or her shadow carries meshes of the original game, and you may not share those.

| File | Holds |
|---|---|
| `models/OSAKA.rig.toml` | Joints moved to fit, her hair hidden, joints for your hair |
| `models/OSAKA.meshes.glb` | A mesh named `osaka2003EShape`: your body and head |
| `models/OSAKA.materials.toml` | The image of each material |
| `textures/OSAKA_FACE_1.png` to `OSAKA_FACE_12.png` | The faces |
| `rules/*.luau` | A `body` of your own and the clothes made for it |

If the character or its model is not yours, its license decides whether you may share the mod, and the `mod.toml` and
`README.md` of the mod are the place to credit it.

## Measure first

```sh
openosaka mod targets --model OSAKA
```

It prints where every joint rests, relative to its parent, in rig units. She stands with her arms straight out, facing +z,
with the floor at y = 0. The joints you fit to are these. The ones on her right have an `R` where these have an `L`:

| Part | Joints |
|---|---|
| Trunk | `koshi` (hips), `spine1`, `spine2`, `neck`, `head` |
| Arm | `sholderL1`, `udeL1` (shoulder), `udeL2` (elbow), `teL` (wrist), `yubiL1` and `yubiL2` (fingers), `oyaL` (thumb) |
| Leg | `legL1` (hip), `LegL2` (knee), `ashiL1` (ankle), `ashiL2` (toes) |

Compare the length of each limb of your model with the distance between its joints before you draw a frame. The clips turn
the joints and were made for her proportions: her hand reaches a cup because the arm is that long.

- The game's clips write the position of `koshi` and `head`, so leave those two where they are.
- The other joints of the trunk and limbs only turn, so a `[[node]]` can move them: shoulders closer together, ankles closer
  to the floor.
- Pose your model like the rig, arms out and feet turned as hers are, before you weight it. A model that stands
  straight walks with its feet turned in.

## Fit the body

Weight each vertex to the joints beside it. The game reads four weights per vertex of this mesh: when no vertex uses four, set
`extras.openosaka.influences` to 4 on each primitive, or the build refuses it. Three places show a mistake first:

- **Feet.** The soles belong at y = 0 at rest. A shoe that ends where `ashiL2` starts needs no weight on it.
- **Neck.** Weight the chin to `head` alone. One that shares `neck` stretches at every nod.
- **Head.** Her hats, ears and glasses are made for her head. If yours has another size, move and scale `headAcce`, which
  carries them, in the rig patch. `capNeneko`, a skinned cap, is the exception: it stays where it is.

Leave the material names of the game out of your mesh. The game's clothes set images on `osaka2003E_m0` and its neighbours,
and those images are drawn for her.

## Draw the faces

The game swaps the image of the material that uses `textures/OSAKA_FACE_1`. Give that image to the material of your face in
`OSAKA.materials.toml` and ship all twelve; [the table of faces](Clips-and-Faces.md#faces) says what each has to show. A face you leave
out is hers, on your head.

Lay the image flat on the front of the head. A triangle with some corners on the front and some behind sweeps across the
image and shows specks of an eye at the temple: let a triangle take the image whole, or read a plain corner of it.

## Hair

Hide hers with `hidden = true` on `osaka2003EHair`. Then either weight your hair to the game's guides, or add
[strands of your own](Secondary-Physics.md#the-hair-table) with `[[joint]]` and `[[physics.hair.strands]]`. Give a long
strand a `hang` of 1, or it stands off the head when she lies down.

The head that hair rests on is read from your body mesh. If you bend the normals of the face for an even light, name another
mesh as the [head mesh](Secondary-Physics.md#head).

## Clothes

Declare a [`body`](Rules.md#a-body-of-your-own). None of the game's clothes fits it, so the game neither draws nor sells them,
and you need no rule to hide them. `clothDefault` has to fit, because the game falls back to it. Let `clothPink` fit too:
hirahira mode never wears `clothDefault`.

Every garment that fits needs `alternative = 0`. With 1 the game shows `OSAKANAGASODE`, her body in long sleeves, which is a model
of its own: `jazi`, `jaziYellow` and `pajamaOrange` have it, so set the field when you take one of them over.

## Look and measure

```sh
openosaka debug audit fit --out fit
openosaka debug preview --face all --out faces
openosaka debug preview --action roll03 --out roll
openosaka debug preview --action stand --close feet --out feet
```

- `fit/fit-audit.md` measures the soles, the hair and every accessory on the head beside the same measures of her own body.
  Aim for her numbers, not for zero.
- `roll03` rolls her on the floor, which shows what long hair does.
- Look at the close-ups before you pack. The game draws her small, and a full frame hides a gap at the neck.

Then test the ZIP you will share with a settings file and a mods folder of its own, so nothing you installed earlier covers
for a file you forgot. Write `test.toml` with the folder of your imported game, which `openosaka mod list` prints after
`Content:`. Leave out the `base` at its end:

```toml
[paths]
content = "/path/to/content"
mods = "test-mods"
saves = "test-saves"
```

```sh
openosaka mod build --config test.toml --check my-character --pack my-character.zip
openosaka mod add --config test.toml my-character.zip
openosaka play --config test.toml
```

## Common problems

| You see | Cause |
|---|---|
| `skipped: its radius cannot be derived from the skin` | Fewer than 8 vertices carry the named joint the most. The hair and clothes pass through that part. Weight at least 8 to it |
| The body bends in the wrong place | A joint rests away from the elbow or knee of your model. Move it in the rig patch |
| A moved joint jumps back during a clip | The clip writes its position. `mod build` warns and names the clip |
| Her face stays the same in every clip | The face material does not use `textures/OSAKA_FACE_1` |
| Her clothes show on your model | No `body` is declared, so every garment of the game fits |
| Hats float or sink | The head is smaller or larger than hers. Scale `headAcce` |
