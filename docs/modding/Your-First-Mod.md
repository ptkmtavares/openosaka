# Your first mod

You will build the smallest useful mod from an empty folder. It changes one material of the actor `OSAKA`:
`maruKage_m0`, the soft round shadow under her feet. You will tint it, install the mod, then edit it and rebuild.

You need the imported content (`openosaka import`, done once) and the `openosaka` program. Every command below was
run against the imported content of this repository; the outputs shown are what they printed.

> To try this without touching your real mods, add `--set paths.mods=/tmp/my-mods` to the `mod` and `play`
> commands (and, if the content is not in the default place, `--content <DIR>`). The mods then go to `/tmp/my-mods`
> instead of your settings' mods directory. Delete that folder when you are done.

## 1. Write the mod

Make a folder with two files. A mod is any folder that has a `mod.toml` at its root.

```sh
mkdir -p my-first-mod/models

cat > my-first-mod/mod.toml <<'EOF'
api = 1
id = "my-first-mod"
name = "My first mod"
version = "0.1.0"
EOF

cat > my-first-mod/models/OSAKA.materials.toml <<'EOF'
[[material]]
name = "maruKage_m0"
rgba = [0.2, 0.4, 0.6, 1.0]
EOF
```

(Any text editor works; the `cat` lines only save typing.)

- `mod.toml` names the mod. `api` is always `1`; `id` is the mod's identifier (lowercase letters, digits, `_` and `-`);
  see [Mod-Manifest](Mod-Manifest.md).
- `models/OSAKA.materials.toml` is a *material patch* for the model `models/OSAKA`. Each `[[material]]` entry picks a
  material of the model by `name` and changes it. Here `rgba` sets the colour, as red, green, blue and alpha between 0
  and 1. See [Material-Patches](Material-Patches.md) for every key.

## 2. Install it

```sh
openosaka mod add ./my-first-mod
```

```text
Content: .../content/base
mods:     .../mods
mod `my-first-mod` ("My first mod" 0.1.0) installed in .../mods/my-first-mod
order.txt: id appended at the end (last wins)
mod `my-first-mod`: 1 resource(s) converted
  models/OSAKA.materials
```

`mod add` copied the folder into the mods directory, checked it against the base content, converted it into
`.built/my-first-mod`, and appended `my-first-mod` to `order.txt`. If the mod had been refused, it would have printed
the reason and left nothing behind.

## 3. Check what the game will apply

```sh
openosaka mod list
```

```text
Mods (load order; last wins):
  1. my-first-mod "My first mod" 0.1.0 [ok]
     1 resource(s), 1 replace base content
       models/OSAKA.materials (replaces base)
```

`[ok]` means the game applies the mod. `(replaces base)` means the base content has that resource, so the mod
changes it.

## 4. Start the game

```sh
openosaka
```

Look at the floor under her feet: the shadow is tinted blue. The change is subtle, because the shadow is a dark
texture and `rgba` only changes its colour.

To check that the game starts with the mod without opening a window, run a short headless session (600 updates). It
prints the final state and exits with status 0; any problem with a mod would show up as a line starting with `mod `:

```sh
openosaka play --headless 600 --persistence off
```

(`--persistence off` keeps this check from writing a save file.)

## 5. Edit the mod and rebuild it

Edit the installed copy, `mods/my-first-mod/models/OSAKA.materials.toml`, and make the shadow disappear by adding an
`alpha` line:

```toml
[[material]]
name = "maruKage_m0"
rgba = [0.2, 0.4, 0.6, 1.0]
alpha = 0.0
```

Until you rebuild, the game skips the mod, because its source no longer matches what was built. `mod list` says so:

```text
  1. my-first-mod "My first mod" 0.1.0 [stale: run `openosaka mod build my-first-mod`]
```

Rebuild it:

```sh
openosaka mod build my-first-mod
```

```text
mod `my-first-mod`: 1 resource(s) converted
  models/OSAKA.materials
```

Start the game again: the round shadow under her feet is gone.

`mod build` reads the copy in the mods directory, not the original `my-first-mod/` folder you passed to `mod add`.

## 6. Remove it

Delete the line `my-first-mod` from `order.txt` in the mods directory. The game no longer applies the mod. To remove it
completely, also delete `mods/my-first-mod` and `mods/.built/my-first-mod`. See [Installing-Mods](Installing-Mods.md).

## Next steps

- Change the texture of a material: add `texture = "textures/MYTEX"` to the entry, with a `textures/MYTEX.png` in the
  mod ([Textures-and-UI](Textures-and-UI.md)).
- Replace a sound or a texture of the base game: [Mod-Layout](Mod-Layout.md) explains how to find the name of a resource.
- Look at the ready-made examples: [Example-Mods](Example-Mods.md).
- If something is refused or skipped: [Troubleshooting](Troubleshooting.md).
