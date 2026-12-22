# Compatibility

OpenOsaka reads the file formats and settings supported by the running build.

## Saves

- The game reads its current native save schemas: 1, and 2 for a save that holds a mod's
  [counters](modding/Rules.md#counters). If the schema is not one it reads, the game reports the version and leaves the
  file untouched.

## Settings and presets

- Unknown sections and keys are errors. Use `openosaka config show --all` to list the settings of the running build.

## Mods

- A mod's `api` in `mod.toml` must match the build's [mod manifest format](modding/Mod-Manifest.md).
- A built mod layer is tied to the game's conversion rules. After an update that changes them the game asks you to run
  `openosaka mod build` again; it never reads a stale layer.

## Imported content

- Imported content records a format number. A game refuses content of a format it does not know, with an error naming
  both formats; a release that changes the format says so in the release notes, and you run `openosaka import` again.
  Your original game files are never modified.

## Gameplay

- The `original` preset plays the original game: its tables, its order of random draws and its arithmetic. Changes to it
  are bug fixes backed by evidence from the original.
- What OpenOsaka adds on top (the default preset's extras, such as hidden content) can change between releases.
- The same seed, the same build, the same mods and the same inputs give the same result. A different build can give a
  different result, so a session recording replays only on the build that recorded it.

## Command line

- Run `openosaka --help` or a subcommand's `--help` for the options the running build accepts.
