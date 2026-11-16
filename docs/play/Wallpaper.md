# Wallpaper

OpenOsaka can run as an animated desktop wallpaper instead of a window. The wallpaper is a separate program,
`openosaka-wallpaper`, that runs the same game and the same renderer.

| System | How it draws |
|---|---|
| Linux | Wayland, as a layer-shell surface. |
| Windows | A borderless window per monitor, attached to the shell's wallpaper host behind the desktop icons. |

`openosaka-wallpaper` supports only these two; on another system it stops with an error that says so.

> **Windows status:** the Windows wallpaper has not been run on a real Windows machine yet. Expect rough edges, and
> report what you see.

## Turn it on

1. Have `openosaka-wallpaper` next to `openosaka`. A release archive has both; from source, build both with
   `cargo build --release -p openosaka-app -p openosaka-wallpaper`.
2. Set the mode, in the settings file or with the command:

   ```sh
   openosaka config set display.mode wallpaper
   ```

3. Run `openosaka`. On Linux it replaces itself with `openosaka-wallpaper`; on Windows it starts it. You can also run
   `openosaka-wallpaper` directly. It accepts the same `--config`, `--content` and `--set` options as `openosaka`.

Go back to the window with `openosaka config set display.mode window`. `openosaka doctor` checks that the wallpaper
program can be found.

## Settings

| Key | Default | Meaning |
|---|---|---|
| `wallpaper.output` | `all` | `all` outputs, or one output by name. |
| `wallpaper.fps` | `60` | Frame cap. `0` follows the display rate. |
| `wallpaper.idle_pause_s` | `300` | Seconds without input before it pauses drawing. `0` never pauses. |

The wallpaper also reads `display.fit`, `audio.enabled`, `audio.volume` and `audio.mute_when_hidden`, and it uses the same
progress as the window. With sound on, the wallpaper is silent while it is paused (`audio.mute_when_hidden`, on by default).
Only one running session owns the profile, so a second one exits as busy: start it with `--persistence off` or another
`--save-dir`. A handled SIGINT or SIGTERM saves before exiting.

## Idle behavior

After `wallpaper.idle_pause_s` seconds without input, the wallpaper stops drawing and, on Wayland, releases its GPU memory.
The last frame stays on screen and the simulation keeps running, so Osaka's day goes on. While it is idle and the sound
is off (the wallpaper's default) or silenced, the simulation wakes once a second to run that second's updates instead of
once per update, which costs the processor far less. The next input rebuilds the GPU state, which takes about a quarter of a
second.

With `wallpaper.fps` at 48 or less and the sound off, the simulation also wakes once per frame shown instead of once per
update; the frames are the ones it would show anyway, up to one update (a sixtieth of a second) older.

## Background priority

The wallpaper asks the system to treat it as background work for as long as it runs, so the system can keep it on
efficient cores and fold its timers into wakeups that happen anyway. On Linux that is a small timer slack and a lower
scheduling priority (5 nice steps less than the program's own); on Windows it is EcoQoS. Nothing the wallpaper shows or plays
changes. The window does the same only while it is hidden (minimized or covered) and silent (it is, with the default
`audio.mute_when_hidden`), and goes back to normal as soon as it is shown.
