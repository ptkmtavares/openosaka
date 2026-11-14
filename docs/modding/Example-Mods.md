# Example mods

An end-to-end test of the project generates five example mods by code from your imported base content (no Blender
involved). The binary files (GLB, PNG, WAV, zip) are not stored in the repository: the test writes them on demand.
The text-only mod, `material-tweak`, is transcribed below so you can copy it.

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

From a checkout of the repository, with the imported content in `<content>`:

```sh
OPENOSAKA_CONTENT=<content> cargo test -p openosaka-app --release --offline --test it -- --include-ignored mods_end_to_end::export_the_example_mods
```

(`--offline` only avoids network access when the dependencies are already downloaded.) The test writes the five mod
folders and the zip to `$OPENOSAKA_RUNTIME/mods/examples/` when the environment variable `OPENOSAKA_RUNTIME` is set,
and otherwise to `openosaka-example-mods` in the temporary directory of your system (`/tmp/openosaka-example-mods` on
Linux unless `TMPDIR` says otherwise). It first **deletes and rewrites** those folders. The test source,
`crates/openosaka-app/tests/it/mods_end_to_end.rs`, also shows how each example is built.

Then install one:

```sh
openosaka mod add $OPENOSAKA_RUNTIME/mods/examples/material-tweak
openosaka mod list
```

or, without `OPENOSAKA_RUNTIME`, `openosaka mod add /tmp/openosaka-example-mods/material-tweak`.

## `material-tweak`

`mod.toml`:

```toml
api = 1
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
