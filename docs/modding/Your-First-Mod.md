# Your first mod

The smallest useful mod, built here from an empty folder, changes one material of the actor `OSAKA`: `maruKage_m0`, the
soft round shadow under her feet. You tint it, install the mod, then edit it and rebuild.

You need the imported content (`openosaka import`, done once) and the `openosaka` program. You type the commands in a
terminal, in the folder where you want the mod to live.

> To try this without touching your real mods, add `--set paths.mods=/tmp/my-mods` to the `mod` and `play`
> commands (and, if the content is not in the default place, `--content <DIR>`). The mods then go to `/tmp/my-mods`
> instead of your settings' mods directory. Delete that folder when you are done.

## 1. Write the mod

Create a starter project and inspect the available targets:

```sh
openosaka mod init my-first-mod ./my-first-mod
openosaka mod targets --model OSAKA
```

`mod init` creates the folder `my-first-mod` with two files. You can edit either one with a text editor.

- `mod.toml` names the mod. The `id` is its identifier (lowercase letters, digits, `_` and `-`); see
  [Mod-Manifest](Mod-Manifest.md).
- `models/OSAKA.materials.toml` is a *material patch* for the model `models/OSAKA`. It tints the shadow. Each
  `[[material]]` entry picks a material of the model by `name` and changes it. Here `rgba` sets the colour, as red,
  green, blue and alpha between 0 and 1. See [Material-Patches](Material-Patches.md) for every key.

Before installing, check the project and optionally produce a shareable archive:

```sh
openosaka mod build --check ./my-first-mod --pack ./my-first-mod.zip
```

Checking does not install the mod. You can install the folder or the resulting ZIP.

## 2. Install it

```sh
openosaka mod add ./my-first-mod
```

```text
Content: .../content/base
mods:     .../mods
mod `my-first-mod` ("my-first-mod" 0.1.0) installed in .../mods/my-first-mod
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
  1. my-first-mod "my-first-mod" 0.1.0 [ok]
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
  1. my-first-mod "my-first-mod" 0.1.0 [stale: run `openosaka mod build my-first-mod`]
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

## 6. Let the game follow your edits

`openosaka mod dev` spares you the rebuild and the restart. Give it the folder you edit:

```sh
openosaka mod dev ./my-first-mod
```

```text
Watching .../my-first-mod; close the window or press Ctrl+C to end
Built mod `my-first-mod` in 0.1 s; opening the game
```

Save a change in the folder and it builds again. A build that passes closes the window and opens a new one. A build
that fails says why and leaves the window as it is:

```text
error: mod `my-first-mod`: models/OSAKA.materials.toml: format error: materials patch: TOML parse error at line 5, column 1
5 | colour = 1
unknown field `colour`, expected one of `name`, `rgba`, `alpha`, `texture`
The window stays as it was
```

Close the window, or press Ctrl+C, to end. `mod dev` builds in a directory of its own under the system temp directory.
It copies there the installed mods that your mod `requires` and your settings, so what is installed and your settings file
stay as they are. Nothing the window plays is saved, and what you change in its menu lasts until the command ends. Hidden
files, editor backups and swap files do not start a build.

To play one thing again and again, name it:

```sh
openosaka mod dev ./my-mod --script my-mod:dance --grant myRibbon
```

`--script KEY` plays a script of the rules and `--action NAME` an action or clip. `--grant KEY` gives her an item first:
a script that wears or uses one does nothing with it otherwise. `--scenario FILE` plays a
[scenario](Asset-Recipes.md#turn-a-check-into-a-test) instead.

## 7. Remove it

Run `openosaka mod remove my-first-mod`. The previous source is retained in the recovery directory printed by the
command. See [Installing-Mods](Installing-Mods.md).

## Next steps

- Build a texture, clip, sound or decoration with the [asset recipes](Asset-Recipes.md).
- Change a choice or write a behavior with the [rule recipes](Rule-Recipes.md).
- Change the texture of a material: add `texture = "textures/MYTEX"` to the entry, with a `textures/MYTEX.png` in the
  mod ([Textures-and-UI](Textures-and-UI.md)).
- Replace a sound or a texture of the base game: [Mod-Layout](Mod-Layout.md) explains how to find the name of a resource.
- Look at the ready-made examples: [Example-Mods](Example-Mods.md).
- If something is refused or skipped: [Troubleshooting](Troubleshooting.md).
