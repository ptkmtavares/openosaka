<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/banner-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/banner-light.png">
  <img alt="OpenOsaka: a native Rust reimplementation of Ayumu Kasuga's Mail Order Life" src="assets/brand/banner-light.png" width="100%">
</picture>

<br>

![Rust 1.101](https://img.shields.io/badge/Rust-1.101-B81D24?style=flat-square&logo=rust&logoColor=white&labelColor=211C1A)
![wgpu, Vulkan, Direct3D 12 and OpenGL](https://img.shields.io/badge/renderer-wgpu%20%C2%B7%20Vulkan%20%2F%20D3D12%20%2F%20OpenGL-5276C2?style=flat-square&labelColor=211C1A)
![Linux and Windows wallpaper](https://img.shields.io/badge/wallpaper-Linux%20%2B%20Windows-4E7D5B?style=flat-square&labelColor=211C1A)
![Your own copy required](https://img.shields.io/badge/original%20game-bring%20your%20own%20copy-D99B00?style=flat-square&labelColor=211C1A)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-8C6A9F?style=flat-square&labelColor=211C1A)](LICENSE)

[Documentation](https://ptkmtavares.github.io/openosaka/) · [Getting started](#getting-started) · [Wallpaper](https://ptkmtavares.github.io/openosaka/play/Wallpaper.html) · [Modding](https://ptkmtavares.github.io/openosaka/modding/Overview.html) · [Contributing](CONTRIBUTING.md)

</div>

**OpenOsaka** is a native reimplementation, written in [Rust](https://www.rust-lang.org/), of *Ayumu Kasuga's Mail Order Life* (also known as Tsu-han, Virtual Osaka or Osaka Simulator): the hirahira.net desktop game in which Osaka from *Azumanga Daioh* lives in one small room and buys whatever the TV shop offers her. It plays from content imported once from your own copy of the original game, in a window or as an animated desktop wallpaper on Linux (Wayland with layer-shell, or X11; not GNOME on Wayland yet) and Windows.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/screenshot-home-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/screenshot-home-light.png">
  <img alt="Osaka kneeling backwards on her chair at the desk, in her room at midday" src="assets/brand/screenshot-home-light.png" width="100%">
</picture>

The original game has compatibility problems on modern machines. OpenOsaka exists to bring it back, and to run it as a desktop wallpaper that uses as few resources as possible. Its `original` preset plays the game as the original did: the room, the TV shop, the ¥50,000 she starts with, and everything she decides to do on her own. On top of that come a [wgpu](https://wgpu.rs/) renderer on Vulkan, Direct3D 12 or OpenGL, physics for her hair and dress, mods, and a wallpaper mode that stops drawing and frees its GPU memory when you are idle.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/features-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/features-light.png">
  <img alt="Six additions to the original: a modern renderer, a live wallpaper, a small import, hidden content, hair and dress physics, and mods with Luau rules" src="assets/brand/features-light.png" width="100%">
</picture>

What happens when you buy her something, in one run:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/screenshot-story-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/screenshot-story-light.png">
  <img alt="The TV shop offering a kotatsu for 15,800 yen, Osaka getting in at 12:48, Osaka dozing at it at 13:08" src="assets/brand/screenshot-story-light.png" width="100%">
</picture>

Every game frame above is rendered by OpenOsaka from imported content, without retouching.

## Getting started

OpenOsaka is playable from start to finish; new versions bring fixes and polish. You need your own copy of the original game. A build needs `rustup`, `cmake` and a C++ compiler, plus the ALSA development files on Linux; [Installing](https://ptkmtavares.github.io/openosaka/play/Installing.html) lists them. Then:

```sh
cargo build --release -p openosaka-app -p openosaka-wallpaper
target/release/openosaka import --game /path/to/original/game
target/release/openosaka
```

The import converts the game, given as its folder (unpack a `.zip` first), into open content and never modifies the original files. Starting `openosaka` before importing asks for the game instead. With a release archive, unpack it and start `openosaka` (on Windows, `openosaka.exe` or `openosaka-launcher.exe`). If something does not work, `openosaka doctor` checks the installation and prints the command that fixes each problem.

## Documentation

The [documentation](https://ptkmtavares.github.io/openosaka/) covers everything past the first run:

- [What OpenOsaka adds](https://ptkmtavares.github.io/openosaka/Features.html): what it does that the original game does not.
- [Why OpenOsaka exists](https://ptkmtavares.github.io/openosaka/About.html): where the project comes from.
- [Installing](https://ptkmtavares.github.io/openosaka/play/Installing.html): requirements, building, importing, where files are stored.
- [Playing](https://ptkmtavares.github.io/openosaka/play/Playing.html): controls, the menu, the TV shop and speed.
- [Saves](https://ptkmtavares.github.io/openosaka/play/Saves.html): keeping several saves, switching, copying, backing up.
- [Settings](https://ptkmtavares.github.io/openosaka/play/Settings.html): the settings file, `openosaka config`, every setting.
- [Wallpaper](https://ptkmtavares.github.io/openosaka/play/Wallpaper.html): running it as a desktop wallpaper, which desktops support it, and when it pauses.
- [Troubleshooting](https://ptkmtavares.github.io/openosaka/play/Troubleshooting.html): common problems and how to report a bug.
- [Questions and answers](https://ptkmtavares.github.io/openosaka/play/FAQ.html): short answers to what people ask first.
- [Compatibility](https://ptkmtavares.github.io/openosaka/Compatibility.html): what keeps working when you update.
- [Modding](https://ptkmtavares.github.io/openosaka/modding/Overview.html): what a mod can change, and a first mod step by step.

## Contributing

Bug reports are welcome on the [issue tracker](https://github.com/ptkmtavares/openosaka/issues); attach the zip from `openosaka report` when you can, so the session can be replayed. To build, test or change the code, start with [CONTRIBUTING.md](CONTRIBUTING.md).

## AI assistance

OpenOsaka is developed with AI coding assistants. They help write the code, the tests and the documentation; the maintainer directs the work, decides what goes in and is responsible for every change. Whatever wrote a change, it passes the same checks (formatting, Clippy and the test suite), and behaviour taken from the original game must be backed by evidence from the original game, not by a model's account of it. [AGENTS.md](AGENTS.md) holds the rules the assistants follow. Contributions made with AI tools are welcome under the rules in [CONTRIBUTING.md](CONTRIBUTING.md#ai-assisted-contributions).

## Credits

OpenOsaka is an unofficial fan project and is not affiliated with the original authors. *Ayumu Kasuga's Mail Order Life* was created by hirahira.net; Ayumu Kasuga and *Azumanga Daioh* were created by Kiyohiko Azuma. This repository contains no original game files: you import your own copy. The screenshots are frames rendered by OpenOsaka from imported content, and the item stickers are drawings traced from renders of the game's item models.

## License

OpenOsaka is free software: you can use, study, change and share it under the [GNU General Public License](LICENSE), version 3 or (at your option) any later version. If you distribute a modified version, its source goes with it under the same license.

The license covers the project's own code and documentation. It does not cover the original game, its content or its characters, which belong to their owners, nor the images in `assets/`, which contain frames rendered from that content and drawings traced from it. Mods are data the game reads, not part of the program, so their authors choose their own terms.
