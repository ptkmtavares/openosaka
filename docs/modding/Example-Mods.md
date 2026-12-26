# Example mods

Five small example mods show how a mod looks. Four of them install; `invalid` is refused by design. A test run from a
repository checkout generates them. One of them, the text-only `material-tweak`, is transcribed below so you can copy it.
[`tanuki-leaf`](#tanuki-leaf) is a whole behaviour, [`teru-teru`](#teru-teru) a whole scene and [`mannequin`](#mannequin)
a whole body, all with their sources in the repository.

An end-to-end test of the project generates the examples by code from your imported base content (no Blender
involved). The binary files of these five (GLB, PNG, WAV, zip) are not stored in the repository: the test writes them on demand.

| Id | Files | What it shows |
|---|---|---|
| `garment-swap` | `models/CLOTH.glb` | Replacing a whole file. The garment `CLOTH` in another colour (a green `baseColorFactor`) and with the mesh 2 % larger. Its bones are the base ones, so it is bound to the `OSAKA` skeleton by bone name. See [Models](Models.md). |
| `material-tweak` | `models/OSAKA.materials.toml` | A material patch. Changes `rgba` of the material `maruKage_m0` of `OSAKA` without touching the rest of the model. See [Material-Patches](Material-Patches.md). |
| `hair-mesh` | `models/OSAKA.meshes.glb` | A mesh patch. The hair `osaka2003EHairShape` with three times the vertices (the copies are scaled 4 % and 8 % larger, so the new positions differ). The test runs 600 updates with it and checks that the hair guides move and that the hair vertices stay finite and within ten times the spread of the base hair; a variant with one vertex 5000 units away is rejected by the same check. See [Mesh-Patches](Mesh-Patches.md). |
| `sound-texture` | `textures/WHITETEX.png`, `sounds/HELI2.wav` | PNG and WAV inputs. An 8x8 PNG in place of a base texture and a mono 22 050 Hz WAV of half a second in place of the `HELI2` sound; `mod build` converts them to KTX2 and 48 kHz Opus. See [Textures-and-UI](Textures-and-UI.md) and [Sounds](Sounds.md). |
| `invalid` | `models/OSAKA.glb` | What is refused. `OSAKA` without its `DynamicsBone` node. `mod add` stops with an error that names `models/OSAKA` and `DynamicsBone`, and nothing is installed. Next to it, `invalid-zip-slip.zip` (an entry named `../x`) is refused by that name. |

Every example's `mod.toml` has the same shape, for example `id = "material-tweak"`, `name = "Example material-tweak"`,
`version = "1.0.0"`.

The test installs `garment-swap`, `hair-mesh`, `material-tweak` and `sound-texture`, in that order, into a scratch mods
directory and runs the game for 600 updates with all four. The order matters when mods touch the same model: a material
patch in a later layer sees the materials that an earlier mesh patch brought.

## Generate them

From a checkout of the repository, set `OPENOSAKA_CONTENT` to your imported content and
`OPENOSAKA_EXAMPLES_OUT` to a **new directory** inside an existing parent:

```sh
export OPENOSAKA_CONTENT=/path/to/imported/content
export OPENOSAKA_EXAMPLES_OUT=/path/to/new/examples
cargo test -p openosaka-app --offline --test it \
  content::mods::examples::the_valid_example_mods_install_together_and_the_invalid_ones_are_refused -- --ignored
```

The test writes five mod folders and `invalid-zip-slip.zip`. It refuses to overwrite an existing directory. Without
`OPENOSAKA_EXAMPLES_OUT` it writes only to temporary test storage. The test source is
`crates/openosaka-app/tests/it/content/mods/examples.rs`.

Then install one:

```sh
openosaka mod add "$OPENOSAKA_EXAMPLES_OUT/material-tweak"
openosaka mod list
```

## `material-tweak`

`mod.toml`:

```toml
api = 5
id = "material-tweak"
name = "Example material-tweak"
version = "1.0.0"
```

`models/OSAKA.materials.toml`:

```toml
# One entry per material, matched by name.
[[material]]
name = "maruKage_m0"
rgba = [0.2, 0.4, 0.6, 1]
```

The first steps of [Your-First-Mod](Your-First-Mod.md) build this same mod by hand.

## `tanuki-leaf`

A tanuki changes shape with a leaf on its head, and Osaka has a leaf and a head. The TV shop sells the leaf for 300 yen.
Once she owns it she sometimes puts it on, makes a seal with her hands and waits for something to happen. Usually she
then looks herself over, looks around and takes it off. Now and then she is sure it worked, and does the monkey dance
with a cat's mouth.

The folder is
[`docs/modding/examples/tanuki-leaf`](https://github.com/ptkmtavares/openosaka/tree/main/docs/modding/examples/tanuki-leaf)
in the repository. Its clips are poses over clips of the game, so compile them from your imported content before you
install:

```sh
cd docs/modding/examples/tanuki-leaf
openosaka mod clip compile seal.clip.json anims/tanukiSeal.glb
openosaka mod clip compile check.clip.json anims/tanukiCheck.glb
openosaka mod add .
```

To watch the trick without waiting for it, put these calls in `leaf.jsonl`, outside the mod folder, and play them in the
window with `openosaka play --scenario leaf.jsonl`:

```json
{"tool": "world_start", "args": {"seed": 1}}
{"tool": "item_grant", "args": {"key": "tanukiLeaf"}}
{"tool": "force_script", "args": {"script": "tanuki-leaf:nothing"}}
{"tool": "world_step", "args": {"passes": 600}}
```

| File | What it shows |
|---|---|
| `rules/tanuki.luau` | A shop item with a card of two written lines, an accessory with its own model on a joint, `a.wear` and `a.unwear`, two actions, a marker that plays a sound of the game, a choice of the mod's own and a condition on what she owns and did last |
| `models/TANUKILEAF.gltf` | The leaf, a text glTF in rig units |
| `seal.clip.json`, `check.clip.json` | Two clips written as [keys over a base pose](Animations.md#editing-a-clip-as-json) |
| `ui/sticker_tanukiLeaf.png` | The sticker of the menu |

The rules:

```lua
{{#include examples/tanuki-leaf/rules/tanuki.luau}}
```

The seal starts from the pose of a clip where her hands are already at her chest, so the file only tilts her head, shakes
her and closes her eyes:

```json
{{#include examples/tanuki-leaf/seal.clip.json}}
```

The `position` and `rotation` of the accessory were set by looking at it from four sides:

```sh
openosaka debug preview --item tanukiLeaf --out preview
```

## `teru-teru`

A teru teru bozu is a cloth doll hung at a window to ask for good weather, and an old song promises it a golden bell.
Osaka has one that comes to life. Once a day at most, she rings the bell and asks it for something: a sunny day, a Sunday
or takoyaki. The doll answers with the sun, at once. She walks away and thinks about it.

It is a scene with a second character, a thing in her hand, light, sound, particles, a camera shot and speech. All of
it is text except the sound of the bell. The folder is
[`docs/modding/examples/teru-teru`](https://github.com/ptkmtavares/openosaka/tree/main/docs/modding/examples/teru-teru)
in the repository, and it installs as it is:

```sh
cd docs/modding/examples/teru-teru
openosaka mod add .
```

Watch it again and again in a window while you change it, or film it with its sound:

```sh
openosaka mod dev . --script teru-teru:visit
openosaka debug record --script teru-teru:visit --out teru.mp4
```

| File | What it shows |
|---|---|
| `places.toml` | [The spots](Mod-Layout.md#places) that models, clips and rules share: where she stands, the doll, the stool, the sun and her wrist at the bell |
| `models/TERUBOZU.shapes.toml` | [The doll](Shapes-and-Particles.md#shapes): a node to stand on, one that hops and one for the head |
| `models/GOLDBELL.shapes.toml` | The stool and the bell, which hangs from a node that goes into her hand |
| `models/TERUSUN.shapes.toml` | The sun, with [a light](Rules.md#lights) on a node of its own |
| `models/SUNSPARKS.particles.toml` | [A burst](Shapes-and-Particles.md#bursts) of sparks |
| `anims/*.json` | Six [clips](Animations.md#editing-a-clip-as-json) that follow one another. Each moves her and the doll together and starts on the pose the one before ends with |
| `rules/teru.luau` | Props, actions with [events](Rules.md#events-of-an-action), the script, [a wish that is never the last one](Rules.md#a-pick-that-does-not-repeat) and an ending on [any spot of the floor](Rules.md#where-a-clip-plays-and-which-way-she-faces) |

The clip where she rings the bell:

```json
{{#include examples/teru-teru/anims/teruRing.json}}
```

- Her hand starts at the place `grip`, where the clip before it leaves her wrist, and the `wrapper` action hangs the
  bell from that hand as this clip begins. The stool stands so that the bell is already between her fingers there.
- `osakaHandlingR` is the node in her hand that holds the bell. Its rotation keeps the bell upright while her arm
  turns, and is the same at the end of one clip and the start of the next. The last clip takes it back to its rest.
- `teruBob` and `teruHead` are the doll's, in the same file and on the same frames as her arm, so it hops to the bell.

The rules:

```lua
{{#include examples/teru-teru/rules/teru.luau}}
```

`openosaka debug audit jumps --script teru-teru:visit --out jumps` found the bell jumping to the stool as she let it go,
which is easy to miss at full speed. The one jump it still lists is the game's own turn as a walk begins.

## `mannequin`

A wooden artist's doll lives in the room instead of Osaka. [Replacing Osaka](Replacing-Osaka.md) explains the steps it
follows. The folder is
[`docs/modding/examples/mannequin`](https://github.com/ptkmtavares/openosaka/tree/main/docs/modding/examples/mannequin) in the
repository, and the mod in it installs as it is:

```sh
cd docs/modding/examples/mannequin
openosaka mod add mod
```

| File | What it shows |
|---|---|
| `fit.py` | Reads the joints of your imported `OSAKA.glb`, places every part by them and draws the faces. Python 3.11, no packages |
| `mod/models/OSAKA.rig.toml` | Her hair hidden, four joints for a ponytail and the strand that lets it fall |
| `mod/models/OSAKA.meshes.glb` | The doll, in place of the mesh of her body |
| `mod/models/OSAKA.materials.toml` | The image or colour of each material; the face uses `OSAKA_FACE_1`, which the game swaps |
| `mod/textures/` | The twelve faces and two images of wood |
| `mod/rules/body.luau` | A body of its own, so none of the game's clothes shows, and two garments that fit it |

The rig patch:

```toml
{{#include examples/mannequin/mod/models/OSAKA.rig.toml}}
```

## Other tests of the same file

`mods_end_to_end.rs` also covers these cases: a stale mod is left out with a warning and the
game starts ([Installing-Mods](Installing-Mods.md)); a mod that passes `mod build` but breaks the scene (a garment bone
that no longer exists) makes the game start again with the base content only; a mod prop that carries its own physics
volume joins the collider world; and volumes beyond the 64 the world holds are skipped with a warning
([Troubleshooting](Troubleshooting.md)).
