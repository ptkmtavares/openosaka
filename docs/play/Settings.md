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
| `original` | The original game's pacing and presentation: `game.pacing = "original"`, `game.speed = 1.0`, `game.autobuy = false`, `display.fit = "letterbox"`, `display.ui_scale = "original"`, `graphics.mipmaps = false`, `graphics.texture_compression = "off"`, `graphics.antialiasing = "off"`, `graphics.post_aa = "off"`, `graphics.render_scale = 1.0`, `graphics.upscale_filter = "linear"`, `graphics.sharpen = 0`, `color.brightness = 100`, `color.ui_brightness = 100`, `color.gamma = 1.0`, `color.contrast = 100`, `color.saturation = 100`, `frame.max_fps = 60`, `frame.present_mode = "immediate"`, `window.splash = "original"`, `window.startup_hud_ms = 5000` and every `modern.*` setting `false`. With original pacing the frame rate is the game speed, so the preset holds it at 60 fps on any display: the limiter does it, and waiting for the display (`fifo`) would follow its refresh rate instead (a 50 Hz display would run the game slow), at the cost of possible tearing. Paths, graphics backend, window, sound, controls and the menu choices of the original stay yours. |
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
| `app.tray` | `true` | Show a system tray icon for the game and wallpaper on Windows or a Linux desktop with StatusNotifierItem support. Set `false` to disable it on the next launch. |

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
| `window.splash` | `"openosaka"` | What the startup window shows: `"openosaka"` (the shipped splash), `"original"` (the game's own startup bitmap from your import), `"off"`, or the path of a PNG file, relative to the settings file. Your own PNG keeps its transparency and is drawn at its pixel size in logical pixels, or at half of it when the file name ends in `@2x` (`splash@2x.png`: draw it at twice the pixels for a sharp picture on a high-density screen); it is shrunk to fit 80% of the screen. Name a file like a keyword as `./original`. A file that cannot be read, is not a PNG, or holds more than 16 million pixels (4096 × 4096) prints a `warning:` line and shows `"openosaka"` instead; a PNG wider or taller than your graphics card's texture limit prints a `warning:` line and starts without a startup window. |
| `window.startup_hud_ms` | `1500` | How long the startup window stays up, counted from the start of loading; `0` shows none, whatever `window.splash` is. The original keeps it up for 5000 ms (the `original` preset). |

### `[display]`

The size and fit of the picture, for the window and the wallpaper.

| Key | Default | Meaning |
|---|---|---|
| `display.resolution` | `big` | Canvas of the original: `small` 640x480, `medium` 800x600, `big` 1280x1024. |
| `display.fit` | `expand-both` | `letterbox` adds black bars as needed. `expand-horizontal` reveals more of the 3D scene on wider surfaces; `expand-vertical` does so on taller ones. Each keeps bars on the other axis. `expand-both` fills either shape without stretching or cropping. The interface and its click region stay centred at the original aspect. Applies to the window and wallpaper. |
| `display.ui_scale` | `proportional` | `proportional` lays the 2D interface out in a logical 480-high viewport; `original` uses canvas pixels. |

### `[graphics]`

How the scene is drawn.

| Key | Default | Meaning |
|---|---|---|
| `graphics.backend` | `auto` | `auto`, `vulkan`, `dx12` or `opengl`. `auto` tries Vulkan then OpenGL; on Windows Vulkan, `dx12`, OpenGL, then Windows' software renderer (WARP, through `dx12`). `dx12` is Windows only and also takes WARP when there is no GPU driver. |
| `graphics.gpu` | `auto` | Which graphics card renders: `auto`, `high-performance`, `low-power`, or part of an adapter's name (`nvidia`, `radeon`, `intel`, `llvmpipe`; case does not matter). `auto` lets the window use the high-performance adapter and the wallpaper the low-power one; the two keywords force that choice for both. A name that matches no adapter, or an adapter that cannot show the window, prints a `warning:` and falls back to `auto`; `openosaka doctor` lists the adapters it can see. Read at startup. |
| `graphics.mipmaps` | `false` | Smoother textures at a distance; `false` is the original's sampling. The two keys below refine it and apply only when this is `true`. |
| `graphics.anisotropy` | `16` | Anisotropic filtering of the scene textures, from `1` to `16`: floors and walls seen at a slant stay sharp where plain mipmapping blurs them. `1` turns it off. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.mipmap_bias` | `-1.0` | Mip levels added to the level the graphics card picks, from `-2.0` to `2.0`. Negative reads a sharper level (less blur, a little more shimmer on fine patterns such as the wallpaper); `0` is the card's own choice; positive is softer. The default of `-1.0` gives mipmaps almost the sharpness of the original's sampling. Needs `graphics.mipmaps`. Read at startup. |
| `graphics.texture_compression` | `auto` | `auto` or `off`. `auto` keeps the textures the game stores as UASTC (about half of the texture memory) compressed as BC7 on the graphics card, a quarter of the size of the plain pixels, which cuts the GPU memory of the scene by about 40 %; it needs a card that supports BC7 and is never used by a software renderer. The picture differs from the original's by at most 7 of 255 on a colour channel, which is not visible. `off` uses the plain pixels everywhere, byte for byte what the game ships. Applies to the window and the wallpaper, read at startup. |
| `graphics.antialiasing` | `off` | `off`, `msaa2`, `msaa4` or `msaa8`. Multisample anti-aliasing of the 3D view: the game draws 2, 4 or 8 samples per pixel and blends them, which smooths the jagged edges of the geometry (the TV, window frames); it does not sharpen or add detail inside the textures. The cost is GPU memory and fill rate, about the sample count times the 3D view's own (a 4K window at `msaa8` holds roughly half a gigabyte more). It compounds with `graphics.render_scale` above `1.0`: the 3D view's targets are then larger by the scale squared (about 133 MB per full-size target at `2.0` on a 4K output), and the multisampled colour and depth targets hold that times the sample count. The 2D interface is multisampled with the 3D view when both are drawn in one pass (the default). When they are drawn separately (a `graphics.render_scale` other than `1.0`, `graphics.sharpen`, `graphics.post_aa`, a `color.*` grade or `color.ui_brightness`) the interface is drawn afterwards in a pass of its own, without multisampling. A graphics card that lacks the count uses the highest one it supports below it, and `openosaka` prints a `warning:` line (`openosaka doctor` shows the count in use). `off` is one sample and gives the original picture, pixel for pixel. Applies to the window and the wallpaper, read at startup. |
| `graphics.post_aa` | `off` | `off`, `fxaa` or `smaa`. Post-process anti-aliasing of the 3D view, applied to the finished picture; the 2D interface is never filtered, and flat areas and low-contrast texture detail stay as they are. `fxaa` (FXAA 3.11) finds the edges that have real contrast and blends them along their length, which smooths the jagged edges of the geometry (the TV, window frames): one extra pass with an early exit away from edges, no extra GPU memory, and it softens edges slightly. `smaa` (SMAA 1x, quality preset High) is sharper and more accurate on diagonals and thin lines and does not blur textures; it costs three extra full-rectangle passes and about 10 bytes of GPU memory per pixel of the rectangle (14 when the scene is resampled first), and it runs before `graphics.sharpen` and the colour grade, which therefore see the anti-aliased picture. Both help most with `graphics.antialiasing` off; combining them with MSAA or a `graphics.render_scale` other than `1.0` is allowed but redundant. `graphics.sharpen` compares each pixel with its unfiltered neighbours, so combined with `fxaa` it brings back part of the edge `fxaa` removed: use a low sharpen value with `fxaa`, or one of the two. `off` gives the original picture, pixel for pixel. The SMAA shader and its two lookup textures are a port of the reference implementation by Jorge Jimenez et al. (<https://github.com/iryoku/smaa>, MIT licence; the notice is kept in `crates/openosaka-render/src/shaders/smaa/LICENSE`). Applies to the window and the wallpaper, read at startup. |
| `graphics.render_scale` | `1.0` | How large the 3D view is drawn compared with the size it is shown at (0.25 to 2.0). Below `1.0` it is drawn smaller and stretched over the window or output with `graphics.upscale_filter` (linear by default): less GPU or processor work and a softer picture. Above `1.0` it is drawn larger and averaged down to the window or output with an area filter (supersampling): smoother edges and less shimmer on fine textures, at a GPU cost of about the scale squared (`2.0` is four times the pixels) and the same factor of GPU memory (about 133 MB per full-size target at `2.0` on a 4K output; with `graphics.antialiasing` the multisampled colour and depth targets hold that times the sample count); `graphics.upscale_filter` has no effect there. The 2D interface (the TV shop, the credits, the menu) is always drawn at the window's size and stays sharp. A scale the GPU's largest texture cannot hold is lowered to the largest that fits, with a `warning:` line. Clicks are unchanged. Applies to the window and the wallpaper, read at startup. `1.0` is the original picture, pixel for pixel. |
| `graphics.upscale_filter` | `"linear"` | `"linear"`, `"nearest"` or `"bicubic"`: how the 3D view is stretched up when it is drawn smaller than it is shown (`graphics.render_scale` below `1.0`, or a wallpaper scene shared between outputs of different sizes). `linear` blends the four nearest pixels (soft, the original look of a stretched picture); `nearest` repeats pixels into crisp blocks; `bicubic` (Catmull-Rom) is sharper than `linear`, with slight ringing at hard edges. At full size nothing is stretched, and a view drawn larger than it is shown (`graphics.render_scale` above `1.0`, or the larger scene of another output) is always averaged down with an area filter: the key has no effect there. Applies to the window and the wallpaper, read at startup. |
| `graphics.sharpen` | `0` | Sharpening of the 3D view, from `0` to `100` percent: a contrast-adaptive filter in the final pass that brings back detail lost to a reduced `graphics.render_scale` or a soft upscale; it works at any scale, including `1.0`. It compares each pixel with its unfiltered neighbours, so combined with `graphics.post_aa = "fxaa"` it brings back part of the edge FXAA removed: use a low sharpen value with FXAA, or one of the two (`smaa` is applied first, so sharpening sees the anti-aliased picture). The 2D interface is never sharpened. `0` is off and gives the original picture, pixel for pixel. Applies to the window and the wallpaper, read at startup. |

### `[color]`

Brightness and grading of the picture. Every key here changes the 3D view only; the interface is drawn afterwards at full size and keeps its colours (except `color.ui_brightness`).

| Key | Default | Meaning |
|---|---|---|
| `color.brightness` | `100` | Brightness of the 3D view, from `0` to `200` percent. `0` makes the view black; `100` leaves it unchanged. The interface and monitor brightness are unaffected. Applies to the window and wallpaper, read at startup. |
| `color.ui_brightness` | `100` | Brightness of the in-game interface (menu, shop and credits indicator), from `0` to `200` percent. `0` makes its colours black without changing transparency or clicks; `100` leaves it unchanged. The loading screen is unaffected. Applies to the window and wallpaper, read at startup. |
| `color.gamma` | `1.0` | Gamma of the 3D view, from `0.2` to `3.0`: the colours are raised to `1 / gamma`, so a value above `1` lightens the mid-tones and one below `1` darkens them, while black and white stay. `1.0` leaves the view unchanged. The interface is unaffected. Applies to the window and wallpaper, read at startup. |
| `color.contrast` | `100` | Contrast of the 3D view, from `0` to `200` percent: the colours move away from (above `100`) or toward (below `100`) mid grey, then are clamped. `0` is a flat grey view; `100` leaves it unchanged. The interface is unaffected. Applies to the window and wallpaper, read at startup. |
| `color.saturation` | `100` | Colour saturation of the 3D view, from `0` to `200` percent: the colours move away from (above `100`) or toward (below `100`) their grey, then are clamped. `0` is black and white; `100` leaves it unchanged. The interface is unaffected. Applies to the window and wallpaper, read at startup. |

### `[frame]`

Frame pacing and caps.

| Key | Default | Meaning |
|---|---|---|
| `frame.present_mode` | `"fifo"` | How a finished frame reaches the display: `"fifo"` waits for the vertical blank (no tearing); `"fifo-relaxed"` is `fifo` but tears instead of waiting when a frame is late; `"mailbox"` never tears and the newest frame replaces the queued one (low latency); `"immediate"` never waits and may tear. A mode the surface does not support falls back: `immediate` to `mailbox` to `fifo`, `mailbox` to `fifo`, `fifo-relaxed` to `fifo`; `fifo` always works. The wallpaper always presents in `fifo`, driven by the compositor. |
| `frame.latency` | `1` | Frames the GPU may queue ahead of the display, 1 to 3: lower is lower input latency, higher is smoother when frames take unequal time. Window and wallpaper. |
| `frame.max_fps` | `60` | Frame cap; `0` is uncapped. |
| `frame.battery_fps` | `30` | Frame cap while the computer runs on battery or in the system's power-saving mode, never above `frame.max_fps`; `0` is no cap. Modern pacing only. The wallpaper applies it when its pause for that condition is turned off. See [Playing](Playing.md#on-battery). |

### `[audio]`

| Key | Default | Meaning |
|---|---|---|
| `audio.enabled` | `true` | Sound on or off. |
| `audio.volume` | `100` | Master volume in percent, 0 to 100. |
| `audio.mute_when_hidden` | `true` | Silence the game while its window is hidden (minimized, covered, on another workspace) or the wallpaper is paused. Cues that come due meanwhile are not replayed. Ending music keeps advancing silently and resumes from its current position. On Wayland, occasional redraws of a hidden window do not restore audio; it returns when normal redraws resume. `false` keeps audio playing while the window is hidden and the game continues waking for each update. |

### `[modern]`

These improve on the original and change only how the game is presented, not the rules. Turn them off for the original look.

| Key | Default | Meaning |
|---|---|---|
| `modern.smooth_transitions` | `true` | Blend between animations instead of snapping. |
| `modern.smooth_lighting` | `true` | Blend the room light changes. |
| `modern.secondary_physics` | `true` | The modern hair and dress: weight, air drag and inertia over simplified body, floor, bed, kotatsu, desk and chair volumes. |
| `modern.interpolation` | `true` | Draw the in-between state of two game updates at the display rate (window only, modern pacing only). |

### `[wallpaper]`

| Key | Default | Meaning |
|---|---|---|
| `wallpaper.output` | `all` | The output the wallpaper covers: `all` or an output name. |
| `wallpaper.fps` | `60` | Frame cap; `0` follows the display rate. |
| `wallpaper.idle_pause_s` | `300` | Seconds without input before it stops drawing and frees its GPU memory (a software renderer keeps it); `0` never. |
| `wallpaper.pause_on_battery` | `true` | Stop drawing and free the GPU memory while the computer runs on battery. Linux reads `/sys/class/power_supply`, Windows the power source. |
| `wallpaper.pause_on_power_saver` | `true` | Stop drawing and free the GPU memory while the system's power-saving mode is on: the ACPI platform profile `low-power` on Linux, battery saver or energy saver on Windows. |
| `wallpaper.pause_on_fullscreen` | `true` | Stop drawing while another application runs full screen (Windows) or a window covers the output (Wayland, seen as frame requests the compositor stops answering; X11, seen as the output being fully obscured). |
| `wallpaper.share_scene` | `false` | Outputs of the same shape and different sizes (at most twice apart), such as two 16:9 screens, draw one scene at the largest size and the smaller outputs show it averaged down with an area filter, instead of drawing one each. It saves a whole scene per frame and softens the smaller output a little. An output that supersamples (`graphics.render_scale` above `1.0`) shares only a scene of exactly its own size. Read at startup. See [Wallpaper](Wallpaper.md#several-outputs). |

### `[controls]`

| Key | Default | Meaning |
|---|---|---|
| `controls.speed_key` | `F9` | Next speed preset. `F1` to `F12`, `A` to `Z`, `0` to `9`, or `off`. |
| `controls.report_key` | `F12` | Mark a bug moment with a screenshot. Same values. |

### `[debug]`

| Key | Default | Meaning |
|---|---|---|
| `debug.journal` | `true` | Record every play session so a developer can replay it. |
| `debug.journal_keep` | `10` | How many of the latest journals are kept (1 to 1000). |
