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
| Windows, the `gpu` line says `Dx12 on Microsoft Basic Render Driver` | There is no graphics driver, so Windows' software renderer (WARP) draws the game on the CPU: it runs, but slowly. Install the driver of your graphics card (or the virtual machine's guest tools). |
| No sound | Check the `audio` line of `doctor`, and that `audio.enabled` is `true` and `audio.volume` is above 0. On Linux sound uses PulseAudio or ALSA, whichever opens first. |
| A setting is refused with the name of a key | The settings file has an unknown key or a value of the wrong type. `openosaka config explain KEY` shows what it accepts. |
| The save is damaged or missing | Start once with `openosaka play --recover-backup` to restore the backup of the save that plays; for another save, `openosaka --set game.save=NAME play --recover-backup`. See [Saves](Saves.md). |
| You want to start over | Choose **Initialize** in the [menu](Playing.md#the-menu), or set `game.initialize = true`. The next start begins from the original fresh state. |
| A mod does not apply | See [Modding troubleshooting](../modding/Troubleshooting.md) and run `openosaka mod list`. |

## Reporting a bug

Every play session is recorded in a small journal in the user state directory, under `sessions/`. It holds your inputs and a
digest of the game state every 600 updates, so a developer can replay what happened. The latest 10 sessions are kept
(`debug.journal_keep`), and `debug.journal = false` turns the journal off.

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
