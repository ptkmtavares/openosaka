# Playing

Osaka lives in her room on her own once OpenOsaka is [installed](Installing.md). You do not steer her. You do three
things:

- Watch her.
- Move the camera: drag with the left mouse button, and zoom with the wheel.
- Buy: when the TV shop makes an offer, click the buy box ([Buying from the TV shop](#buying-from-the-tv-shop)).

Start the game window:

```sh
openosaka
```

This is the same as `openosaka play`. Progress is saved automatically ([Saving your progress](#saving-your-progress)).

## Mouse and keyboard

| Input | What it does |
|---|---|
| Left click on the buy box (`controls.shop_key`) | Buys the open shop offer. |
| Left drag (`controls.camera_key`) | Orbits the camera across the whole window by default. The cursor shows the rotate arrow. |
| Mouse wheel (`controls.zoom_key`), or Shift (`controls.shift_key`) and left drag | Adjusts the camera. |
| Right click (`controls.menu_key`) | Opens the menu. |
| `Esc` (`controls.exit_key`) | Saves and exits, even with the menu or a confirmation dialog open. |
| `F9` (`controls.speed_key`) | Next speed preset, wrapping around; the speed is printed in the terminal. Modern pacing only. |
| `F12` (`controls.report_key`) | Marks the moment with a screenshot for a [bug report](Troubleshooting.md). |

Every one of these is a binding you can change or set to `off`; see [`[controls]`](Settings.md#controls).

With the automatic camera (`game.camera = "auto"`, the default), the camera returns to its own work a short while
after you stop touching it. With `"manual"` it stays where you leave it.

`controls.camera_sensitivity = "original"` uses raw pointer motion and a discrete-wheel response; the default
`"relative"` scales a drag to the displayed scene size.

### Window dragging

With `drag.window_move = true` and `drag.camera_rotation = true` (as in `--preset original`), the central circle
(radius 0.35 of the shorter window side) orbits the camera; dragging outside it moves the window and shows the move
arrows, unless **Fix** is on. With camera rotation off, dragging moves the window everywhere.

### Trackpad and touchscreen

Trackpads can click and drag like a mouse; two-finger scrolling zooms when the desktop sends scroll events to the game.

On a touchscreen:

- Drag with one finger to turn the camera.
- Pinch to zoom.
- Tap the buy box to purchase.

Touch does not open the menu; use the secondary mouse or trackpad click. If a menu is already open, its controls can be
tapped.

## Buying from the TV shop

When the TV shop opens an offer, the cursor changes to the original "pay" cursor over the buy box. **Click the buy box to
buy** the item with the money Osaka has. If you do nothing, the offer runs out unbought. A purchase is refused when
the money is short. The ending is also a shop offer.

If you would rather not click, `game.autobuy = true` buys the offer by itself once `game.autobuy_windup_ms` (5 seconds by
default) have passed and the balance covers it.

## The menu

A right click pauses the game and slides the configuration panel in from the left. With `drag.window_move = true`, you
can still drag the window outside the panel unless **Fix** is on. The panel shows Osaka's balance, your progress, and
these rows (the filled star marks the current value):

| Row | Choices |
|---|---|
| Resolution | small 640x480, medium 800x600, big 1280x1024 |
| Shape | clipped speech-bubble window (X11 only), normal window, borderless fullscreen |
| Fix | keep the window where it is (X11 and Windows only) |
| Topmost | keep the window above others (X11 and Windows only) |
| Camera | automatic or manual |
| Hirahira | on or off (the original setting of that name) |
| Sound | on or off |

Every change is applied at once and written to the settings file. The panel also has **Decide**, which closes it and
resumes the game, **Initialize** and **Quit**. Initialize and Quit ask for confirmation, with the safe choice selected,
so a stray Enter never confirms.

Initialize does not erase anything immediately: it queues a restart from the original fresh state. At the next start,
the fresh progression is saved before the request is cleared, and the previous save is kept as the backup under the
usual backup rules.

Inside the panel, `Tab`, `Shift+Tab` and the arrow keys move between controls. `Enter` or `Space` activates the
focused control. Use **Decide** to resume.

## Saving your progress

Progress is saved automatically in the save that plays (`default` unless you chose another: [Saves](Saves.md)), and only
one running session owns a save at a time. Useful options of `openosaka play`:

| Option | Effect |
|---|---|
| `--persistence off` | Play without saving. |
| `--recover-backup` | Restore the backup save over a damaged or missing primary save. |
| `--saves-dir DIR` | Use another saves folder. |
| `--set game.save=NAME` | Play another save for this run. |
| `--seed N` | Repeat a run: the same seed gives the same game. The default is a new random seed, printed at start. |
| `--world-seconds S` | Start at this time of day, in seconds from midnight. |

`openosaka play --help` lists all options. Several have a [setting](Settings.md) of the same meaning (`game.seed`,
`game.persistence`, `paths.saves`).

## Startup window

The first start creates the [settings file](Settings.md) with documented defaults and never overwrites an existing one.

The startup window stays up until `window.startup_hud_ms` milliseconds have passed since the program started loading
(1.5 seconds by default; the `original` preset uses 5 seconds; `0` shows none). It shows the OpenOsaka splash unless
[`window.splash`](Settings.md#window) picks the original's bitmap, a PNG of your own, or nothing.

## System tray

Click the OpenOsaka tray icon for its menu:

| Entry | What it does |
|---|---|
| **Show Window** | Asks your desktop to bring the game forward; Wayland compositors decide whether to grant focus. Not in the wallpaper's menu. |
| **Speed** | Runs the game at one of `game.speed_presets` (the running speed is marked; `F9` in the window changes it too). Not shown under `original` pacing, where the speed has no effect. |
| **Switch to Wallpaper** / **Switch to Window** | Described below. |
| **Open Saves Folder** | Opens the folder of your [saves](Saves.md) in the file manager; off when persistence is off. |
| **Open Reports Folder** | Opens the folder where `openosaka report` writes its zips (made if it is missing). |
| **Open Mods Folder** | Opens the installed mods folder; off when it is unavailable. |
| **Open Settings** | Opens the [settings file](Settings.md) in your editor. |
| **Quit OpenOsaka** | The same shutdown path as closing the window. |

The tray is on by default on Windows and on Linux desktops that support StatusNotifierItem (GNOME needs an extension for
it); set [`app.tray`](Settings.md#app) to `false` to turn it off on the next launch. Some Linux panels use right-click
for tray menus.

**Switch to Wallpaper** saves and closes the window, then opens the [wallpaper](Wallpaper.md) with the same content
and profile. It does not change `app.mode` in your settings. With persistence off, the other mode starts a new
session.

The switch needs the wallpaper executable next to the game and modern pacing. On Linux it also needs a Wayland session
with layer-shell support, or an X11 session.

## Speed and pacing

`game.pacing` has two values:

- `modern` (the default) runs the game on an exact fixed clock, independent of the frame rate. `game.speed` scales that
  clock (`2.5` runs 2.5 times faster), and `F9` cycles through `game.speed_presets` (0.5, 1, 2, 4 and 10 by default).
  With `modern.interpolation` the window draws the in-between state of two game updates, so slow motion and high speed
  stay smooth.
- `original` ties the game to the frame rate, one update per presented frame, as the original did. The speed key has no
  effect. The [`original` preset](Settings.md#presets) sets this together with the rest of the original's presentation.

At high speeds the game can request updates faster than the computer can run them. An overloaded window may group
updates and show fewer intermediate frames; controls are handled between these short groups and sound events are played
in update order. Their real-time spacing can vary under load. The requested multiplier is not guaranteed.

## On battery

While the computer runs on battery, or in the system's power-saving mode, the window presents at most `frame.battery_fps`
frames per second (30 by default; never above `frame.max_fps`; `0` turns this off). The game itself keeps running at its
usual rate and `modern.interpolation` keeps the motion smooth, so what you give up is how often a frame is drawn, which is
the part that costs a battery most. On mains the cap is lifted. `original` pacing is never capped this way: its frame rate
is the game speed. A capture run (`openosaka play --capture`) is never capped either.

| System | How it is detected |
|---|---|
| Linux | No mains or USB supply is online and the computer has a battery (`/sys/class/power_supply`); or the platform profile is `low-power` (`/sys/firmware/acpi/platform_profile`). A desktop is never on battery. Read at the start and every 10 seconds. |
| Windows | The system power status: the mains are offline, or battery saver or energy saver is on. Read at the start and every 10 seconds. |

A change of power source takes effect at the next check, within 10 seconds.
