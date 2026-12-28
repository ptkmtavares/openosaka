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
| Right click (`controls.menu_key`), or a finger held still on a touchscreen | Opens the menu. |
| `Esc` (`controls.exit_key`) | Saves and exits. With the OpenOsaka menu open it goes back instead ([The menu](#the-menu)); the original panel keeps `Esc` as exit. |
| `F9` (`controls.speed_key`) | Next speed preset, wrapping around; the speed is printed in the terminal. Modern pacing only. |
| `F12` (`controls.report_key`) | Marks the moment with a screenshot for a [bug report](Troubleshooting.md). |

Every one of these is a binding you can change or set to `off`; see [`[controls]`](Settings.md#controls).

With the automatic camera (`game.camera = "auto"`, the default), the camera returns to its own work a short while
after you stop touching it. With `"manual"` it stays where you leave it.

`controls.camera_sensitivity = "original"` uses raw pointer motion and a discrete-wheel response; the default
`"relative"` scales a drag to the displayed scene size.

The view glides for a fraction of a second to where you turn or zoom it. Turn off **Smooth camera** in the menu's Motion
group (`modern.smooth_camera`) to move it at once, as the original does.

### Window dragging

With `drag.window_move = true` and `drag.camera_rotation = true` (as in `--preset original`), the central circle
(radius 0.35 of the shorter window side) orbits the camera; dragging outside it moves the window and shows the move
arrows, unless **Lock position** is on. With camera rotation off, dragging moves the window everywhere.

### Trackpad and touchscreen

Trackpads can click and drag like a mouse; two-finger scrolling zooms when the desktop sends scroll events to the game.

On a touchscreen:

- Drag with one finger to turn the camera.
- Pinch to zoom.
- Tap the buy box to purchase.
- Hold one finger still for half a second to open the menu.

With a menu open, tap its controls.

## Buying from the TV shop

When the TV shop opens an offer, the cursor changes to the original "pay" cursor over the buy box. **Click the buy box to
buy** the item with the money Osaka has. If you do nothing, the offer runs out unbought. A purchase is refused when
the money is short. The ending is also a shop offer.

If you would rather not click, `game.autobuy = true` buys the offer by itself once `game.autobuy_windup_ms` (5 seconds by
default) have passed and the balance covers it.

## The menu

A right click (`controls.menu_key`) pauses the game and slides the menu in over the room. The menu has three tabs, with
a badge in the corner that names the current one:

| Tab | What it does |
|---|---|
| Settings | The settings of the game window ([settings file](Settings.md)), in groups, with a search field, a "Changed" view and [presets](Settings.md#presets). A setting that applies now is applied and written to the file at once; one that needs a restart waits and is listed in the sheet at the foot of the menu. A setting both the window and the [wallpaper](Wallpaper.md) read has an **On the wallpaper** card: **Its own** gives the wallpaper a value of its own, written to its table in the settings file (`[wallpaper.audio]`), and **Same** takes it back. |
| Saves | The saves in the saves folder: the one that plays, the others, the items a save owns. You can start another save, start one over, copy, rename, delete, export and import ([Saves](Saves.md)). |
| Mods | The mods in the mods folder: turn them on and off, change their load order, add, update and remove ([Installing mods](../modding/Installing-Mods.md)); an update takes only a file that holds the mod you chose. The detail of a mod lists the files it adds or replaces and, per rule file, the rules it adds, changes or removes. |

Changes that need a restart (another save, a mod change, a setting that applies at the next start) are queued. The foot
of the menu counts them; its sheet lists each one with an **Undo**, and **Restart now** saves the game and starts it
again with them applied. Closing the menu keeps the queue, and so does **Later**: the changes are made when the game
closes.

| Input | What it does |
|---|---|
| `1`, `2`, `3`, `Ctrl+Tab` | Switch between the tabs. |
| `/` (`controls.search_key`) | Focus the search field of the tab. |
| `Esc` (`controls.back_key`), `Backspace` | Go back: close a dialog, then the sheet or the shelf, then the menu. |
| The menu key | Close the menu. |
| Hold `P` (`controls.peek_key`) | Fade the menu away to look at the room. |
| `Tab`, `Shift+Tab`, arrow keys, `Enter`, `Space` | Move between controls and use them. |

**Quit** asks for confirmation, saves and closes the game; the exit key, when it is not one of the keys the menu uses
(by default `Esc` goes back instead), does the same without asking. With `drag.window_move = true`, a left drag outside the panel moves the window unless
**Lock position** is on.

How the menu looks is set by the [`[interface]`](Settings.md#interface) keys: colours (`interface.menu_theme`),
motion (`interface.menu_motion`), the darkening of the room (`interface.menu_dim`), text size, the key hints and the
item stickers (`interface.item_stickers`).

Menu sounds follow the game's volume and mute settings. Changing tab, section or filter, and row each have their own
sound, from the fullest for a tab to the lightest for a row. Sliders give feedback as their value changes during a drag,
before the setting is saved on release. Point at an item sticker on a shelf for a soft pop. Click the star badge in quick
succession to spin it faster and hear higher notes.

### The original panel

`window.menu = "original"` (set by the `original` preset) plays the game's own panel instead. It slides in from the
left and shows Osaka's balance, your progress, and these rows (the filled star marks the current value):

| Row | Choices |
|---|---|
| Resolution | small 640x480, medium 800x600, big 1280x1024 |
| Shape | clipped speech-bubble window ([Clip](Settings.md#the-clipped-window)), normal window, borderless fullscreen |
| Fix | keep the window where it is (X11 and Windows only) |
| Topmost | keep the window above others (X11 and Windows only) |
| Camera | automatic or manual |
| Hirahira | on or off (the original setting of that name) |
| Sound | on or off |

Every change is applied at once and written to the settings file. The panel also has **Decide**, which closes it and
resumes the game, **Initialize** and **Quit**. Initialize and Quit ask for confirmation, with the safe choice selected,
so a stray Enter never confirms. `Esc` saves and exits, even with this panel open.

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
| **Pause Wallpaper** | Only in the wallpaper's menu, above Quit: freezes the picture and silences it until turned off ([The tray menu](Wallpaper.md#the-tray-menu)). |
| **Open Saves Folder** | Opens the folder of your [saves](Saves.md) in the file manager; off when persistence is off. |
| **Open Reports Folder** | Opens the folder where `openosaka report` writes its zips (made if it is missing). |
| **Open Mods Folder** | Opens the installed mods folder; off when it is unavailable. |
| **Open Settings** | Opens the [settings file](Settings.md) in your editor. |
| **Quit OpenOsaka** / **Quit Wallpaper** | The same shutdown path as closing the window; the wallpaper saves first. |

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
  clock (`2.5` runs 2.5 times faster), and `F9` cycles through `game.speed_presets` (0.5, 1, 5, 10 and 20 by default).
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
