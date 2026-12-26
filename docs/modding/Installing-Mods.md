# Installing mods

The `openosaka mod` commands install a mod folder or `.zip` for the game to use, rebuild it, list it, reorder it and
remove it.

The *mods directory* is the folder where `openosaka` keeps installed mods (see "Global options" below for where it is).
Adding, updating, building, listing and inspecting targets need imported content (made once by `openosaka import`);
creating a starter, changing order and removing mods do not, except the `behavior` starter, which takes her standing pose
from the content.

```sh
openosaka mod init <id> <directory> [--template <name>] # create a starter
openosaka mod targets [prefix]      # list what a mod can name; --model NAME shows one model, `items` the items
openosaka mod export <resource> <file> # write a texture, UI image or sound as PNG or WAV
openosaka mod clip dump <clip> <file>  # write a clip as editable JSON
openosaka mod clip compile <file> <out.glb> # turn the JSON into a clip for anims/
openosaka mod add <folder|zip>    # copy the mod into the mods directory, convert it, validate it, list it
openosaka mod build [id]          # convert again after editing the mod in the mods directory (every mod without an id)
openosaka mod build --check <source> [--pack <zip>] # validate without installing; optionally pack a zip
openosaka mod dev <folder>        # play the folder in a window that rebuilds and reopens when you edit it
openosaka mod list                # load order, what each mod replaces, whether the game applies it, conflicts
openosaka mod enable <id>         # enable at the end of the load order
openosaka mod disable <id>        # disable without removing the source
openosaka mod move <id> --before <other>  # move an enabled mod; --after is also available
openosaka mod update <folder|zip> # replace an installed source and rebuild it
openosaka mod remove <id>         # remove a mod, retaining its previous source for recovery
```

Every command prints the content and mods directories it uses on its first two lines. A failure prints one line starting
with `openosaka:` and exits with status 1. Messages and reports are in English.

## Starters

`mod init` makes a project that builds and plays as written. `--template` picks which:

| Template | What it makes |
|---|---|
| `material` (default) | A material patch that changes the colour of the shadow under her feet |
| `item` | A thing for the room that the TV shop sells, with its rules, model, shop card and menu sticker |
| `behavior` | A behaviour: she dozes off on her feet and wakes with a start, with a clip, a face change and a sound |
| `decor` | An animated room decoration |
| `sound-event` | A sound when an action starts |
| `rules` | A rule file that changes one weight |

The `item` and `behavior` projects carry a `README.md` that says how to see them and change them.

## Global options

The commands accept the global options, before or after the subcommand:

| Option | Meaning |
|---|---|
| `--content <DIR>` | The imported content directory (the one that holds `base/`). Wins over `paths.content`. |
| `--config <FILE>` | Use another settings file (TOML) instead of `settings.toml` in the user config directory. The file must already exist. |
| `-s, --set <KEY=VALUE>` | Override one setting for this run, for example `--set paths.mods=/tmp/my-mods`. Repeatable. |

The mods directory comes from the setting `paths.mods` (`openosaka config explain paths.mods` describes it). When it is
not set, it is the folder `mods` next to the `content` directory.

By default both live next to the settings file. `openosaka config path` prints the settings file, which is
`~/.config/openosaka/settings.toml` on Linux, so the mods directory is `~/.config/openosaka/mods`. A mods directory
that does not exist means "no mods". The mod commands never create the settings file; `openosaka` itself does when the
game runs.

## The mods directory

```text
mods/                      the directory of paths.mods
  order.txt                load order, one mod id per line; the last one wins
  <id>/   or   <id>.zip    the source of the mod, as you delivered it
  .built/<id>/             what mod add / mod build converted; the game reads only this
    content.toml  mod.toml  build.toml
  .origins/<id>            the path mod add / mod update read the mod from
```

- The game reads `.built/<id>/`. Do not edit anything inside `.built/`.
- `.built/<id>/build.toml` records a BLAKE3 hash of every source file. The game uses it to tell whether the source
  changed since the last build (see "A mod that is not up to date" below).
- A folder wins over a zip of the same id. Only a lowercase `.zip` is an archive. Entries whose names start with `.` are
  not mods.

## `mod add`

`openosaka mod add my-mod/` (a folder) or `openosaka mod add my-mod.zip`:

1. Validates the source without extracting it (names, sizes, entry count, zip rules; see [Limits-and-Safety](Limits-and-Safety.md)).
2. Copies it to `mods/<id>` (a folder) or `mods/<id>.zip`, where `<id>` is the `id` in the mod's `mod.toml`
   (see [Mod-Manifest](Mod-Manifest.md)). The name of the folder or zip you pass does not matter.
3. Converts it into `mods/.built/<id>` and checks it against the base content and the mods listed before it.
4. Appends `<id>` to `order.txt` (the last mod wins).

`add` is all or nothing: if the mod is refused, nothing is left in the mods directory (no folder, no `.built/<id>`,
no line in `order.txt`) and the message names the offending file, node or material. `add` never overwrites an installed
mod: use `mod update` to replace an installed source.

A mod that holds only `mod.toml` is installed with the warning `mod <id> contains only mod.toml: no resources to
convert`.

You can also drop the mod's folder or `.zip` on the `openosaka` program (or run `openosaka my-mod.zip`): a path that
holds a `mod.toml` is installed with `add`.

## `mod build`

