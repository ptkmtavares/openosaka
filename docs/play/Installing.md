# Installing

OpenOsaka plays *Ayumu Kasuga's Mail Order Life* from **content imported once from your own copy of the original
game**. This repository contains no original game files, so you need that copy before you can play.

## What you need

- **The original game folder**, for the one-time import. The importer only reads it and never modifies it.
- **A GPU and driver with Vulkan, Direct3D 12 (Windows) or OpenGL.** OpenOsaka picks the backend by itself; see
  [Settings](Settings.md) to force one.
- **Linux:** the ALSA library at run time (`libasound2` on Debian and Ubuntu). Sound goes through
  PulseAudio or ALSA, whichever opens first, so PipeWire works through its PulseAudio layer.
- **Windows:** nothing beyond the graphics driver. Without one (a virtual machine, or the *Microsoft Basic Display
  Adapter*) the game draws on the CPU through Windows' own software renderer, WARP: it works, but slowly. Nothing extra
  to install.

## Get the program

### A release archive

Each release on the [Releases page](https://github.com/ptkmtavares/openosaka/releases) has an archive for Linux
x86_64 and one for Windows x86_64, each with a `.sha256` file to verify the download. Unpack it anywhere. It holds
`openosaka` (the game) and `openosaka-wallpaper` (the optional [wallpaper](Wallpaper.md) program); keep them in the same
folder.

On Linux the archive also includes `openosaka.desktop` and `openosaka.png`. To add the game to your desktop's
application menu, put the binaries on your graphical session's `PATH` and install the launcher and icon:

```sh
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 openosaka.desktop "$data_home/applications/openosaka.desktop"
install -Dm644 openosaka.png "$data_home/icons/hicolor/256x256/apps/openosaka.png"
```

On Windows the executable already includes its icon.

### Build from source

You need `rustup`: the Rust version is pinned in `rust-toolchain.toml` and installed on the first `cargo` run. You also need `cmake`, which builds the bundled Opus library. On Linux, install the development packages first:

```sh
sudo apt-get install libasound2-dev pkg-config cmake
```

Then:

```sh
cargo build --release -p openosaka-app -p openosaka-wallpaper
```

The programs are `target/release/openosaka` and `target/release/openosaka-wallpaper`. Leave out
`-p openosaka-wallpaper` if you never use the wallpaper.

## Import the original game

Run this once, with the folder of the original game:

```sh
openosaka import --game /path/to/original/game
```

The importer converts the game into open content (models, textures, sounds) under `<content>/base` and writes the
[settings file](Settings.md). It also imports your old `tsu_han.dat` save from that folder into the [save](Saves.md)
that plays, so your progress carries over. To import a save from somewhere else, use `--save FILE`.

If you start the game before importing, a terminal run asks for the original game folder and imports it first. Without a
terminal the game exits with status 2 and prints the import command instead.

## Where things are stored

| What | Linux | Windows |
|---|---|---|
| Settings file | `$XDG_CONFIG_HOME/openosaka/settings.toml`, else `~/.config/openosaka/settings.toml` | `%APPDATA%\OpenOsaka\settings.toml` |
| Imported content | `content/` next to the settings file (`paths.content`) | the same, next to the settings file |
| Mods | `mods/` next to the content folder (`paths.mods`) | the same |
| Saves | `saves/` in the user state directory (`paths.saves` changes it) | the same |
| Session journals | the user state directory | the same |

`openosaka config path` prints the settings file, `openosaka save list` your saves, and `openosaka doctor` prints the
save folder on your system.

`openosaka --help` lists the commands, and `openosaka completions bash|zsh|fish|powershell|elvish` prints a shell
completion script.

## Check the installation

```sh
openosaka doctor
```

`doctor` checks the build, the settings, the imported content, the save folder, the graphics adapter, the sound
device and the recorded sessions. It prints the command that fixes every problem it finds, and exits with status 1 when
a check fails. Then start the game: [Playing](Playing.md).
