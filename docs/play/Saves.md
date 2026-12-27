# Saves

A save is the progress of one game: your balance, what you own and what mods have counted. The game saves by itself, so most players never need
to manage saves. Managing them lets you keep several games, make a backup, or give a save to someone.

OpenOsaka can keep as many saves as you like, each under a name. The game saves into the one that plays on its own;
`openosaka save` makes, copies, renames, deletes and switches between them.

A name is at most 64 lowercase letters, digits, `-` and `_`. It starts with a letter or digit and cannot be a Windows
device name such as `con`. Examples: `main`, `no-spoilers`, `try_2`.

```sh
openosaka save list                        # every save: balance, items owned, when it was last saved, which one plays
openosaka save show [NAME]                 # one save in detail, with the items you own (default: the one that plays)
openosaka save grant NAME ITEM... [--money N]  # give a save items, set its balance
openosaka save grant NAME --count MOD:NAME=N   # set a mod's counter
openosaka save use NAME                    # the save that plays from the next start
openosaka save create NAME                 # a new save from the original's fresh state
openosaka save copy FROM TO                # a new save with the progress of another: a backup, or a branch
openosaka save rename FROM TO
openosaka save delete NAME [--yes]         # asks first; the save that plays cannot be deleted
openosaka save export NAME FILE            # the save as a file, for a backup or to give to someone
openosaka save import FILE NAME            # a new save from a file written by `export`
```

`list` and `show` take `--json`.

The commands read a save under the rules of the installed mods, as the game does, so a mod's items have their names.
`grant` gives items as a purchase does, without taking their price: the content's and the mods' items, by key (`milk`;
`openosaka mod targets items` lists them).
`--count` sets a
[counter](../modding/Rules.md#counters) of an installed mod, and `show` lists the counters a save holds.
Like a rename, it refuses a save that a running game has open. It keeps the previous file as the backup.

## The save that plays

The save that plays is the setting `game.save`. `openosaka save use NAME` writes it into your
[settings file](Settings.md), and `--set game.save=NAME` picks a save for one run without writing anything:

```sh
openosaka --set game.save=no-spoilers play
```

The first time you play, the game makes a save called `default` when the run ends. Every other save has to exist
before it can play, so a mistyped name stops the game with an error instead of starting a new game under that name.
Renaming the save that plays updates `game.save` for you.

In the menu, a save whose game you finished shows the stamp 完 ("complete") where the others show their completion
percent. A save that owns everything and has not seen the ending still shows 100.00%.

## Osaka's routine between visits

In modern pacing, a normal close records a separate routine for the current save. When you return, the clock
advances by the real time you were away, regardless of your open-window speed. Nothing runs in the background.

While you are away, Osaka can sleep, eat ordinary meals, change clothes and use what she owns. She cannot shop, use up
purchases, earn money or advance the ending.

On a first visit, her clock starts at your local time. For a first visit or a long absence, the game simulates up to
two recent game hours rather than replaying the whole absence. If you close during a shop offer, a purchased
consumable action or the ending, the game keeps the clock but rebuilds the routine instead of resuming that action.
An incompatible or damaged routine does not affect your saved progress.
Initialize starts a new routine. Copying or exporting a save takes the progress only.

Original pacing, runs with an explicit seed or start time, and runs without persistence do not continue or replace
the ongoing routine.

## Rules that protect your progress

- A save is never replaced. `create`, `copy` and `import` refuse a name that is taken, and `export` refuses a file that
  exists. To start over under a name, delete the save first.
- If a name has no listed save but its folder contains leftover files, `create`, `copy`, `rename` and `import` refuse to
  replace it. Close any running game, then inspect or move the folder; it may contain a routine or a recoverable save.
- A save that a running game has open can be listed, copied and exported, but not renamed or deleted: close the game
  first. A game writes its save at exit and when the TV shop closes, so the command line copies and exports the progress
  of the last of those; the menu copies and exports the save that plays as it stands.
- The menu's Export asks the file picker for the file and replaces one you confirmed; the command line never replaces.
- `copy` and `export` take the save's current progress, not its backup. A damaged save cannot be copied or exported;
  restore its backup first with `openosaka --set game.save=NAME play --recover-backup`, which recovers the save that plays.
- `import` checks the file the way the game checks a save when it starts, and refuses anything that is not a valid save
  of this version.
- `delete` removes the save's own files and nothing else: a folder that holds something you put there is left alone and
  reported.

## Where saves live

Each save is a folder of the saves directory, which is `saves` in the [state directory](Installing.md#where-things-are-stored)
(Linux `~/.local/state/openosaka/saves`, Windows `%LOCALAPPDATA%\OpenOsaka\saves`). The setting `paths.saves`, or
`--saves-dir DIR` for one run of `play`, puts them somewhere else; every save is then a folder of that directory.

To import the save of the original game (`tsu_han.dat`) into the save that plays, see [Installing](Installing.md); like
a run, `import` refuses a `game.save` other than `default` that does not exist.
