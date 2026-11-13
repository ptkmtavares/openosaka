# The mod manifest: `mod.toml`

Every mod has a `mod.toml` at its root (the root of the folder, or the root of the zip). It is the only required file.

```toml
api = 1
id = "blue-dress"
name = "Blue dress"
version = "1.0.0"
```

| Key | Type | Rule |
|---|---|---|
| `api` | integer | Must be exactly `1`. Missing or any other value is refused. |
| `id` | string | The identifier of the mod: `[a-z0-9][a-z0-9_-]{0,63}` (1 to 64 characters; lowercase letters and digits, and `_` or `-` after the first character). |
| `name` | string | Display name shown by `openosaka mod list`. 1 to 128 characters, no control characters, not blank. |
| `version` | string | Free-form version text, shown by `mod list`. Same rules as `name`. |

All four keys are required.

## Rules

- Unknown keys are refused. Anything besides `api`, `id`, `name` and `version` is an error:
  ``invalid mod.toml: unknown field `extra`, expected one of `api`, `id`, `name`, `version` ``.
- A `[behavior]` section is refused. The section is reserved for a future contract that could change behaviour. Under
  `api = 1`, `mod add` and `mod build` reject a manifest that has it, and the game ignores a layer that has it.
- The `id` is the name of the installed mod: `mod add` installs it as `mods/<id>` (or `mods/<id>.zip`) whatever the
  folder or zip you passed was called. From then on `mod build` requires the installed folder or zip to carry that same
  name.
- `mod.toml` must be UTF-8 and at most 64 KiB.
- An `id` with capital letters (`"Blue-Dress"`) is refused:
  `invalid ID "Blue-Dress" (use [a-z0-9][a-z0-9_-]{0,63})`.

## Documentation files at the root

Files at the root of the mod whose name starts with `README`, `LICENSE` or `CREDITS`, or ends with `.md` or `.txt`
(any letter case), are not converted and not listed. They are still part of the source hash, so editing one makes the
mod "stale" until the next `openosaka mod build` ([Installing-Mods](Installing-Mods.md)).

Any other file that is not in a recognised place is an error, and so is documentation in a subfolder
(`extras/notes.txt`): see [Mod-Layout](Mod-Layout.md) for what a mod may contain.

## Where next

- [Mod-Layout](Mod-Layout.md): the folders a mod may have.
- [Installing-Mods](Installing-Mods.md): what `mod add` does with the manifest.
