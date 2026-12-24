# Questions and answers

## Do I need the original game?

Yes. OpenOsaka contains no original game files. You import your own copy once, and OpenOsaka plays from the imported
content ([Installing](Installing.md#import-the-original-game)). A game that is a `.zip` has to be unpacked first.

## Does OpenOsaka change my copy of the original game?

No. The importer only reads it and never modifies it. The converted content goes to the OpenOsaka content folder.

## Can I keep my old progress?

Yes. The import converts your `tsu_han.dat` save into an OpenOsaka save that plays on the next start
([Installing](Installing.md#with-the-command-line)). To bring a save from another place, use
`openosaka import --save FILE`.

## Which systems does it run on?

The releases are for Linux x86_64 and Windows x86_64. The window needs a graphics driver with Vulkan, Direct3D 12 (on
Windows) or OpenGL. Without a driver on Windows the game draws on the CPU, which works but slowly
([Installing](Installing.md#what-you-need)).

## Can it be my desktop wallpaper?

Yes, on Linux (Wayland with layer-shell, or X11) and on Windows. GNOME on Wayland is not supported yet: the wallpaper
stops with an error there. [Supported desktops](Wallpaper.md#supported-desktops) lists the others. To turn it on, run
`openosaka config set app.mode wallpaper` and start `openosaka` ([Wallpaper](Wallpaper.md)).

## Will the wallpaper slow my computer down?

It stops drawing when you are idle for 300 seconds, when you are on battery or in a power-saving mode, and when a window
is maximized, full screen or covering it, and it draws again as soon as that ends. It also goes silent while another
application plays sound. These are the defaults; each condition can be changed
([Wallpaper](Wallpaper.md#when-it-pauses)). `graphics.render_scale` draws a smaller picture on a weak GPU.

## How do I play the game exactly as the original did?

Start with the `original` preset: `openosaka --preset original play`. It uses the original's pacing, look and tables and
turns off hidden content, autobuy and the `modern.*` options ([Settings](Settings.md#presets)).

## How do I make it faster or slower?

Press `F9` in the window, or pick a speed in the tray menu. The speeds are the ones in `game.speed_presets` (0.5, 1, 5,
10 and 20 by default), and `game.speed` sets one directly ([Playing](Playing.md#speed-and-pacing)).

## How do I choose the sound device?

Open the menu, go to Settings, Sound, and pick the **Output device**. The change applies at once and cuts the sounds that
are playing. The choice is `audio.device` in the settings file: `default` for the system's own, or the name of a device,
or a part of it (`usb`). A device that is not connected is replaced by one that works, and a line on stderr says so.

## Where are my saves, and how do I back one up?

Each save is a folder in the saves directory, and `openosaka save list` shows them. `openosaka save export NAME FILE`
writes a save to a file, and `openosaka save copy FROM TO` keeps a copy under another name
([Saves](Saves.md)).

## Something is wrong. What do I do first?

Run `openosaka doctor`. It prints one line for each check and the command that fixes each failure
([Troubleshooting](Troubleshooting.md)).

## How do I report a bug?

Press `F12` in the window when it happens, then run `openosaka report` and attach the zip to an issue on
[GitHub](https://github.com/ptkmtavares/openosaka/issues). The zip holds your settings, file paths and save progress, so
read it first if that matters to you ([Troubleshooting](Troubleshooting.md#reporting-a-bug)).

## Can I change how Osaka and the room look?

Yes, with a [mod](../modding/Overview.md). Change a texture, sound or model, add a room decoration, or give Osaka an
action, animation or expression of her own. A mod can also add items, clothes and shop cards.

## Is OpenOsaka free? Is it official?

It is free software under the GNU General Public License, version 3 or later. It is an unofficial fan project and is not
affiliated with the original authors. The license does not cover the original game, its content or its characters.
