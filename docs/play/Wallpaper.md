# Wallpaper

OpenOsaka can run as an animated desktop wallpaper instead of a window, to put Osaka on your desktop background. The
wallpaper is a separate program, `openosaka-wallpaper`, that runs the same game and the same renderer.

It runs on these systems. An output is one monitor.

| System | How it draws |
|---|---|
| Linux, Wayland | As a layer-shell surface (the Wayland way to draw a desktop background). |
| Linux, X11 | A borderless desktop-type window per monitor, which asks the window manager to keep it below the others. Used when no Wayland compositor is reachable and `DISPLAY` names an X server. |
| Windows | A borderless window per monitor, attached to the shell's wallpaper host behind the desktop icons. |

`openosaka-wallpaper` supports only these; on another system it stops with an error that says so. In a Wayland session
it never falls back to X11 through Xwayland: on a compositor without layer-shell it stops with an error.

> **Windows status:** desktop attachment depends on the Explorer version. If the wallpaper cannot attach, include the
> `attach failed` line with its Windows build, shell-window handles and `0x052C` results when reporting it. These shell
> layouts are undocumented and need verification on the affected Windows desktop.

## Supported desktops

| Desktop | Wallpaper |
|---|---|
| GNOME on Wayland, the default of Ubuntu, Fedora Workstation, Debian and RHEL | Not supported yet. GNOME has no layer-shell, so the wallpaper stops with an error. The game in a window works. |
| Sway, Hyprland, niri, COSMIC and other Wayland compositors with layer-shell | Supported. |
| KDE Plasma on Wayland | Runs through layer-shell. Not tested: it may hide the desktop icons. |
| An X11 session (Cinnamon, Xfce, MATE, GNOME on Xorg) | Supported, as a desktop-type window. |
| Windows | Supported. See the note above about Explorer versions. |

## Turn it on

1. Have `openosaka-wallpaper` next to `openosaka`. A release archive and the AppImage have both; from source, build both
   with `cargo build --release -p openosaka-app -p openosaka-wallpaper`.
2. Set the mode, in the settings file or with the command:

   ```sh
   openosaka config set app.mode wallpaper
   ```

3. Run `openosaka`. On Linux it replaces itself with `openosaka-wallpaper`; on Windows it starts it. You can also run
   `openosaka-wallpaper` directly. It accepts the same `--config`, `--content` and `--set` options as `openosaka`.

Go back to the window with:

```sh
openosaka config set app.mode window
```

`openosaka doctor` checks that the wallpaper program can be found.

### Starting it on Windows

On Windows 11 24H2 or later, double-click `openosaka-wallpaper.exe` to start without a console window. On earlier
Windows versions, use `openosaka-wallpaper-launcher.exe` instead. From CMD or PowerShell, run
`openosaka-wallpaper.exe`. Keep the launcher beside the executables.

### The tray menu

The wallpaper's tray menu has the **Speed** submenu (the presets of `game.speed_presets`), **Switch to Window**, **Open
Saves Folder**, **Open Reports Folder**, **Open Mods Folder**, **Open Settings**, **Pause
Wallpaper**, and **Quit Wallpaper**.

- Switching saves and closes the wallpaper before opening the game window with the same profile.
- Switching requires `openosaka` next to `openosaka-wallpaper` and does not change your saved display mode.
- On Windows, the switch starts the companion directly without a console, including on earlier versions; the launchers
  are only needed for manual desktop starts there.
