# Troubleshooting

Run `openosaka doctor`.

```sh
openosaka doctor
```

It checks the build, settings, imported content, mods, save folder, graphics adapter, sound device, wallpaper and
recorded sessions, and prints one line for each. For every failure it prints the command that fixes it.
`openosaka doctor --json` gives the same for tools. It exits with status 1 when a check fails.

If `doctor` does not name your problem, look in the table.

## Common problems

| What you see | What it means and what to do |
|---|---|
| `content not found at ...; run: openosaka import ...` and exit status 2 | The original game has not been imported yet. Run `openosaka import --game /path/to/original/game` (see [Installing](Installing.md)). |
| The setup opens no dialog, or only a folder dialog (Linux) | The setup needs the XDG desktop portal or `zenity` for file dialogs and `zenity` for messages (`sudo apt-get install zenity`). Meanwhile, import from a terminal: `openosaka import --game /path/to/original/game`. |
| `... no tsu_han.exe in it. Give the folder of the game` | The path is not the folder of the original game, or it is a `.zip`. Unpack the `.zip` and give the folder that holds `tsu_han.exe`. |
| No window, or a graphics error | Check the `gpu` line of `doctor`. Force a backend with `openosaka config set graphics.backend vulkan`, `dx12` (Windows) or `opengl`. |
| Windows, `warning: the graphics driver does not start with ...` | The driver crashed, hung or reported an error with the first choice, and the game runs with the one the warning names. Update the driver: the first choice is tried again at every start. To stop trying it, write the choice that works, for the wallpaper alone for example `openosaka config set wallpaper.graphics.backend dx12`. |
| Windows, `the graphics driver does not start: ...` and the game closes | No choice your settings leave open works. Update the driver, or set `graphics.backend` and `graphics.gpu` back to `auto` so that the others are tried too. |
| Windows, the `gpu` line says `Dx12 on Microsoft Basic Render Driver` | There is no graphics driver, so Windows' software renderer (WARP) draws the game on the CPU: it runs, but slowly. Install the driver of your graphics card (or the virtual machine's guest tools). |
| No sound | Check the `audio` line of `doctor`, and that `audio.enabled` is `true` and `audio.volume` is above 0. On Linux sound uses PulseAudio or ALSA, whichever opens first. |
| A setting is refused with the name of a key | The settings file has an unknown key or a value of the wrong type. `openosaka config explain KEY` shows what it accepts. |
| The save is damaged or missing | Start once with `openosaka play --recover-backup` to restore the backup of the save that plays; for another save, `openosaka --set game.save=NAME play --recover-backup`. See [Saves](Saves.md). |
| You want to start over | Choose **Initialize** in the [menu](Playing.md#the-menu), or set `game.initialize = true`. The next start begins from the original fresh state. |
| A mod does not apply | See [Modding troubleshooting](../modding/Troubleshooting.md) and run `openosaka mod list`. |

## Reporting a bug

Every play session is recorded in a small journal in the user state directory, under `sessions/`. It holds your inputs, the
date and a digest of the game state every 600 updates, so a developer can replay what happened. The latest 10 sessions are
kept (`debug.journal_keep`), and `debug.journal = false` turns the journal off.

While playing in the window, press `F12` (`controls.report_key`) at the moment something goes wrong. It marks that
moment with a screenshot. Afterwards:

```sh
openosaka report --list     # the recorded sessions
openosaka report            # package the latest one
```

The report is a zip with the session and the `doctor` output; attach it to the bug report. The settings the session ran
with, including any `--set` and `--preset` of that run, are in the session's `header.json`; your settings file as it is
now is not included. A crash packages its session by itself.

The zip contains your settings, the file paths on your machine and your save progress. Read it before you share it if
that matters to you.

## Diagnostic messages

Warnings and errors appear on stderr, and so does a short `info:` line about how a window run started (the window, the
save, the sound) and about each setting that changes while the game runs. `OPENOSAKA_LOG` shows more of one part of the
game:

```sh
OPENOSAKA_LOG=openosaka::graphics=debug openosaka
```

The parts are `startup`, `graphics`, `audio`, `saves`, `import`, `mods`, `replay`, `config`, `window` and `tools`,
written `openosaka::NAME`; `openosaka::mods=debug,openosaka::saves=warn` combines several. A part left out keeps its
default: warnings and errors, and `info` for `startup`, `audio`, `saves` and `config`.

To see every message, use the level `trace`. A bare level replaces all the defaults; `openosaka=trace` only raises the game's own:

```sh
OPENOSAKA_LOG=trace openosaka           # every message, including those of libraries that report this way
OPENOSAKA_LOG=openosaka=trace openosaka # every message of the game, the libraries keep their defaults
OPENOSAKA_LOG=off openosaka             # no diagnostic messages; fatal errors and status lines still print
```

Messages that the graphics library (`wgpu`) writes through the `log` crate are not shown at any level.

To keep a log for a bug report, set `debug.capture_log = true` and start the game, `openosaka import`, `openosaka mod`
or `openosaka debug replay`. The start prints the file it writes (`diagnostic log: ...`). The file holds one JSON line
per event with its time, level, the part of the game, the event name, the steps it happened in and a few summary fields.
Warnings and failures carry their text, in which the folders of your home, settings, state, content and mods are replaced
by `~`, `<config>`, `<state>`, `<content>` and `<mods>`. The text of a graphics or sound failure can name your graphics
card or sound device, as the `doctor` output in a report does. Other personal details in a text can remain, so read the
log before you share it. The log records the same events whatever `OPENOSAKA_LOG` says, so
`OPENOSAKA_LOG=trace openosaka --set debug.capture_log=true` shows everything on the terminal and keeps the log.
Eight logs are kept, each at most 2 MiB; a log that reaches the limit stops. Events before the settings are read are kept
in memory and written when the log opens; a failure to read the settings itself is not recorded.

```sh
openosaka report --list-logs            # the logs, with their start time and size
openosaka report --include-log latest   # or a file name from the list
```

`--include-log` adds the log to the zip as `diagnostic-log.jsonl`. A report made by a crash never includes a log.
