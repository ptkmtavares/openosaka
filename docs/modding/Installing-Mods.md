# Installing mods

Three commands of the `openosaka` program manage mods. They need the imported content (made once by
`openosaka import`); without it they stop with `run openosaka import first`.

```sh
openosaka mod add <folder|zip>    # copy the mod into the mods directory, convert it, validate it, list it
openosaka mod build [id]          # convert again after editing the mod in the mods directory (every mod without an id)
openosaka mod list                # load order, what each mod replaces, whether the game applies it, conflicts
```

Every command prints the content and mods directories it uses on its first two lines. A failure prints one line starting
with `openosaka:` and exits with status 1. Messages and reports are in English.

## Global options

All three commands accept the global options, before or after the subcommand:

| Option | Meaning |
|---|---|
| `--content <DIR>` | The imported content directory (the one that holds `base/`). Wins over `paths.content`. |
| `--config <FILE>` | Use another settings file (TOML) instead of `settings.toml` in the user config directory. The file must already exist. |
| `-s, --set <KEY=VALUE>` | Override one setting for this run, for example `--set paths.mods=/tmp/my-mods`. Repeatable. |

The mods directory comes from the setting `paths.mods` (`openosaka config explain paths.mods` describes it). When it is
not set, it is the folder `mods` next to the `content` directory. By default both live next to the settings file:
`openosaka config path` prints the settings file, which is `~/.config/openosaka/settings.toml` on Linux, so the mods
directory is `~/.config/openosaka/mods`. A mods directory that does not exist means "no mods". The mod commands never
create the settings file; `openosaka` itself does when the game runs.

## The mods directory

```text
mods/                      the directory of paths.mods
  order.txt                load order, one mod id per line; the last one wins
  <id>/   or   <id>.zip    the source of the mod, as you delivered it
  .built/<id>/             what mod add / mod build converted; the game reads only this
    content.toml  mod.toml  build.toml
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
mod: if `<id>` already exists it stops and tells you to edit the installed copy and run `mod build`, or to remove it first.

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

## `mod list`

`openosaka mod list` prints the mods in load order, for each one its name, version, state and the resources it
provides (marked `(replaces base)` when the base content has that resource). Example:

```text
Mods (load order; last wins):
  1. my-first-mod "My first mod" 0.1.0 [ok]
     1 resource(s), 1 replace base content
       models/OSAKA.materials (replaces base)
```

States:

| State | Meaning |
|---|---|
| `ok` | The game applies the mod. |
| `stale: run openosaka mod build <id>` | The source changed since the last build, or it was never built. The game skips the mod until you rebuild. |
| `ignored: <reason>` | Left out for another reason: not listed in `order.txt`, source deleted, unusable layer. |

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

To change the order, edit `order.txt` by hand. The game reads it on every start.

## Removing a mod

There is no `mod remove` command. To remove a mod:

1. Delete its line from `order.txt`. This alone already stops the game from applying it (`mod list` shows it as
   `ignored: not listed in order.txt`).
2. To remove it completely, also delete `mods/<id>` (or `mods/<id>.zip`) and `mods/.built/<id>`. Do this before you
   add a mod with the same id again, since `add` refuses an id that is already installed. A mod left in `mods/` but not
   in `order.txt` is still converted by `openosaka mod build` without an id.

## A mod that is not up to date, or broken

A bad mod never stops the game from starting. When the game opens the content, each listed mod must pass these checks;
the game leaves out a mod that fails one and prints a line on stderr, for example:

```text
mod `my-first-mod` ignored: the source changed since the last build; run `openosaka mod build my-first-mod`
```

The checks: the converted layer exists, `build.toml` is readable, the source (`mods/<id>` or `mods/<id>.zip`) still
exists, `mod.toml` is valid for `api = 1` and has the same id as the folder, and the source still hashes to what was
built. Freshness is the BLAKE3 hash of each source file, not the modification time, so copying and restoring files
works. A folder source must hold exactly the files that were built: adding or deleting a file makes it stale too. Editing
a `README`, `LICENSE` or `.txt` file at the root also makes the mod stale, because those files are hashed even though they
are never converted.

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
