# The mod manifest: `mod.toml`

The manifest is the file `mod.toml` that names your mod. Every mod has one at its root (the root of the folder, or the
root of the zip). It is the only required file.

```toml
api = 5
id = "blue-dress"
name = "Blue dress"
version = "1.0.0"
description = "A blue dress from the TV shop, which she wears on Sundays."
```

| Key | Type | Rule |
|---|---|---|
| `api` | integer | `5`. The game refuses any other value. |
| `id` | string | The identifier of the mod: `[a-z0-9][a-z0-9_-]{0,63}` (1 to 64 characters; lowercase letters and digits, and `_` or `-` after the first character). |
| `name` | string | Display name shown by `openosaka mod list`. 1 to 128 characters, no control characters, not blank. |
| `version` | string | Free-form version text, shown by `mod list`. Same rules as `name`. |
| `description` | string | Optional. What the mod does, shown on its page in the menu. 1 to 240 characters, no control characters, not blank. |

The other four keys are required. The file must be UTF-8 and at most 64 KiB.

## Rules

- Unknown keys are refused.
- The `id` is the name of the installed mod: `mod add` installs it as `mods/<id>` (or `mods/<id>.zip`) whatever the
  folder or zip you passed was called. From then on `mod build` requires the installed folder or zip to carry that same
  name.
- An `id` with capital letters (`"Blue-Dress"`) is refused:
  `invalid id "Blue-Dress" (use [a-z0-9][a-z0-9_-]{0,63})`.

## Dependencies

List up to 32 prerequisites:

```toml
[[requires]]
id = "foundation"
version = "1.0"
```

The version is optional. When present, it must match the prerequisite's manifest version exactly, including case;
it is not a range. Each ID may appear only once, and a pack cannot require itself. Place every prerequisite earlier
in the load order and keep it enabled and freshly built. A missing, stale, disabled, later or mismatched prerequisite
causes the dependent pack to be skipped. OpenOsaka does not download or reorder dependencies.

The rules of a pack can read what a prerequisite's rules export, with `require("foundation")`
([Rules](Rules.md#code-shared-between-mods)).

## Documentation files at the root

Files at the root of the mod whose name starts with `README`, `LICENSE` or `CREDITS`, or ends with `.md`, `.txt` or
`.clip.json` (any letter case), are not converted and not listed. A `.clip.json` is the source of a clip that
[`mod clip compile`](Animations.md#editing-a-clip-as-json) writes into `anims/`; `mod build` does not compile it, unlike
a clip file that is itself in `anims/`. They are still part of the source hash, so editing one makes the mod "stale"
until the next `openosaka mod build` ([Installing-Mods](Installing-Mods.md)).

Any other file that is not in a recognised place is an error, and so is documentation in a subfolder
(`extras/notes.txt`): see [Mod-Layout](Mod-Layout.md) for what a mod may contain.

## Where next

- [Mod-Layout](Mod-Layout.md): the folders a mod may have.
- [Installing-Mods](Installing-Mods.md): what `mod add` does with the manifest.
