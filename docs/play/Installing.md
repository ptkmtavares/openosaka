# Installing

OpenOsaka plays *Ayumu Kasuga's Mail Order Life* from **content imported once from your own copy of the original
game**. This repository contains no original game files, so you need that copy before you can play.

The short route: download the release archive, unpack it, start `openosaka` and follow the dialogs that ask for your
original game folder. [Check the installation](#check-the-installation) afterwards.

## What you need

- **The original game folder**, for the one-time import. The importer only reads it and never modifies it.
- **A GPU and driver with Vulkan, Direct3D 12 (Windows) or OpenGL.** OpenOsaka picks the backend by itself; see
  [Settings](Settings.md) to force one.
- **Linux:** the ALSA library at run time (`libasound2` on Debian and Ubuntu). Sound goes through
  PulseAudio or ALSA, whichever opens first, so PipeWire works through its PulseAudio layer. The release archive and the
  AppImage also need glibc 2.34 or newer (Ubuntu 22.04, Debian 12, RHEL 9 and later).
- **Windows:** nothing beyond the graphics driver. Without one (a virtual machine, or the *Microsoft Basic Display
  Adapter*) the game draws on the CPU through Windows' own software renderer, WARP: it works, but slowly. Nothing extra
  to install.

## Get the program

Download a release archive or, on Linux, [the AppImage](#the-appimage). [Build from source](#build-from-source) if
neither fits your system.

### A release archive

When available, each release on the [Releases page](https://github.com/ptkmtavares/openosaka/releases) has an archive for Linux
x86_64 and one for Windows x86_64, each with a `.sha256` file to verify the download. Unpack it anywhere. It holds
`openosaka` (the game) and `openosaka-wallpaper` (the optional [wallpaper](Wallpaper.md) program, which not every
[desktop supports](Wallpaper.md#supported-desktops)); keep them in the same folder. The Windows archive also includes `openosaka-launcher.exe` and `openosaka-wallpaper-launcher.exe` for desktop use.

To start the game on Windows 11 24H2 or later, double-click `openosaka.exe` or `openosaka-wallpaper.exe`: no console
window opens. On earlier versions, double-click `openosaka-launcher.exe` or `openosaka-wallpaper-launcher.exe` for that
instead. Keep the launchers beside the executables.

In CMD or PowerShell, use `openosaka.exe` or `openosaka-wallpaper.exe`: the shell waits for the program, accepts
interactive input, and receives its exit status and redirected streams.

On Linux the archive also includes `openosaka.desktop` and `openosaka.png`. To add the game to your desktop's
application menu, put the binaries on your graphical session's `PATH` and install the launcher and icon:

```sh
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm644 openosaka.desktop "$data_home/applications/openosaka.desktop"
install -Dm644 openosaka.png "$data_home/icons/hicolor/256x256/apps/openosaka.png"
```

### The AppImage

The AppImage is the Linux archive in one file, with the game and the wallpaper inside. Download the `.AppImage` from the
[Releases page](https://github.com/ptkmtavares/openosaka/releases), make it executable and start it:

```sh
chmod +x openosaka-*.AppImage
./openosaka-*.AppImage
```

It takes the same commands and options as `openosaka`: where this documentation says `openosaka doctor`, run
`./openosaka-*.AppImage doctor`. Settings, saves, mods and imported content go to
[the same folders](#where-things-are-stored) as with the archive, so you can change from one to the other. To run it as the
wallpaper, set `app.mode` ([Wallpaper](Wallpaper.md)).

It mounts itself with FUSE, which needs the `fusermount` or `fusermount3` program (package `fuse3` on Debian and Ubuntu).
Without it, `./openosaka-*.AppImage --appimage-extract-and-run` unpacks the files to a temporary folder at each start.

## Import the original game

Import once, with any of the three routes below. The dialogs and dropping files on the launcher need no terminal.

### With dialogs, no terminal

Start OpenOsaka (the application menu entry, a double click on `openosaka.exe` on Windows 11 24H2 or later, the
launcher on earlier Windows versions, or `openosaka setup`). With no imported
content, a bare start opens the guided setup:

1. A message asks you to choose the folder of your original game. **OK** continues and **Cancel** leaves.
2. A folder dialog opens. Choose the folder that holds `tsu_han.exe`, or the folder around it when `tsu_han.exe` is in
   one immediate subfolder; of several such subfolders the first by name is used. A game in a `.zip` must be unpacked
   first.
3. If the game holds a saved game (`tsu_han.dat`) or settings (`tsu_han.cfg`), a question asks whether to bring them
   over. **Yes** brings them and **No** starts from scratch.
4. The import starts, and a window shows how far it is. **Cancel** stops it and keeps the content you had. When it is
   done the game starts; after `openosaka setup` or a dropped game, a message says it is done instead.

The dialogs are the system's own. On Windows they use the system's common dialogs and its progress window. On Linux the
file dialogs use the XDG desktop portal (most desktops install one; some, such as plain wlroots compositors, have no
file chooser) or `zenity`, and the messages and the progress window need `zenity`.

Without `zenity` on Linux, the setup:

- shows only the folder dialog,
- says a wrong choice in the dialog's title,
- brings the save and settings over without asking,
- shows its progress only in a terminal,
- shows no message when it is done or when it fails: look at the terminal, or check with `openosaka doctor`.

A dialog that is closed and a dialog that could not appear look the same to the program; if none appears, use the
command line below.

### With the command line

Run this once, with the folder of the original game (unpack a `.zip` first):

```sh
openosaka import --game /path/to/original/game
```

A bar in the terminal shows how far the import is, and Ctrl+C stops it: the content you had stays.

The importer converts the game into open content (models, textures, sounds) under `<content>/base` and writes the
[settings file](Settings.md). It also imports your old `tsu_han.dat` save from the game into the [save](Saves.md)
that plays, so your progress carries over. To import a save from somewhere else, use `--save FILE`.

If you start the game before importing, a terminal run asks for the original game folder and imports it first. Without a
terminal, a bare `openosaka` opens the guided setup above; any other run exits with status 2 and prints the import
command instead.

### By dropping files on the program

Drop the folder of the original game, a [mod](../modding/Installing-Mods.md) (a folder or `.zip` with a
`mod.toml`) or an old `tsu_han.dat` save on `openosaka-launcher.exe` (Windows). What each path is
comes from what is in it, and when nobody is looking at a terminal the result is shown in a box (Linux: the boxes need
`zenity`).

- A game is imported through the guided setup above, which asks about its save and settings; from a terminal
  it is imported as `openosaka import --game` does.
- A mod is installed with `mod add`.
- A save is imported with `import --save`.
- A game is opened first, so a mod dropped with it finds the content.

The game does not start afterwards.

On Linux the launcher takes files too (`%F`), but it declares no file type, so it is offered only where a file manager
lists every application under "Open with". The reliable way there, and everywhere, is `openosaka PATH...` from a
terminal (options such as `--content` go before the paths).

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

`doctor` checks the build, settings, imported content, mods, save folder, graphics adapter, sound device, wallpaper
and recorded sessions. It prints the command that fixes every problem it finds, and exits with status 1 when
a check fails. Then start the game: [Playing](Playing.md).

## Build from source

Build only when neither a release archive nor the AppImage fits your system.

You need these tools:

- `rustup`: the Rust version is pinned in `rust-toolchain.toml` and installed on the first `cargo` run.
- `cmake`, which builds the bundled Opus library.
- A C++ compiler, which builds the Luau VM that runs the rules.

On Windows, install Visual Studio Build Tools with Desktop development with C++ (MSVC and the Windows SDK). On Linux,
install the development packages first:

```sh
sudo apt-get install g++ libasound2-dev pkg-config cmake
```

Then:

```sh
cargo build --release -p openosaka-app -p openosaka-wallpaper
```

The programs are `target/release/openosaka` and `target/release/openosaka-wallpaper`; on Windows, keep the corresponding
`openosaka-launcher.exe` and `openosaka-wallpaper-launcher.exe` beside the executables for older Windows versions.
Leave out `-p openosaka-wallpaper` if you never use the wallpaper.

`clang` works in place of `g++`: install it (with the libstdc++ development headers it uses) and build with
`CC=clang CXX=clang++`. If there is no `gcc` on the machine, also pass `RUSTFLAGS="-C linker=clang"` so Cargo links with
clang.