- Quitting also saves if persistence is enabled.
- **Pause Wallpaper** freezes the picture on every output and silences the sound until you turn it off. It overrides every
  [condition](#when-it-pauses), the game goes on, and it is off again at the next start.

The icon is on by default where the desktop supports it; set [`app.tray`](Settings.md#app) to `false` to
disable it on the next launch.

## Settings

| Key | Default | Meaning |
|---|---|---|
| `wallpaper.output` | `all` | `all` outputs, or the outputs named, separated by commas (`DP-1,HDMI-A-1`); a comma in a name is written `\,`. A listed output that is not connected is skipped with a warning, and the others are covered. |
| `wallpaper.on_focused` | `"keep"` | What happens while another window is focused (see [When it pauses](#when-it-pauses)). |
| `wallpaper.on_maximized` | `"pause"` | What happens while a window is maximized. |
| `wallpaper.on_fullscreen` | `"pause"` | What happens while another application is full screen or a window covers the output. |
| `wallpaper.on_audio` | `"mute"` | What happens while another application plays sound. |
| `wallpaper.per_monitor` | `true` | A focused, maximized or full-screen window affects the picture of its own output only; `false` affects every output. |
| `wallpaper.on_battery` | `"stop"` | What happens while the computer runs on battery. |
| `wallpaper.on_power_saver` | `"stop"` | What happens while the system's power-saving mode is on. |
| `wallpaper.idle_pause_s` | `300` | Seconds without input before it stops drawing and frees its GPU memory. `0` never. |

The in-game menu has the same settings in its **Wallpaper** group.

The wallpaper reads settings marked `shared` or `install`, plus `wallpaper.*`; settings marked `window` do not apply.
See the [scope column](Settings.md#reference). It uses the same progress as the window.

With sound on, the wallpaper is silent while no output is drawn (`audio.mute_when_hidden`, on by default).

Only one running session owns a save, so a second one that plays the same save exits as busy. Start it with
`--persistence off` or another save (`--set game.save=NAME`). On Linux, a handled SIGINT or SIGTERM saves before exiting.

## Mouse

With a camera, shop or zoom binding, which is the default, the mouse works on the wallpaper as it does in the window, by the
bindings of [`[controls]`](Settings.md#controls):

- Hold the left button (`controls.camera_key`) and drag to turn the camera.
- Turn the wheel (`controls.zoom_key`) to zoom.
- Click the TV shop offer (`controls.shop_key`) to buy it.

To leave the desktop to the system, turn the three off for the wallpaper only: `camera_key`, `shop_key` and `zoom_key`
set to `"off"` in `[wallpaper.controls]` (see [Settings](Settings.md#window-and-wallpaper)).

The mouse works only where the wallpaper is visible, never through a window:

- A click on an application, the taskbar or a menu goes to that and never turns the camera.
- A drag that you start on the desktop and end over a window ends there; the camera is not left held.
- While no output is drawn (see [When it pauses](#when-it-pauses)) the mouse does nothing.

Other details:

- The wallpaper has no keyboard, so a binding with `ctrl+`, `alt+` or `shift+` never fires there, and the menu, exit,
  shift and report bindings are the window's.
- The tray menu has the speeds and Settings.
- The drag follows the pointer's position and the system's acceleration, and stops where the pointer stops at the edge
  of the screen.
- `controls.camera_sensitivity` selects relative or original drag sensitivity, as in the window.
- Continuous trackpad scrolling zooms where the desktop delivers it.

What the mouse costs on each system is under [Mouse on each system](#mouse-on-each-system).

## Lighter drawing

Two things make the wallpaper cheaper to draw, for a weak GPU or a software renderer; both change only how the picture is
presented, never the game:

- `graphics.render_scale` (default `1.0`, from `0.25` to `2.0`) draws the 3D view at that multiple of the output's size.
  Below `1.0` it stretches the smaller picture (with linear filtering unless `graphics.upscale_filter` says otherwise), so the
  work per frame falls with the number of pixels and the picture gets softer. Above `1.0` it supersamples: the view is
  drawn larger and averaged down, which smooths edges and fine textures but costs about the scale squared (`2.0` is four
  times the pixels), so it suits a strong GPU; a scale the GPU's largest texture cannot hold is lowered with a `warning:`
  line. The 2D interface of the TV shop and of the ending stays sharp; the ending's fade and credits backdrop are part of
  the resized view.
- Outputs that show the same picture share one drawn scene, with no setting: outputs of the same size, and outputs of the
  same shape and different sizes. The largest output of each shape draws the scene and each smaller one shows it shrunk
  (at most twice apart; a smaller output keeps the picture a little softer than its own would be, and its 2D interface is
  shrunk with it unless `graphics.render_scale` is not `1.0`). Outputs of another shape form a group of their own. With
  `graphics.render_scale` above `1.0` an output shares only a scene of exactly its own size, because a supersampled scene
  is already larger than the output.

### Several outputs

The first line the wallpaper prints for each output says the size of its scene and that it shares a larger output's scene
when it has the shape.

## When it pauses

Each `wallpaper.on_*` key takes one of four actions for its condition:

| Action | Picture | Sound |
|---|---|---|
| `"keep"` | Drawn as usual. | As usual. |
| `"mute"` | Drawn as usual. | Off. |
| `"pause"` | The last frame stays and the renderer stays loaded, so it is back on the next frame. | Off once no output is drawn (`audio.mute_when_hidden`). |
| `"stop"` | The last frame stays and its GPU memory is freed. | Off once no output is drawn (`audio.mute_when_hidden`). |

The game keeps running under every action, so Osaka's day goes on. When several conditions hold, the strongest picture
action wins (`stop`, then `pause`), and any one of them set to `mute` silences the sound. `on_audio` silences with
`pause` and `stop` too, so the wallpaper never plays over the other application.

| Condition | Linux (Wayland) | Linux (X11) | Windows |
|---|---|---|---|
| A window is focused (`on_focused`) | The compositor's window list (`zwlr_foreign_toplevel_manager_v1`). | The window manager's active window. | The foreground window. |
| A window is maximized (`on_maximized`) | The window list. | The window manager's maximized state. | A maximized window. |
| Full screen or covering window (`on_fullscreen`) | The window list, and a compositor that stops answering the wallpaper's frame requests (see [A covered output (Wayland)](#a-covered-output-wayland)). | A full-screen window, or one the X server reports as hiding the wallpaper entirely. | The shell reports a full-screen application (Direct3D full screen or presentation mode) and the window in front covers the monitor. A full-screen window that is not in front is not seen. |
| Another application plays sound (`on_audio`) | A playback stream of the PulseAudio server (PipeWire serves one too) that is neither paused nor muted. | The same. | An audio session whose level meter moves. |
| On battery (`on_battery`) | No mains or USB supply is online and the computer has a battery (`/sys/class/power_supply`). A desktop is never on battery. | The same. | The power source. |
| Power-saving mode (`on_power_saver`) | The platform profile is `low-power` (`/sys/firmware/acpi/platform_profile`), on computers that have one. | The same. | Battery saver or energy saver. |

Three more conditions have no action to choose:

| Condition | What it does | Linux (Wayland) | Linux (X11) | Windows |
|---|---|---|---|---|
| No input for `wallpaper.idle_pause_s` seconds | `stop` | The compositor reports it (`ext-idle-notify-v1`). | The X server's idle time (MIT-SCREEN-SAVER). | The last input time. |
| The session is locked | `pause` | Through idleness: a program cannot see another program's lock. | Not observed; a locked desktop is idle. | The session lock. |
| The display is off | `pause` | Not observed; a compositor that sends no frames to an output that is off makes it count as covered. | Not observed. | The display state. |

### Windows and outputs

A focused, maximized or full-screen window belongs to the output it is on. With `wallpaper.per_monitor`, only that output's
picture changes and the others keep drawing; without it, a window on any output changes all of them. Silence always
applies to the whole wallpaper.

Maximized means the window system's maximized state. A window snapped to half the screen, or one a tiling compositor only
widens to the whole output, is not maximized.

On Wayland the window list names no workspace, so on each output only the window focused there last counts, until the
focus goes to no window at all, as on an empty workspace. A compositor without the window list, such as KDE Plasma, gives
`on_focused` and `on_maximized` no effect (the wallpaper says so in a `warning:` line), and `on_fullscreen` then relies on
the frame requests alone.

### Other applications' sound

A sound has to last a second to count, and two seconds of silence end it, so a short notification does not count and the
gap between two tracks does not bring the wallpaper's sound back. Desktop event sounds are ignored. On Linux, a program
that keeps a playback stream open while silent counts as playing, and a sound server that restarts is connected to
again.

### Timing

A wallpaper that starts while a condition holds draws its first frame and then pauses, except on an output that is already
covered. Linux reports changes of windows and sound as they happen, and Windows changes of power. The rest is read at
intervals: idleness every 2 seconds on X11 and Windows, power every 10 seconds on Linux, and on Windows sound twice a
second and windows every 2 seconds, or twice a second while `on_focused` or `on_maximized` does anything.

### GPU memory

`stop` releases the renderer of its output, and once every output is stopped the GPU context goes too. Drawing again
rebuilds them, which takes a fraction of a second, with the last frame on screen meanwhile. On X11 that frame stays only
if the window keeps its contents, which depends on the window manager. A software renderer (the CPU drawing the picture
where there is no graphics driver) keeps its GPU state: its memory is ordinary process memory that freeing hardly gives
back, so freeing it would only add a rebuild on the CPU at each return.

On Linux the power-saving mode is only seen where the kernel exposes an ACPI platform profile. The profile a power daemon
shows on the desktop's bus (`power-saver`) is not read, because that needs a D-Bus connection the wallpaper does not have.

## Slower on battery

With `wallpaper.on_battery` or `wallpaper.on_power_saver` set to `"keep"` or `"mute"`, a wallpaper that keeps drawing on
battery or in the power-saving mode presents at most `frame.battery_fps` frames per second (30 by default, never above
`frame.max_fps`; `0` keeps `frame.max_fps`). The game keeps its rate and the animation stays smooth.

On mains it goes back to `frame.max_fps`: at the next check on Wayland and X11 (every 10 seconds), at once on Windows.

## While it is paused

While it is paused and the sound is silenced (`audio.mute_when_hidden`) or off, the simulation wakes once a second to run that
second's updates instead of once per update, which costs the processor far less.

With `frame.max_fps` at 48 or less (and not 0) and the sound off, the simulation also wakes once per frame shown instead of once per
update; the frames are the ones it would show anyway, up to one update (a sixtieth of a second) older.

## How it works on each system

Each system differs in how the wallpaper window is made, what the mouse costs, and how a covered output is detected. You
do not need these details to use the wallpaper.

### X11

The wallpaper window has the type `_NET_WM_WINDOW_TYPE_DESKTOP` and the class `openosaka-wallpaper`. With the mouse off
(no camera, shop or zoom binding, see [Mouse](#mouse)) it has an empty input region, so the pointer passes through it to
whatever is under it; with it on, it hears the pointer where it is the topmost window, which is the visible desktop.

Keeping it behind every other window is the window manager's job for that window type; the wallpaper also asks for the
lowest stacking level. One window covers each monitor the X server reports, and the wallpaper reads the monitors again
when the X server says they changed (RandR).

### Mouse on each system

What the mouse costs and where it differs:

- Wayland: the compositor gives the pointer to a background surface only where nothing is above it. With the mouse on,
  the surface keeps its whole input region, so a click on the visible desktop no longer reaches the compositor's own
  desktop handling. The cursor image is the theme's default arrow. The first seat that has a pointer is the one followed.
- X11: the window takes clicks where it is the topmost window; a desktop icon manager that draws above it gets them
  first.
- Windows: while it draws, the wallpaper listens to the raw input of every mouse and keyboard through the window
  system (the keys are ignored, but each event wakes it), and to nothing while no output is drawn; it prints the rate of those
  events every 10 seconds. A click on a desktop icon also reaches the game, and Explorer's selection rectangle runs while
  the camera turns, because the wallpaper cannot tell an icon from the empty desktop. This part has not been verified on
  Windows.

### A covered output (Wayland)

A Wayland program is not told that another window covers its output. A compositor that shows a wallpaper answers its frame
requests within a refresh; one that does not (a full-screen window, or any window that fills the output, covers it) answers
about once a second or not at all.

The wallpaper notices an answer that takes 0.4 seconds or more and takes the `on_fullscreen` action. While paused it
keeps asking, with an empty commit that draws nothing, and draws again as soon as the compositor answers promptly: within
a frame of the window going away. A compositor that never answers a covered surface gets one draw every 5 seconds.

`wallpaper.on_fullscreen = "keep"` keeps drawing under the window (the compositor still answers once a second, so
that costs about a dozen times the wakeups).

### Background priority

The wallpaper asks the system to treat it as background work for as long as it runs, so the system can keep it on
efficient cores and fold its timers into wakeups that happen anyway. On Linux that is a small timer slack and a lower
scheduling priority (5 nice steps less than the program's own); on Windows it is EcoQoS. Nothing the wallpaper shows or plays
changes. The window does the same only while it is hidden (minimized or covered) and silent (it is, with the default
`audio.mute_when_hidden`), and goes back to normal as soon as it is shown.
