# Settings

OpenOsaka keeps its settings in one TOML file. The first run creates it with every setting documented next to its
default, and OpenOsaka never overwrites an existing file.

| Platform | Location |
|---|---|
| Linux | `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `~/.config/openosaka/settings.toml` |
| Windows | `%APPDATA%\OpenOsaka\settings.toml` |

The file is organised in sections, each with one purpose: `[paths]` (where things live), `[app]` (how the program runs),
`[game]` (the simulation), `[window]` (the game window), `[display]` (the picture's size and fit), `[graphics]` (how it
is drawn), `[color]` (brightness and grading), `[frame]` (frame pacing), `[audio]`, `[modern]`, `[wallpaper]`, `[controls]` and
`[debug]`. Every setting is a `section.key`, for example `frame.present_mode = "immediate"`. Unknown sections, unknown keys and
values of the wrong type are errors that name the key. A `settings.conf` of the old flat format is not read; the
program only warns about it.

## Change a setting

Edit the file, or use `openosaka config`:

```sh
openosaka config show                      # settings that differ from the defaults, and where each comes from (--all, --json)
openosaka config set graphics.backend vulkan
openosaka config get graphics.backend
openosaka config reset graphics.backend    # one key back to its default (--all --yes: the whole file)
openosaka config preset list | show NAME | apply NAME  # presets: named groups of settings (see below)
openosaka config preset create NAME | edit NAME | delete NAME
openosaka config explain [graphics.backend] # accepted values, default and documentation
openosaka config path | edit               # print the file; open it in $VISUAL/$EDITOR and check it afterwards
```

`openosaka config explain` is the authoritative reference of every key, accepted values and defaults; the tables below
are a summary of it.

## One-off overrides and other files

Every command accepts these global options:

| Option | Meaning |
|---|---|
| `--config FILE` | Use this settings file instead of the default one. |
| `--content DIR` | Use this imported content directory. |
| `--preset NAME` | Apply a [preset](#presets) for this run. |
| `-s`, `--set KEY=VALUE` | Override one setting for this run, for example `--set frame.present_mode=immediate`. Repeatable. |

The precedence is: defaults, then the file, then `--preset`, then `--set`, then `--content`. `openosaka-wallpaper` accepts the same options.

## Presets

A preset is a named group of settings applied together. Two are built in:

| Preset | What it sets |
|---|---|
| `original` | The original game's pacing and look: `game.pacing = "original"`, `game.speed = 1.0`, `game.autobuy = false`, `display.fit = "letterbox"`, `display.ui_scale = "original"`, `frame.max_fps = 60`, `frame.present_mode = "immediate"`, `window.splash = "original"`, `window.startup_hud_ms = 5000`, all `graphics.*` and `color.*` at plain values, all `modern.*` `false`. The frame rate is the game speed, so it is capped at 60. |
| `default` | The same settings back at their defaults. Applied after `original`, it undoes it, but to the shipped defaults, not to the values you had before. |

```sh
openosaka config preset list              # the built-in presets, then yours
openosaka config preset show original     # the settings a preset sets
openosaka config preset apply original    # write them into the settings file (all or nothing)
openosaka --preset original play          # use them for this run only; nothing is written
```

`apply` writes the preset's settings as ordinary lines of the settings file; to leave `original`, apply `default` (it
comments those lines out again, so the settings return to their defaults). With `--preset`, a setting from the preset
wins over the file, and `--set` wins over the preset. `openosaka --preset NAME config show` marks such settings
`preset`.

Your own presets are files `presets/NAME.toml` in the folder of the settings file. A preset file has the sections and
keys of the settings file and lists only what the preset sets; every value is checked as in the settings file. A name is
made of lowercase letters, digits, `-` and `_`, and cannot be `default` or `original`. A `.toml` file there whose name
does not follow these rules is never read, and `openosaka config preset list` prints a `warning:` line for it. A
relative path in a preset, such as a `window.splash` image, resolves against the settings file's folder. For example,
`presets/quiet.toml`:

```toml
[audio]
volume = 30
mute_when_hidden = true
```

`openosaka --preset quiet play` plays with it, and `openosaka config preset apply quiet` makes it permanent.

### Create, edit and delete your presets

You do not have to write the file by hand:

```sh
openosaka config preset create quiet                   # the settings that differ from the defaults, as `config show` lists them
openosaka config preset create quiet audio.volume ...  # exactly the settings you name, at their current value
openosaka config preset create mine --from original    # a copy of another preset, to change afterwards
openosaka config preset edit mine                      # open it in $VISUAL/$EDITOR; it is checked afterwards
openosaka config preset delete mine                    # asks first; --yes skips the question
```

Without settings, `create` takes what `config show` lists as changed: your settings file together with the `--set`
and `--preset` of the same command, so `openosaka --preset original --set frame.max_fps=30 config preset create
slow` makes a variant of `original`. Settings that belong to this computer are left out, and the command says which:
`paths.*`, `game.seed`, `game.initialize`, `game.save`, `app.mode` and `wallpaper.output`. Name them to include them. A
preset that already exists is replaced only with `--force`, and `default` and `original` can be neither created nor
edited nor deleted. `delete` removes only the preset's file: lines that `apply` already wrote into the settings file
stay.

## Reference

### `[paths]`

| Key | Default | Meaning |
|---|---|---|
| `paths.content` | `content` | Directory with the imported content. A relative path resolves against the settings file. |
| `paths.mods` | `mods` | Directory with the installed [mods](../modding/Overview.md). A missing directory means no mods. |
| `paths.saves` | unset | The directory that holds your [saves](Saves.md), one folder per save. Unset uses `saves` in the user state directory. |

### `[app]`

How the program runs.

| Key | Default | Meaning |
|---|---|---|
| `app.mode` | `window` | `window`, or `wallpaper` (see [Wallpaper](Wallpaper.md)). |
| `app.tray` | `true` | Show a system tray icon on Windows or a Linux desktop with StatusNotifierItem support. Takes effect on the next launch. |

### `[game]`

| Key | Default | Meaning |
|---|---|---|
| `game.seed` | unset | Seed of the game's random numbers (0 to 4294967295). Unset picks a new one each run. |
| `game.pacing` | `modern` | `modern` or `original`; see [Playing](Playing.md#speed-and-pacing). |
| `game.speed` | `1.0` | Speed multiplier, modern pacing only. |
| `game.speed_presets` | `[0.5, 1.0, 2.0, 4.0, 10.0]` | The speeds the speed key cycles through. |
| `game.autobuy` | `false` | Buy the shop offer without a click once the windup has passed and the balance covers it. |
| `game.autobuy_windup_ms` | `5000` | How long the offer stays open before autobuy clicks. |
| `game.initialize` | `false` | The next window start begins from the original fresh state, then this key goes back to `false`. |
| `game.hirahira` | `true` | The original Hirahira menu setting. |
| `game.persistence` | `true` | Keep progress in the save that plays. |
| `game.save` | `"default"` | The save that plays: a name from `openosaka save list`. `openosaka save use NAME` sets it. See [Saves](Saves.md). |
| `game.camera` | `auto` | The automatic or the `manual` camera. |

### `[window]`

The game window.

| Key | Default | Meaning |
|---|---|---|
| `window.width`, `window.height` | `800`, `600` | Initial window size in physical pixels. Set both or neither. |
| `window.fullscreen` | `windowed` | `windowed` or `borderless`. |
| `window.clip` | `false` | The speech-bubble window, shaped by the original mask (X11 only). |
| `window.fix_position` | `false` | Keep the window where it is (X11 and Windows only). |
| `window.topmost` | `false` | Keep the window above others (X11 and Windows only). |
| `window.splash` | `"openosaka"` | What the startup window shows: `"openosaka"`, `"original"` (the game's own bitmap), `"off"`, or a PNG path relative to the settings file (`./original` for a keyword name). A bad file warns and shows `"openosaka"`. |
| `window.startup_hud_ms` | `1500` | How long the startup window stays up, from the start of loading; `0` shows none. |

### `[display]`

The size and fit of the picture, for the window and the wallpaper.

| Key | Default | Meaning |
|---|---|---|
| `display.resolution` | `big` | Canvas of the original: `small` 640x480, `medium` 800x600, `big` 1280x1024. |
| `display.fit` | `expand-both` | `letterbox` adds black bars; `expand-horizontal`, `expand-vertical` and `expand-both` reveal more of the 3D scene on wider, taller or any surface. The interface stays centred at the original aspect. |
| `display.ui_scale` | `proportional` | `proportional` lays the 2D interface out in a logical 480-high viewport; `original` uses canvas pixels. |

### `[graphics]`

How the scene is drawn.

| Key | Default | Meaning |
|---|---|---|
| `graphics.backend` | `auto` | `auto`, `vulkan`, `dx12` or `opengl`. `auto` tries Vulkan then OpenGL (on Windows Vulkan, `dx12`, OpenGL). `dx12` is Windows only. |
| `graphics.gpu` | `auto` | Which card renders: `auto`, `high-performance`, `low-power`, or part of an adapter's name (`nvidia`, `intel`). An unknown name warns and uses `auto`. Read at startup. |
| `graphics.mipmaps` | `false` | Smoother textures at a distance; `false` is the original's sampling. `anisotropy` and `mipmap_bias` apply only when this is `true`. |
| `graphics.anisotropy` | `16` | Anisotropic filtering of scene textures, `1` to `16`, for sharper slanted floors and walls; `1` is off. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.mipmap_bias` | `-1.0` | Mip level offset, `-2.0` to `2.0`: negative is sharper, positive softer, `0` is the card's own choice. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.texture_compression` | `auto` | `auto` keeps scene textures compressed (BC7) on cards that support it, saving GPU memory with no visible change; `off` uses plain pixels. Read at startup. |
| `graphics.antialiasing` | `off` | `off`, `msaa2`, `msaa4` or `msaa8`: multisample anti-aliasing of the 3D view's geometry edges. It costs GPU memory, which grows further with `graphics.render_scale` above `1.0`. Read at startup. |
| `graphics.post_aa` | `off` | `off`, `fxaa` or `smaa`: post-process anti-aliasing of the 3D view. `fxaa` is cheap and slightly soft; `smaa` is sharper and heavier. With `fxaa`, keep `graphics.sharpen` low. Read at startup. |
| `graphics.render_scale` | `1.0` | Size of the 3D view relative to the window, `0.25` to `2.0`: below `1.0` is cheaper and softer, above `1.0` supersamples for smoother edges but uses much more GPU memory. The interface stays sharp. Read at startup. |
| `graphics.upscale_filter` | `"linear"` | `"linear"`, `"nearest"` or `"bicubic"`: how a 3D view drawn below `1.0` is stretched (soft, blocky, sharper). Read at startup. |
| `graphics.sharpen` | `0` | Sharpening of the 3D view, `0` to `100` percent; `0` is off. Use a low value with `graphics.post_aa = "fxaa"`. Read at startup. |

