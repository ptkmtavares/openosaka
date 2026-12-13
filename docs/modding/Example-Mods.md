# Example mods

Five example mods show how a mod looks. Four of them install; `invalid` is refused by design. A test run from a repository
checkout generates them. One of them, the text-only `material-tweak`, is transcribed below so you can copy it.

An end-to-end test of the project generates the examples by code from your imported base content (no Blender
involved). The binary files (GLB, PNG, WAV, zip) are not stored in the repository: the test writes them on demand.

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

## Other tests of the same file

`mods_end_to_end.rs` also covers these cases: a stale mod is left out with a warning and the
game starts ([Installing-Mods](Installing-Mods.md)); a mod that passes `mod build` but breaks the scene (a garment bone
that no longer exists) makes the game start again with the base content only; a mod prop that carries its own physics
volume joins the collider world; and volumes beyond the 64 the world holds are skipped with a warning
([Troubleshooting](Troubleshooting.md)).
