# Material Patches

A material patch changes the colour, transparency, texture or shader of part of an existing model without replacing it.
For example, you can turn one material of `OSAKA` blue. A material is the part of a model that says which colour and
texture a surface uses.

A material patch is the file `models/<MODEL>.materials.toml`, for example `models/OSAKA.materials.toml`. It is the smallest
possible mod; see [Your First Mod](Your-First-Mod.md).

```toml
# One entry per material, matched by name.
[[material]]
name = "maruKage_m0"            # the material to change
rgba = [0.2, 0.4, 0.6, 1.0]     # optional: replacement colour, alpha in 0..1
alpha = 0.5                     # optional: replacement alpha only
texture = "textures/MYTEX"      # optional: a texture of this mod or of the base
effect = "my-mod--glow"         # optional: a shader of this mod or of an earlier one
maps = ["textures/MYMASK"]      # optional: textures the shader reads
```

To find the names of the materials and textures of a base model, open `<content>/base/models/<MODEL>.glb` in a glTF viewer
or text inspector: the material names are the `materials[].name` values. (glTF is a common 3D file format; a GLB is glTF in
one file.)

## Fields

| Key | Type | Meaning |
|---|---|---|
| `name` | string, required | Name of the material. It applies to every material of the model with that name (a skinned material is cloned per bone palette, and the copies share the name). The match is exact, including case. |
| `rgba` | four numbers | The new colour. Every number must be finite and the alpha (the fourth) must be in 0..1. |
| `alpha` | number in 0..1 | The new alpha. When `rgba` is also given in the same entry, `alpha` is applied after it. |
| `texture` | string | `textures/<name>`, with a name that has no folder: no `/` or `\` after the prefix. The texture must exist in this mod or in a layer below it. |
| `effect` | string | A [shader](Shaders.md), `<mod>--<slug>`, that draws the material. It must be in this mod or in a layer below it. |
| `maps` | list of one or two strings | [More textures](Shaders.md#more-textures) for the shader, each written as `texture`. The material needs an `effect`, from this entry or from before it. |

- A file may hold any number of `[[material]]` entries, and an entry may set any subset of the optional keys. A file
  with no entries is accepted and changes nothing.
- Entries are applied in file order, so a later entry for the same material overrides an earlier one.
- Unknown keys are refused, `transparency` included. There is no separate transparency key: the game decides blending and
  transparency only from the alpha (`rgba[3]`). It blends when the alpha is not 1.
- A `name` the model does not have is an error that names it, and then none of the entries of the file is applied.
- `texture` sets the texture of the material (it must exist, see above).

## Layering

Patches are applied per layer, in load order, starting at the layer that provides the model's GLB:

1. the model as the providing layer ships it (the base, or a mod that replaces the whole model);
2. for that layer and every layer above it: first its [rig patch](Rig-Patches.md), then its
   [mesh patch](Mesh-Patches.md), then its material patch.

Consequences:

- A patch in a mod later in `order.txt` than a whole-model replacement is applied on top of that replacement.
- The game discards a patch in a mod below a mod that replaces the whole model. `openosaka mod list` shows it as a
  conflict and the replacing mod wins.
- Two mods that patch the same model do not conflict: both apply, in order. If both change the same material, the
  later one wins field by field.
- A material patch sees the materials that earlier mesh patches brought in.
- The merged model is checked against the model contract after the patches (see [Models](Models.md)). `mod build` refuses a
  patch that makes it fail, and the game skips a mod that fails when it is applied, with a warning (see
  [Troubleshooting](Troubleshooting.md)).

`openosaka mod add` and `openosaka mod build` validate the patch: a typo in a key, a colour out of range, a
material the model does not have, or a texture or shader that does not exist stops the build and names the file and the
material.