### `[color]`

Brightness and grading of the picture. Every key here changes the 3D view only; the interface is drawn afterwards at full size and keeps its colours (except `color.ui_brightness`).

| Key | Default | Meaning |
|---|---|---|
| `color.brightness` | `100` | Brightness of the 3D view, `0` to `200` percent; `0` is black, `100` unchanged. Read at startup. |
| `color.ui_brightness` | `100` | Brightness of the in-game interface, `0` to `200` percent; `0` is black, `100` unchanged. Read at startup. |
| `color.gamma` | `1.0` | Gamma of the 3D view, `0.2` to `3.0`: above `1` lightens mid-tones, below `1` darkens them. Read at startup. |
| `color.contrast` | `100` | Contrast of the 3D view, `0` to `200` percent; `0` is flat grey, `100` unchanged. Read at startup. |
| `color.saturation` | `100` | Saturation of the 3D view, `0` to `200` percent; `0` is black and white, `100` unchanged. Read at startup. |

### `[frame]`

Frame pacing and caps.

| Key | Default | Meaning |
|---|---|---|
| `frame.present_mode` | `"fifo"` | `"fifo"` waits for the vertical blank (no tearing); `"fifo-relaxed"` tears only when late; `"mailbox"` is low latency; `"immediate"` may tear. Window only. |
| `frame.latency` | `1` | Frames the GPU may queue ahead of the display, 1 to 3: lower is less input latency, higher is smoother. |
| `frame.max_fps` | `60` | Frame cap; `0` is uncapped. |
| `frame.battery_fps` | `30` | Frame cap on battery or in power-saving mode, never above `frame.max_fps`; `0` is no cap. Modern pacing only. See [Playing](Playing.md#on-battery). |

### `[audio]`

| Key | Default | Meaning |
|---|---|---|
| `audio.enabled` | `true` | Sound on or off. |
| `audio.volume` | `100` | Master volume in percent, 0 to 100. |
| `audio.mute_when_hidden` | `true` | Silence the game while its window is hidden or the wallpaper is paused; missed cues are not replayed. |

### `[modern]`

These improve on the original and change only how the game is presented, not the rules. Turn them off for the original look.

| Key | Default | Meaning |
|---|---|---|
| `modern.smooth_transitions` | `true` | Blend between animations instead of snapping. |
| `modern.smooth_lighting` | `true` | Blend the room light changes. |
| `modern.secondary_physics` | `true` | The modern hair and dress physics, colliding with body, floor and furniture. |
| `modern.interpolation` | `true` | Draw the in-between state of two game updates at the display rate (window only, modern pacing only). |

### `[wallpaper]`

| Key | Default | Meaning |
|---|---|---|
| `wallpaper.output` | `all` | The output the wallpaper covers: `all` or an output name. |
| `wallpaper.fps` | `60` | Frame cap; `0` follows the display rate. |
| `wallpaper.idle_pause_s` | `300` | Seconds without input before it stops drawing and frees its GPU memory; `0` never. |
| `wallpaper.pause_on_battery` | `true` | Stop drawing and free GPU memory while on battery. |
| `wallpaper.pause_on_power_saver` | `true` | Stop drawing and free GPU memory while the system's power-saving mode is on. |
| `wallpaper.pause_on_fullscreen` | `true` | Stop drawing while another application is full screen or a window covers the output. |
| `wallpaper.mouse` | `true` | The mouse over the visible desktop turns the camera (drag), zooms (wheel) and buys from the TV shop (click). `false` leaves the desktop to the system. |
| `wallpaper.share_scene` | `false` | Outputs of the same shape and different sizes, such as two 16:9 screens, draw one scene and the smaller ones show it scaled down. Read at startup. See [Wallpaper](Wallpaper.md#several-outputs). |

### `[controls]`

Each key takes a **binding**: a keyboard key (`F1` to `F12`, `A` to `Z`, `0` to `9`, `Escape`, `Space`, `Enter`, `Tab`,
`Backspace`, `Insert`, `Delete`, `Home`, `End`, `PageUp`, `PageDown`, the arrows, `Shift`, `Ctrl`, `Alt`), a mouse
button (`mouse:left`, `mouse:right`, `mouse:middle`) or `wheel`, optionally after `ctrl+`, `alt+` and `shift+`
(`shift+mouse:left`), or `off` to switch that input off. Names are not case-sensitive. Keys are physical positions: `Q`
is the key that is `Q` on a QWERTY keyboard, whatever the layout prints on it. No two inputs may share a binding, except
the camera and the shop, which share the left button because where the cursor is decides which one a press means; the
wheel is only for `controls.zoom_key`. A binding is held with the modifiers it lists, and others may be held too
(`mouse:left` still turns the camera with Shift held); when several match one press, the one that lists the most
modifiers wins. The exit cannot be Tab, Enter, Space or an arrow key: the menu panel navigates with them. Closing the
window with its title bar, the tray menu and the exit signals are not bindings and always work.

| Key | Default | Meaning |
|---|---|---|
| `controls.exit_key` | `Escape` | Saves and exits, even with the menu or a dialog open (window). |
| `controls.menu_key` | `mouse:right` | Opens the in-game menu (window). |
| `controls.camera_key` | `mouse:left` | Held, a drag orbits the camera, and in the window's move area moves the window. Also the wallpaper's. |
| `controls.shop_key` | `mouse:left` | Buys the TV shop offer under the cursor. Also the wallpaper's. |
| `controls.zoom_key` | `wheel` | Zooms the camera; `off`, or `ctrl+wheel` and the like. Also the wallpaper's. |
| `controls.zoom_invert` | `false` | Reverses the wheel: it zooms the other way (window and wallpaper). |
| `controls.shift_key` | `Shift` | While held, the camera's shift state (window). |
| `controls.speed_key` | `F9` | Next speed preset (window, modern pacing). |
| `controls.report_key` | `F12` | Marks a bug moment with a screenshot (window). |

### `[debug]`

| Key | Default | Meaning |
|---|---|---|
| `debug.journal` | `true` | Record every play session so a developer can replay it. |
| `debug.journal_keep` | `10` | How many of the latest journals are kept (1 to 1000). |
