# Troubleshooting

A mod may not show up in the game, may be skipped, or may be refused; the headings name these symptoms.

Start with this command:

```sh
openosaka mod list
```

It shows, for every installed mod, whether the game applies it (`ok`) or why it does not (`stale`,
`ignored: <reason>`). It also shows what each mod replaces and the conflicts between mods. `openosaka doctor` checks the
whole installation, including the mods, and prints a fix for each problem.

The game reads mods when it starts. After `mod add` or `mod build`, start the game again.
[`openosaka mod dev`](Your-First-Mod.md#6-let-the-game-follow-your-edits) does both while you edit.

## My change does not show up in the game

| Check | What to do |
|---|---|
| `mod list` says `stale` | The source changed since the last build. Run `openosaka mod build <id>`. |
| `mod list` says `ignored: not listed in order.txt` | Add the id to `order.txt`, one id per line. |
| The resource has no `(replaces base)` | The name does not match a base resource, so it was added as a new one. `mod build` warns when nothing uses it: check the spelling against `<content>/base` ([Mod-Layout](Mod-Layout.md#adding-versus-replacing)). |
| The resource is listed under Conflicts | Another mod later in `order.txt` provides the same resource and wins. Reorder `order.txt` or remove one of them. |
| You edited the folder you passed to `mod add` | `mod build` reads the copy in the mods directory, and `mod list` warns that the folder differs from it. Run `openosaka mod update <folder>`. |
| You changed `graphics.mipmaps` | It only takes effect at startup, and only for model textures ([Textures-and-UI](Textures-and-UI.md)). |

## A mod is skipped when the game starts

When a mod fails its checks, the game prints a line on stderr and carries on without that mod:

```text
mod `my-first-mod` ignored: the source changed since the last build; run `openosaka mod build my-first-mod`
```

The reasons and what to do:

| Message after `ignored:` | Cause and fix |
|---|---|
| `the source changed since the last build; run ...` | You edited, added or removed a file of the mod after the build (a `README` counts too). Run `openosaka mod build <id>`. |
| `no converted layer; run ...` or `no build.toml; run ...` | The mod is listed in `order.txt` but was never built, or `.built/<id>` was deleted. Run `mod build <id>`. |
| `build.toml api ... is not supported` | Run `openosaka mod build <id>` to convert the mod for this build. |
| ``source `<id>` or `<id>.zip` not found in <dir>; run ...`` | The source was deleted but its line is still in `order.txt`. Remove the line, or restore the source. |
| `mod.toml id ... does not match the folder name` | The `id` in `mod.toml` differs from the name of the folder or zip in the mods directory. Rename one to match the other, then `mod build`. |
| `its rules do not load: ...` | The rule files of the mod no longer load with the built-in rules and the mods before it. The text after it names the file and what failed. Fix the file, or the order of the mods, then `mod build` ([Rules](Rules.md)). The mods that require this one are skipped with it. |
| `its rules failed while playing: ...` | A rule function of the mod failed while the game ran, for example one that reads a gate another mod removed. The game started again without the mod. The text names the file and the error. Fix the function, or the order of the mods, then `mod build` ([Rules](Rules.md)). |
| `its rules name an asset the content lacks: ...` | A rule of the mod names a scene node, a texture, a model or a clip group that the content does not hold, for example because another mod replaced the model that had the node. The game started without the mod. Fix the name, or the order of the mods, then `mod build` ([Rules](Rules.md)). |

Lines about `order.txt` itself are also warnings: `order.txt line N: invalid mod id ..., ignored` and `order.txt line
N: mod <id> is listed again, the first position is kept`.

`mod list` and `mod build` print the same texts with a `warning:` prefix. The answers of `world_start` and
`world_state` in `openosaka debug run` and `debug mcp` carry them too, under `mods.ignored`, next to the mods that
apply under `mods.applied`.

## `mod add` or `mod build` refuses a mod

A refusal names the file, node or material that caused it, and `mod add` leaves nothing behind.

| Message | Fix |
|---|---|
| `mod.toml: api = ... is unsupported` | Set `api = 5` and use the files listed in [Mod-Layout](Mod-Layout.md). |
| `invalid mod.toml: unknown field ...` | Check the accepted keys in [Mod-Manifest](Mod-Manifest.md). |
| `mod.toml: invalid id "Bad" (use ...)` | Use lowercase letters, digits, `_` and `-` ([Mod-Manifest](Mod-Manifest.md)). |
| `mod <id> is already installed at ...; edit it there and run openosaka mod build <id>, or remove it first` | `mod add` never overwrites. Rebuild the installed copy, or remove it ([Installing-Mods](Installing-Mods.md)). |
| `notes.dat: unrecognized file (accepted: ...)` | Compare its path and format with [Mod-Layout](Mod-Layout.md). Documentation belongs at the root and must be named `README*`, `LICENSE*`, `CREDITS*`, `*.md` or `*.txt`. |
| `models/OSAKA: contract violation: OSAKA: materials patch names "x", which is not a material of the model` | A material patch names a material the model does not have. Material names are case-sensitive; take them from the model ([Material-Patches](Material-Patches.md)). |
| `models/X: material `m` names the texture `t`, but ...` | The material's `extras.openosaka.resource` (or a texture record) names an image the game cannot find. Embed the image as the material's `baseColorTexture`, or remove `resource` ([Model-Extras](Model-Extras.md)). |
| `unknown field transparency, expected one of name, rgba, alpha, texture` | A material patch takes only those four keys ([Material-Patches](Material-Patches.md)). |
| `textures/big.png: image 8193x2: each side must be between 1 and 8192 pixels` | Shrink the image ([Textures-and-UI](Textures-and-UI.md)). |
| `the rules of mod <id> do not load: ...` | A rule file has a syntax error, uses a name it cannot see, changes a rule that does not exist or a type that is not open to mods. The text names the file ([Rules](Rules.md)). |
| `rules: <type> <name> names the <asset> ..., which the content does not hold: field ...` | A rule names a scene node, a wardrobe or catalog texture, a model or a clip group that nothing holds, including the files this mod brings. Correct the name, or add the model, texture or clip that has it ([Rules](Rules.md)). |
| `sounds/HELI2.wav: truncated WAV: ...` | The file is cut short; export it again ([Sounds](Sounds.md)). |
| `<a> and <b> produce the same resource ...` | Two files in the mod map to one resource (`x.png` and `X.ktx2`, or `.wav` and `.opus`). Keep one. |
| `the mod.toml ID (...) does not match the folder or zip name (...)` | `mod build` needs the installed folder or zip to be named after the `id`. |
| A message naming `models/OSAKA` and `DynamicsBone` | The `OSAKA` model must keep the nodes the game needs ([Models](Models.md)). |
| `base content at ...; run openosaka import first` | There is no imported content at the directory shown. Run `openosaka import`, or pass `--content`. |
| `reading settings file ...: No such file or directory` | A file given with `--config` must already exist. |

For models, a refusal also names the node, mesh or material (for example a bone that does not exist, a material with
more than 28 joints, a cloth without links); [Models](Models.md), [Mesh-Patches](Mesh-Patches.md) and
[Secondary-Physics](Secondary-Physics.md) list the rules.

## The game starts with the base content only

If the game prints

```text
mod layer(s) `a`, `b` make the game fail to build: <error>; starting with the base content only
```

the mods passed `mod build` but the game could not assemble the world with them. The game tried once more with the
base content alone and started. The error says what failed (for example a missing bone). Fix the mod, or remove the
layer from `order.txt`, then run `mod build`. If the base content fails as well, that second error is what you see.

A typical cause: a later mod replaces the `OSAKA` model and drops a bone that a garment from an earlier mod uses.
`mod build` only re-checks the garments of the same mod, so the earlier mod's garment is not revalidated. Make the two
mods agree on the skeleton, or reorder them.

## The mod loads but looks wrong

`mod build` checks names, indices and limits. It does not prove that hair or cloth physics behaves well, or that a
model sits and faces the way you meant:

- Hair or cloth moves strangely, stretches or clips. The meshes were accepted but the physics profile
  does not suit them. Adjust the `physics` of the model ([Secondary-Physics](Secondary-Physics.md)) or the mesh itself.
- The model is rotated or in the wrong place. Axes and handedness of a glTF file are not converted. Export with +Y up
  and compare your axes with [the Blender Guide](Blender-Guide.md#axes).
- Something snaps, pops or blinks past too fast to see. `openosaka debug audit jumps` lists the updates where the picture
  jumps and the faces that flash by ([Asset-Recipes](Asset-Recipes.md#find-jumps-and-flashing-faces)).
- A garment does not follow the body. Garments are bound to `OSAKA` by bone name: check that the bones of the
  garment have the same names as the ones of `OSAKA` ([Models](Models.md)).
- A thing floats beside her hand. A clip is moving it with its own translation tracks, which `mod build` warns about.
  Hang it from the hand node with a `wrapper` action instead ([Props](Rules.md#props)).

## `mod dev` does not open a new window

| What it prints | What to do |
|---|---|
| `The window stays as it was` | The build or the scene failed; the lines above say why. Fix it and save. |
| `Waiting for a change; Ctrl+C ends` | No window is open yet, because the first build failed. Fix it and save. |
| nothing | Nothing of the mod changed: a hidden file, an editor backup or the same content again does not count. |

A mod that `requires` another one builds only when that one is installed: `mod add` it first. A scenario for `mod dev`
cannot name a `profile`, since nothing is saved; give her items with `item_grant`.

## `mod build` ends abruptly

The release build aborts on a panic, and the PNG decoder is a third-party library. If `mod build` or `mod add` stops with
no message while it converts images, suspect the last PNG it was reading: re-export that image. This cannot happen in the
game, which never reads a mod's PNG files ([Limits-and-Safety](Limits-and-Safety.md)).

## Still stuck

Run `openosaka doctor`. To attach a problem to a bug report, `openosaka report` packages a recorded session into a zip.
