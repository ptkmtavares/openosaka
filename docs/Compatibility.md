# Compatibility

What keeps working when you update OpenOsaka, and what does not. OpenOsaka is before 1.0: the promises below are the
ones it keeps; everything else may change, and a change is named in the release notes.

## Saves

- A save records its schema number. A build reads every schema it knows, so a save written by an older release opens in
  a newer one.
- A build that meets a schema newer than it knows refuses the file with an error and leaves it untouched. It never
  guesses and never rewrites it.
- A release that changes the schema migrates old saves forward, once, when it first saves. Copy a save folder before
  moving to an older release; an older release cannot read a newer schema.

## Settings and presets

- The settings file is strict: an unknown section or key is an error, not ignored. Because of that, a key is renamed or
  removed only after one release in which the old name still works and prints a warning that names the new one.
- The built-in presets `original` and `default` can gain keys.

## Mods

- A mod declares an `api` number in `mod.toml`. A game refuses a mod with an `api` higher than it supports, and says so;
  it never loads part of it.
- Every `api` level is a superset of the lower ones: a mod written for `api` 1 or 2 keeps loading in later games.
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

- Until 1.0 a command or option can change; the release notes list each change. Settings are the stable way to configure
  the game: prefer `openosaka config` and the settings file to scripting flags.