`openosaka mod build my-mod` converts one installed mod again; `openosaka mod build` converts every installed mod.
Use it after you edit the files inside `mods/<id>/`. A source folder or zip must be named after the `id` in its
`mod.toml` for `mod build` to accept it.

- The new layer replaces `.built/<id>` only when everything passed. A failing rebuild keeps the previous layer.
- Without an id, the mods listed in `order.txt` are built first, in that order, then the others by id, so each mod is
  checked against the layers below it. A refusal does not stop the other mods; the refused ones are printed as the
  error and the exit status is 1.
- `mod build` does not read the folder you originally passed to `add`. It reads the copy in the mods directory.

The warnings of the last build are also kept with the mod: its page in the menu counts them, and **Details** lists them.

## `mod list`

`openosaka mod list` prints the mods in load order, for each one its name, version, state and the resources it
provides (marked `(replaces base)` when the base content has that resource). Example:

```text
Mods (load order; last wins):
  1. my-first-mod "my-first-mod" 0.1.0 [ok]
     1 resource(s), 1 replace base content
       models/OSAKA.materials (replaces base)
```

States:

| State | Meaning |
|---|---|
| `ok` | The game applies the mod. |
| `stale: run openosaka mod build <id>` | The source changed since the last build, or it was never built. The game skips the mod until you rebuild. |
| `disabled` | Installed, but absent from `order.txt` and not applied. |
| `ignored: <reason>` | Left out for another reason, such as a missing source or unusable layer. |

`mod list` also warns when the folder or zip a mod was added from holds something else than the installed copy: the
game plays the installed one, and `mod update <path>` installs what the path holds now.

Below the list, Conflicts names every resource that two or more applied mods provide; the last mod in the list wins.
A model patch (`.materials.toml`, `.meshes.glb`) is not a conflict with another patch of the same model (both apply, in
order). A patch of a mod loaded *before* a mod that replaces the whole model is dropped by the game, and `mod list`
reports that as a conflict (the replacing mod wins).

## Load order and `order.txt`

`order.txt` is plain text: one mod id per line, the last one wins.

- Blank lines and lines starting with `#` are ignored. CRLF line endings and a UTF-8 byte order mark at the start work.
- An invalid id, or an id listed again, is dropped with a warning; the first position is kept.
- A mod that is installed but not listed in `order.txt` is **not applied**. `mod add` appends the line for you.
- A listed id that is not installed (or was never built) is skipped with a warning.
- The file is limited to 16 MiB. If it is larger or unreadable, the game warns and applies no mods; mod commands
  refuse to modify it until the file is fixed.

Use `mod move <id> --before <other>` or `--after <other>` to reorder enabled mods. `mod disable <id>` removes
all of its order entries, and `mod enable <id>` appends it if absent. Enabling does not rebuild a stale or missing
layer. The game reads the order on every start.

## Updating and removing a mod

Close the game window and wallpaper before you update, rebuild or remove a mod. Changes take effect on the next
start; running worlds do not reload mod layers.

`mod update <folder|zip>` replaces an installed mod using the incoming manifest's ID, keeping its current order or
disabled state. Use `mod build <id>` instead when editing the installed source itself.

`mod remove <id>` disables and removes the installed source and built layer. Update and remove retain the previous
source in `.recovery/` and print its path. Pass that path to `mod add` when the ID is absent, or `mod update` when it
is installed. Recovery copies are not loaded or built automatically.

## Portable mod profiles

`openosaka mod profile export <file>` writes the enabled IDs, versions and source hashes in load order to a new
TOML file. It contains no mod assets, paths, settings or saves. Install the same sources on another machine, then use
`openosaka mod profile apply <file>` to select that order. Folder and ZIP sources with the same files have the same
hash. Apply verifies all versions, hashes and dependencies before changing the order; it does not download or build
anything. Mods omitted from the profile remain installed but disabled.

## A mod that is not up to date, or broken

A bad mod never stops the game from starting. When the game opens the content, each listed mod must pass the checks
below. The game leaves out a mod that fails one and prints a line on stderr, for example:

```text
mod `my-first-mod` ignored: the source changed since the last build; run `openosaka mod build my-first-mod`
```

The checks:

- The converted layer exists and `build.toml` is readable.
- The source (`mods/<id>` or `mods/<id>.zip`) still exists.
- `mod.toml` has a supported API and the same id as the folder.
- The source still hashes to what was built.
- The rule files of the layer still load with the built-in rules and the mods before it, and every asset they name is still
  there ([Rules](Rules.md#how-the-game-applies-rules)).

Freshness is the BLAKE3 hash of each source file, not the modification time, so copying and restoring files works. A
folder source must hold exactly the files that were built: adding or deleting a file makes it stale too. Editing a
`README`, `LICENSE`, `.txt` or `.clip.json` file at the root also makes the mod stale, because those files are hashed even
though they are never converted.

`mod list` and `mod build` print the same messages with a `warning:` prefix.

### One retry with base content only

A mod can pass `mod build` and still stop the world from being assembled (for
example, a later mod replaces `OSAKA` and drops a bone that an earlier mod's garment uses). When that happens, the
game prints the error naming the mod layers, tries once more with the base content only, and starts. If the base
content fails as well, that error is the result. Without mods installed none of this happens.

See [Troubleshooting](Troubleshooting.md) for the messages you may meet.

## Where to go next

- [Your-First-Mod](Your-First-Mod.md): a walkthrough with a real mod.
- [Mod-Layout](Mod-Layout.md): what a mod folder may contain.
