# Settings

OpenOsaka's settings control the window size, the sound volume, the game speed and more. You do not need to change one to
play.

OpenOsaka keeps its settings in one TOML file, a plain text file of `key = value` lines. The first run creates it with
every setting documented next to its default, and OpenOsaka never overwrites an existing file.

Settings people change most often:

- [`graphics.backend`](#graphics): the graphics API used to draw (default `auto`).
- [`audio.volume`](#audio): master volume in percent (default `50`).
- [`game.speed`](#game): speed multiplier (default `1.0`).
- [`window.width` and `window.height`](#window): initial window size (default `800` and `600`).
- [`window.fullscreen`](#window): `windowed` or `borderless` (default `windowed`).
- [`app.mode`](#app): `window` or `wallpaper` (default `window`).

The file is at:

| Platform | Location |
|---|---|
| Linux | `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `~/.config/openosaka/settings.toml` |
| Windows | `%APPDATA%\OpenOsaka\settings.toml` |

The file is organised in sections, each with one purpose:

- `[paths]`: where things live.
- `[app]`: how the program runs.
- `[game]`: the simulation.
- `[window]`: the game window.
- `[display]`: the picture's size and fit.
- `[interface]`: how the in-game menu looks.
- `[graphics]`: how it is drawn.
- `[color]`: brightness and grading.
- `[frame]`: frame pacing.
- `[audio]`, `[modern]`, `[wallpaper]` and `[controls]`.
- `[drag]`: what a drag does.
- `[debug]`.
- `[mod_options]`: what you chose for the [options of your mods](../modding/Rules.md#options), written by the Mods page of
  the menu. Its keys are the option names, such as `"my-mod:mood" = "giggly"`; `config set` and `--set` do not take them.

Every setting is a `section.key`, for example `frame.present_mode = "immediate"`. Unknown sections, unknown keys and
values of the wrong type are errors that name the key.

## Change a setting

Edit the file in a text editor, or use `openosaka config` in a terminal. These are the commands:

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

For both edit commands, a nonempty `VISUAL` takes precedence over `EDITOR`. If its entire value is an existing file,
it is used as the editor path, including any spaces. Otherwise, the value is split on whitespace into a program and
arguments (for example, `code -w`); quotes are not interpreted. The file to edit is appended as the last argument.

`openosaka config explain` is the authoritative reference of every key, accepted values and defaults. The tables below
are a summary of it.

`config set`, `config reset` and `config preset apply` update the file in place: comments, other keys and line endings
stay. While one runs it holds a lock file, `settings.toml.lock`, next to the settings file; the empty file stays
afterwards and can be ignored (keep it out of version control and backups). A file that writes a section or key in
another TOML spelling (`[ audio ]`, `"volume" = 5`, an inline table) is refused by these commands instead of being
edited twice; use `[audio]` and `volume = 5`, or edit the file by hand.

The running game applies most edits when you save. Both the window and the wallpaper apply `audio.*`, `game.camera`,
`game.hirahira`, `game.speed`, `[color]`, `graphics.render_scale`, `graphics.upscale_filter`, `graphics.sharpen`,
`graphics.post_aa`, `frame.latency`, `frame.max_fps`, `frame.battery_fps`, `display.resolution`, `display.fit`,
`modern.smooth_transitions`, `modern.smooth_lighting`, `modern.smooth_camera`, `modern.secondary_physics` and the keys
of `[controls]` and `[drag]` that the frontend reads. The window also applies `frame.present_mode`, `modern.interpolation`,
`window.fullscreen`, `window.clip`, `window.fix_position` and `window.topmost`; the wallpaper also applies the
`wallpaper.on_*` keys and `wallpaper.per_monitor`. The speed and the frame caps apply only with modern pacing. Every other key, `display.ui_scale` and `wallpaper.idle_pause_s` among
them, takes effect at the next launch and is marked `(restart required)` in the generated file.
`openosaka config explain KEY` shows `live` or `restart` for any settings file, including files without these
comments.

Reloads keep the command-line overrides and report applied changes and pending restarts on stderr. If the file
is invalid or missing, OpenOsaka keeps the settings in use until you save a valid file. A change that the platform
refuses, such as `window.topmost` on Wayland, is reported and the previous value stays in force.

The in-game menu writes its settings to the TOML file, and editing the same settings in the file moves the
menu marks. The menu's Initialize entry is the exception: it takes effect at the next launch. Speed changes made in
the tray or with the speed key last for the session only. On the wallpaper, a change that would make the wallpaper
take or release the pointer (binding the first pointer input or unbinding the last one) needs a restart.

## One-off overrides and other files

Every command accepts these global options:

| Option | Meaning |
|---|---|
| `--config FILE` | Use this settings file instead of the default one. |
| `--content DIR` | Use this imported content directory. |
| `--preset NAME` | Apply a [preset](#presets) for this run. |
| `-s`, `--set KEY=VALUE` | Override one setting for this run, for example `--set frame.present_mode=immediate`. Repeatable. |

`openosaka --help` lists the setting keys and accepted values under `--set`. `openosaka config explain KEY` also
shows the description and default. `openosaka --set KEY` reports that key's accepted values without changing a setting.

When the same setting is given in several places, the later item in this list wins:

1. The defaults.
2. The file's shared values.
3. The file's table of the running frontend (see [Window and wallpaper](#window-and-wallpaper)).
4. `--preset`.
5. `--set`.
6. `--content`.

`openosaka-wallpaper` accepts the same options.

## Presets

A preset is a named group of settings applied together. Two are built in:

| Preset | What it sets |
|---|---|
| `original` | The original game's pacing and look: `game.pacing = "original"`, `game.speed = 1.0`, `game.autobuy = false`, `game.hidden_content = false`, `display.fit = "letterbox"`, `display.ui_scale = "original"`, `frame.max_fps = 60`, `frame.present_mode = "immediate"`, `window.splash = "original"`, `window.menu = "original"`, `window.startup_hud_ms = 5000`, `drag.window_move = true`, the picture-quality `graphics.*` keys and `color.*` at plain values, all `modern.*` `false`. The frame rate is the game speed, so it is capped at 60. |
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
made of at most 64 lowercase letters, digits, `-` and `_`, starts with a letter or digit, cannot be a Windows device
name such as `con`, and cannot be `default` or `original`. A `.toml` file there whose name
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

## Window and wallpaper

One file serves both frontends, the window and the wallpaper. The `Scope` column of the reference tells who reads a key: `window` or `wallpaper` (only that frontend), `shared` (both), `install` (one value for the whole installation, whichever frontend needs it; it cannot differ by frontend).

A shared key may be given a value of a frontend's own in a table named after it, `[window.SECTION]` or `[wallpaper.SECTION]`:

```toml
[controls]
camera_key = "mouse:left"      # the window, and the wallpaper unless it says otherwise

[wallpaper.controls]
camera_key = "off"             # the wallpaper only: its mouse does not turn the camera
```

- A frontend's own table accepts only shared keys; any other key is an error that names its scope.
- When a shared value and the frontend's own value are both set, the frontend's wins, whatever the order in the file.
- From the command line, `--set wallpaper.controls.camera_key=off` and `openosaka config set controls.camera_key off --surface wallpaper` do the same; `openosaka config reset controls.camera_key --surface wallpaper` removes the line so the shared value applies again.
- `openosaka config show --surface wallpaper` prints the values the wallpaper reads and which layer gave each.
- A table of one frontend that would make the other frontend's settings invalid is refused for both.
- The wallpaper's mouse is on while the camera, the TV shop or the zoom has a binding there (the camera counts only while `drag.camera_rotation` is on). To leave the desktop to the system, turn the three off for the wallpaper only: `camera_key`, `shop_key` and `zoom_key` set to `"off"` in `[wallpaper.controls]`.

## Reference

### `[paths]`

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `paths.content` | install | `content` | Directory with the imported content. A relative path resolves against the settings file. |
| `paths.mods` | install | unset | Directory with the installed [mods](../modding/Overview.md). When unset, `mods` next to the content directory. A missing directory means no mods. |
| `paths.saves` | install | unset | The directory that holds your [saves](Saves.md), one folder per save. Unset uses `saves` in the user state directory. |

### `[app]`

How the program runs.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `app.mode` | install | `window` | `window`, or `wallpaper` (see [Wallpaper](Wallpaper.md)). |
| `app.tray` | shared | `true` | Show a system tray icon on Windows or a Linux desktop with StatusNotifierItem support. Takes effect on the next launch. |

### `[game]`

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `game.seed` | shared | unset | Seed of the game's random numbers (0 to 4294967295). Unset picks a new one each run. |
| `game.pacing` | shared | `modern` | `modern` or `original`; see [Playing](Playing.md#speed-and-pacing). |
| `game.speed` | shared | `1.0` | Speed multiplier, modern pacing only. |
| `game.speed_presets` | shared | `[0.5, 1.0, 5.0, 10.0, 20.0]` | The speeds the speed key cycles through, and the ones the tray's **Speed** menu offers. |
| `game.autobuy` | shared | `false` | Buy the shop offer without a click once the windup has passed and the balance covers it. |
| `game.autobuy_windup_ms` | shared | `5000` | How long the offer stays open before autobuy clicks. |
| `game.initialize` | install | `false` | The next window start begins from the original fresh state, then this key goes back to `false`. |
| `game.hirahira` | shared | `true` | Filters which outfits Osaka can wear. See [Hirahira](#hirahira). |
| `game.hidden_content` | shared | `true` | Osaka also uses content the original game stores and never reaches: she sometimes dozes or crawls at the kotatsu, sits up and wanders the room before going to bed or, rarely, goes out to answer the doorbell. She also makes faces the original never showed: startled by the doorbell, the teleporter, the light saber or the desk chair tipping over, gloomy at the bed, the desk or a brain freeze, pleased with her ice cream, the kotatsu or the new television. `false` plays only what the original played. The `original` preset sets it to `false`. |
| `game.persistence` | shared | `true` | Keep progress in the save that plays. |
| `game.save` | shared | `"default"` | The save that plays: a name from `openosaka save list`. `openosaka save use NAME` sets it. See [Saves](Saves.md). |
| `game.camera` | shared | `auto` | The automatic or the `manual` camera. |

#### Hirahira

Hirahira filters the outfits Osaka can choose at startup and when she changes clothes. It does not remove anything
from her wardrobe.

With Hirahira **off**, these ten outfits are excluded: `clothPink`, `clothBlue`, `clothPink2`, `clothCheerLeader`,
`clothHatan`, `clothAzmanga`, `clothYamayuri`, `etona`, `chuchu`, and `momo`. The default outfit (`clothDefault`) is
eligible. With Hirahira **on**, all owned outfits except `clothDefault` are eligible. If no outfit is eligible, Osaka
wears `clothDefault`.

### `[window]`

The game window.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `window.width`, `window.height` | window | `800`, `600` | Initial window size in physical pixels. Set both or neither. |
| `window.fullscreen` | install | `windowed` | `windowed` or `borderless`. |
| `window.clip` | install | `false` | The speech-bubble window, shaped by the original mask. See [The clipped window](#the-clipped-window). |
| `window.fix_position` | window | `false` | Keep the window where it is (X11 and Windows only). |
| `window.topmost` | window | `false` | Keep the window above others (X11 and Windows only). |
| `window.splash` | window | `"openosaka"` | What the startup window shows: `"openosaka"`, `"original"` (the game's own bitmap), `"off"`, or a PNG path relative to the settings file (`./original` for a keyword name). A bad file warns and shows `"openosaka"`. |
| `window.menu` | window | `"openosaka"` | The in-game menu: `"openosaka"` (settings, saves and mods) or `"original"` (the game's own settings panel). Takes effect at the next start. |
| `window.startup_hud_ms` | window | `1500` | How long the startup window stays up, from the start of loading; `0` shows none. |

#### The clipped window

`window.clip` cuts the window to the speech bubble of the original and drops its title bar; it does not go with
`window.fullscreen = "borderless"`. X11 and Windows give the window that shape, so clicks outside the bubble reach what
is behind. Wayland has no window shapes: the window stays a rectangle whose outside is see-through and still takes
clicks, and it needs a graphics driver that composites transparent windows (without one, a `warning:` line says so and
the window stays whole).

### `[display]`

The size and fit of the picture, for the window and the wallpaper.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `display.resolution` | shared | `big` | Canvas of the original: `small` 640x480, `medium` 800x600, `big` 1280x1024. |
| `display.fit` | shared | `expand-both` | `letterbox` adds black bars; `expand-horizontal`, `expand-vertical` and `expand-both` reveal more of the 3D scene on wider, taller or any surface. The interface stays centred at the original aspect; the ending's credits roll over the whole height. |
| `display.ui_scale` | shared | `proportional` | `proportional` lays the 2D interface out in a logical 480-high viewport, 800 high with `window.clip`; `original` uses canvas pixels. |

### `[interface]`

How the OpenOsaka in-game menu looks. The wallpaper has no menu and ignores these keys.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `interface.menu_theme` | window | `"room"` | Colours of the menu: `"room"` follows the room clock (light from 6:00 to 18:00), `"light"` or `"dark"`. |
| `interface.menu_motion` | window | `"full"` | `"reduced"` replaces the menu's turns, pops and flights with fades or nothing. |
| `interface.menu_dim` | window | `35` | How much the room darkens behind the menu, `0` to `60` percent. |
| `interface.text_size` | window | `100` | Text size of the menu, `55` to `130` percent. |
| `interface.key_hints` | window | `true` | Show the key hints at the foot of the menu. |
| `interface.item_stickers` | window | `true` | Show a picture of each shop item in the menu; `false` shows the symbol of its class. A picture that a mod brings always shows. |

### `[graphics]`

How the scene is drawn.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `graphics.backend` | shared | `auto` | `auto`, `vulkan`, `dx12` or `opengl`. `auto` tries Vulkan then OpenGL (on Windows Vulkan, `dx12`, OpenGL). `dx12` is Windows only. |
| `graphics.gpu` | shared | `auto` | Which card renders: `auto`, `high-performance`, `low-power`, or part of an adapter's name (`nvidia`, `intel`). An unknown name warns and uses `auto`. Read at startup. |
| `graphics.mipmaps` | shared | `false` | Smoother textures at a distance; `false` is the original's sampling. `anisotropy` and `mipmap_bias` apply only when this is `true`. |
| `graphics.room_shadows` | shared | `false` | Filtered shadows from the room, Osaka, and its items, in the colour of the original's furniture shadows. Osaka takes them too, from the room, from what she holds and from her own hair and arms, but softer than the room does. Also darkens the ambient light a little in the room's corners and where furniture meets the floor. Replaces the shadows painted under the base room's furniture and the original shadow under Osaka. Needs Vulkan or Direct3D 12. On unsupported adapters the game warns and leaves the setting off. Read at startup. |
| `graphics.mod_shaders` | shared | `true` | Draw the glows and screen effects that mods make with their own [shaders](../modding/Shaders.md). `false` draws their models with the game's shading and no screen effect. A heavy shader can stall the graphics card; turn this off if one does. Read at startup. |
| `graphics.anisotropy` | shared | `16` | Anisotropic filtering of scene textures, `1` to `16`, for sharper slanted floors and walls; `1` is off. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.mipmap_bias` | shared | `-1.0` | Mip level offset, `-2.0` to `2.0`: negative is sharper, positive softer, `0` is the card's own choice. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.texture_compression` | shared | `auto` | `auto` keeps scene textures compressed (BC7) on cards that support it, saving GPU memory with no visible change; `off` uses plain pixels. Read at startup. |
| `graphics.antialiasing` | shared | `off` | `off`, `msaa2`, `msaa4` or `msaa8`: multisample anti-aliasing of the 3D view's geometry edges. It costs GPU memory, which grows further with `graphics.render_scale` above `1.0`. Read at startup. |
| `graphics.post_aa` | shared | `off` | `off`, `fxaa` or `smaa`: post-process anti-aliasing of the 3D view. `fxaa` is cheap and slightly soft; `smaa` is sharper and heavier. With `fxaa`, keep `graphics.sharpen` low. |
| `graphics.render_scale` | shared | `1.0` | Size of the 3D view relative to the window, `0.25` to `2.0`: below `1.0` is cheaper and softer, above `1.0` supersamples for smoother edges but uses much more GPU memory. The interface stays sharp. |
| `graphics.upscale_filter` | shared | `"linear"` | `"linear"`, `"nearest"` or `"bicubic"`: how a 3D view drawn below `1.0` is stretched (soft, blocky, sharper). |
| `graphics.sharpen` | shared | `0` | Sharpening of the 3D view, `0` to `100` percent; `0` is off. Use a low value with `graphics.post_aa = "fxaa"`. |

On Windows a graphics driver can crash as the game or the wallpaper starts. The first start with new `[graphics]` settings
therefore tries the driver in a separate process, and so does the start after one that ended before its first frame. When
the driver fails, what is left on `auto` varies: `dx12` and `opengl` on the same card, then the other card, then
Windows' software renderer. A warning names the choice that is used. A value you set is never replaced.

### `[color]`

Brightness and grading of the picture. Every key here changes the 3D view only; the interface is drawn afterwards at full size and keeps its colours (except `color.ui_brightness`).

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `color.brightness` | shared | `100` | Brightness of the 3D view, `0` to `200` percent; `0` is black, `100` unchanged. |
| `color.ui_brightness` | shared | `100` | Brightness of the in-game interface and the OpenOsaka menu, `0` to `200` percent; `0` is black, `100` unchanged. |
| `color.gamma` | shared | `1.0` | Gamma of the 3D view, `0.2` to `3.0`: above `1` lightens mid-tones, below `1` darkens them. |
| `color.contrast` | shared | `100` | Contrast of the 3D view, `0` to `200` percent; `0` is flat grey, `100` unchanged. |
| `color.saturation` | shared | `100` | Saturation of the 3D view, `0` to `200` percent; `0` is black and white, `100` unchanged. |

### `[frame]`

Frame pacing and caps.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `frame.present_mode` | window | `"fifo"` | `"fifo"` waits for the vertical blank (no tearing); `"fifo-relaxed"` tears only when late; `"mailbox"` is low latency; `"immediate"` may tear. |
| `frame.latency` | shared | `1` | Frames the GPU may queue ahead of the display, 1 to 3: lower is less input latency, higher is smoother. |
| `frame.max_fps` | shared | `60` | Frame cap; `0` is uncapped, and on the wallpaper the display rate. |
| `frame.battery_fps` | shared | `30` | Frame cap on battery or in power-saving mode, never above `frame.max_fps`; `0` is no cap. Modern pacing only. See [Playing](Playing.md#on-battery). |

### `[audio]`

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `audio.enabled` | shared | `true` | Sound on or off. |
| `audio.volume` | shared | `50` | Master volume in percent, 0 to 100. |
| `audio.device` | shared | `default` | The output device the sound plays through: `default` (the system's), or the name of a device, as the Sound group of the in-game menu lists them (a part of the name works). A device that is not connected is replaced by one that works. A change applies at once and stops the sounds that play. |
| `audio.mute_when_hidden` | shared | `true` | Silence the game while its window is hidden or the wallpaper is paused; missed cues are not replayed. |

### `[modern]`

These improve on the original and change only how the game is presented, not the rules. Turn them off for the original look.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `modern.smooth_transitions` | shared | `true` | Blend between animations instead of snapping: she turns, steps and moves her arms from one pose to the next. |
| `modern.smooth_lighting` | shared | `true` | Blend the room light changes. |
| `modern.smooth_camera` | shared | `true` | Glide briefly to where a drag or a zoom puts the camera; `false` moves the view at once, as the original does. The automatic camera moves the same either way. |
| `modern.secondary_physics` | shared | `true` | The modern hair and dress physics, colliding with body, floor and furniture. The hair also blows in the air of the electric fan while its blade turns, when it stands in front of the fan. |
| `modern.interpolation` | window | `true` | Draw the in-between state of two game updates at the display rate (modern pacing only). |

### `[wallpaper]`

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `wallpaper.output` | wallpaper | `all` | The outputs the wallpaper covers: `all`, one output name or several separated by commas (`DP-1,HDMI-A-1`); a comma in a name is written `\,`. A listed output that is not connected is skipped with a warning, and the others are covered. |
| `wallpaper.on_focused` | wallpaper | `"keep"` | While another window is focused: `"keep"` runs on, `"mute"` silences, `"pause"` freezes the picture, `"stop"` also frees GPU memory. The game always goes on. See [When it pauses](Wallpaper.md#when-it-pauses). |
| `wallpaper.on_maximized` | wallpaper | `"pause"` | The action while a window is maximized, one of the four above. |
| `wallpaper.on_fullscreen` | wallpaper | `"pause"` | The action while another application is full screen or a window covers the output. |
| `wallpaper.on_audio` | wallpaper | `"mute"` | The action while another application plays sound. |
| `wallpaper.per_monitor` | wallpaper | `true` | A focused, maximized or full-screen window affects only the picture of its own output; `false` affects every output. Muting is always for all of them. |
| `wallpaper.on_battery` | wallpaper | `"stop"` | The action while the computer runs on battery. |
| `wallpaper.on_power_saver` | wallpaper | `"stop"` | The action while the system's power-saving mode is on. |
| `wallpaper.idle_pause_s` | wallpaper | `300` | Seconds without input before it stops drawing and frees its GPU memory; `0` never. |

### `[controls]`

Each binding takes a keyboard key (`F1` to `F12`, `A` to `Z`, `0` to `9`, `Escape`, `Space`, `Enter`, `Tab`,
`Backspace`, `/`, `Insert`, `Delete`, `Home`, `End`, `PageUp`, `PageDown`, the arrows, `Shift`, `Ctrl`, `Alt`), a mouse
button (`mouse:left`, `mouse:right`, `mouse:middle`) or `wheel`, optionally after `ctrl+`, `alt+` and `shift+`
(`shift+mouse:left`), or `off` to switch that input off. Names are not case-sensitive. Keys are physical positions: `Q`
is the key that is `Q` on a QWERTY keyboard, whatever the layout prints on it. No two inputs may share a binding, except
the camera and the shop, which share the left button because where the cursor is decides which one a press means; the
wheel is only for `controls.zoom_key`. A binding is held with the modifiers it lists, and others may be held too
(`mouse:left` still turns the camera with Shift held); when several match one press, the one that lists the most
modifiers wins. The exit cannot be Tab, Enter, Space or an arrow key: the menu panel navigates with them, and so cannot the three keys of the menu below (`controls.back_key`, `controls.peek_key`, `controls.search_key`), which are keyboard keys only and cannot be `1`, `2` or `3` (the tab keys), nor, for the peek and search keys, `Backspace`. Those three are read only while the menu is open, so they may equal a key of the game (`Escape` goes back in the menu and saves and exits outside it) or the menu key (which then wins), but not each other. Closing the
window with its title bar, the tray menu and the exit signals are not bindings and always work.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `controls.exit_key` | window | `Escape` | Saves and exits. With the OpenOsaka menu open, a key the menu uses (by default `Escape`) goes back instead; the original panel keeps it as exit. |
| `controls.menu_key` | window | `mouse:right` | Opens the in-game menu. |
| `controls.camera_key` | shared | `mouse:left` | Held, a drag orbits the camera, and in the window's move area moves the window. What a drag does there is set in [`[drag]`](#drag). |
| `controls.camera_sensitivity` | shared | `relative` | `relative` scales camera drag to the surface size; `original` uses raw pointer motion. |
| `controls.shop_key` | shared | `mouse:left` | Buys the TV shop offer under the cursor. |
| `controls.zoom_key` | shared | `wheel` | Zooms the camera; `off`, or `ctrl+wheel` and the like. |
| `controls.zoom_invert` | shared | `false` | Reverses the wheel: it zooms the other way. |
| `controls.shift_key` | window | `Shift` | While held, the camera's shift state. |
| `controls.speed_key` | window | `F9` | Next speed preset (modern pacing only). |
| `controls.report_key` | window | `F12` | Marks a bug moment with a screenshot. |
| `controls.back_key` | window | `Escape` | Goes back in the in-game menu: closes a bubble, the sheet or the shelf, then the menu. `Backspace` goes back too. |
| `controls.peek_key` | window | `P` | Held, the in-game menu fades so that the room shows through. |
| `controls.search_key` | window | `/` | Moves the in-game menu's focus to the search field. |

### `[drag]`

What a drag with `controls.camera_key` does. The original splits the window: a circle at its centre (radius 0.35 of the smaller side) turns the camera, and everything outside it moves the window. OpenOsaka by default only turns the camera, in the whole window; `drag.window_move = true` (or `--preset original`) brings the original's split back. Turn camera rotation off and the window move takes the whole window, the cursor following it. With both off a drag does nothing; the TV shop still buys.

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `drag.camera_rotation` | shared | `true` | A drag turns the camera. On the wallpaper it switches the camera binding, since there is no window to move. |
| `drag.window_move` | window | `false` | A drag moves the window, also outside the open menu panel. The `original` preset turns it on. |

### `[debug]`

| Key | Scope | Default | Meaning |
|---|---|---|---|
| `debug.journal` | install | `true` | Record every play session so a developer can replay it. |
| `debug.journal_keep` | install | `10` | How many of the latest journals are kept (1 to 1000). |
| `debug.capture_log` | install | `false` | Write a local diagnostic log (JSON lines) in the `logs` folder of the state directory when the game starts. |
