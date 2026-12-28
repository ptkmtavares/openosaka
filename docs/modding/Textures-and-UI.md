# Textures and UI images

A mod changes how things look: the picture on a model, the startup screen or a mouse cursor. For example, a file
`textures/WHITETEX.png` in your mod replaces the texture `WHITETEX`.

Images go in `textures/` (textures of models) or `ui/` (the splash screen, cursors and masks). Both accept PNG and
KTX2. PNG is the common image format you can export from any image editor. KTX2 is the format the game reads;
`mod build` converts a PNG into it, so start with a PNG.

```text
my-mod/
  textures/WHITETEX.png        replaces textures/WHITETEX
  ui/cursor_move.png           replaces ui/cursor_move
  ui/clip_640.png              replaces the 640 x 640 mask ui/clip_640
```

The file name (without the extension) is the resource name; see [Mod-Layout](Mod-Layout.md) for how to find the names of
the images the game uses.

`ui/splash` is the original game's startup bitmap: a mod that replaces it changes what
[`window.splash = "original"`](../play/Settings.md#window) shows. To use your own startup image without a mod, point
`window.splash` at a PNG file.

## What `mod build` checks

- The extension must match the content. A `.png` that is not a PNG, or a `.ktx2` that is not a valid KTX2, is
  refused.
- Each side must be between 1 and 8192 pixels. Many GPUs cannot go past 8192, and a failure after the world is
  assembled cannot fall back. The limit applies to a KTX2 you provide as well.
- At most 512 MiB decoded (the pixels of the whole mip chain). The size is computed from the header before
  anything is decoded.
- PNG pixels are read as 8-bit RGBA. Colour profiles, gamma chunks and 16-bit depth are dropped, and only the first
  frame of an animated PNG is read.
- A KTX2 file you provide is validated with the game's own loader and copied unchanged.

## How a PNG is converted

| Location | Converted to |
|---|---|
| `textures/` and every pixel opaque | UASTC (a compressed texture format) with a full chain of mipmaps. If UASTC would fall below 40 dB PSNR (very noisy images) the image is stored lossless instead. |
| `textures/` and any pixel with alpha below 255 | UASTC with alpha and a full chain of mipmaps. The image is stored lossless instead if a side is not a multiple of 4, or if its visible pixels would fall below 36 dB PSNR (thin lettering, noise). |
| `ui/<name>` | Lossless RGBA8, one level, no mipmaps (the pixels are used exactly as drawn). |
| `ui/clip_<n>` | One-channel mask, lossless, one level. The value is the luminance of the image. |

## Masks: `ui/clip_<n>`

The names `clip_640`, `clip_800` and `clip_1200` in the base content are single-channel masks, one per canvas size.
A mask named `clip_<n>` must be exactly `<n>` x `<n>` pixels. Any other `ui/` name is an ordinary RGBA image.

Provide a PNG: its luminance (0.299 R + 0.587 G + 0.114 B) becomes the mask value of each pixel. A KTX2 for a mask must
be an `R8_UNORM` image of the right size.

## Mipmaps and the `graphics.mipmaps` setting

A mipmap chain is a set of smaller copies of a texture. The graphics card uses a smaller copy when the texture is drawn
small on screen.

Mods always carry their mipmaps for `textures/`. Whether the game uses them is the setting `graphics.mipmaps`
(`openosaka config explain graphics.mipmaps`):

- `false` (the default): the game samples only the base level of every texture, as the original does.
- `true`: the game samples the mip chains of scene textures (models) with trilinear and anisotropic filtering, which
  removes shimmer when a texture is minified (`graphics.anisotropy` and `graphics.mipmap_bias` tune how sharp the result
  is). UI images, cursors, the splash screen, overlays and masks always stay at level 0.

The setting only takes effect at startup. Change it with `openosaka config set graphics.mipmaps true`, or for one run
with `--set graphics.mipmaps=true`. It is a visual option and does not change gameplay.

## Compression on the graphics card

The setting `graphics.texture_compression` (`auto` by default, `openosaka config explain graphics.texture_compression`) lets
the game keep textures compressed on the graphics card. `off` uploads plain pixels everywhere. The setting only takes
effect at startup.

A texture is uploaded as BC7 (a compressed format that takes a quarter of the memory and looks the same) only when all of
these hold:

- It is stored as UASTC.
- Its width and height are both multiples of 4.
- The graphics card supports BC7, and the renderer is not a software one.

Any other texture is uploaded as plain pixels. That includes a texture stored lossless and one with another size. Give
your textures sides that are multiples of 4 to get the saving.

To keep a texture exact, whatever its content, provide it as a KTX2 file in `R8G8B8A8_UNORM`: `mod build` copies it
unchanged.

## Item pictures in the menu: `ui/sticker_<key>`

The OpenOsaka menu prints a sticker for every item a save owns, on the sticker row of a save and on the item shelf.
OpenOsaka ships a picture for each item of the game. An item that a mod adds has none, so the menu draws a paper disc
with the icon of its class (clothes, accessory or room). A mod gives an item a picture with the UI image
`ui/sticker_<key>`, where `<key>` is the item's key in the game's catalogue (`clothCheerLeader`, `senpuki`). It takes the
place of the shipped one, also when `interface.item_stickers` is off:

```text
my-items/
  ui/sticker_clothCheerLeader.png
  ui/sticker_senpuki.png
```

- Use a square PNG with alpha, 128 pixels a side: the menu shows it at 40 to 58 points and a 2x display needs about
  twice that. The picture fills a square cell, so draw the white die-cut edge of the sticker inside the image. The
  menu adds a hard shadow under it and tilts it when the pointer is over it.
- `mod build` stores it lossless, as any `ui/` image. The picture is read when the menu first needs it and released when
  the menu closes.
- `ui/sticker_ending` is the picture of Osaka's new television, which the menu sticks on the Completion card of a save
  whose game was finished.
- An item without a picture keeps its class sticker, and so does an item the save keeps for a mod that is not applied.
  A mod that is turned off, stale or left out gives no pictures. The key is the item's, so a mod can give a picture to
  an item it adds as well as to one of the game.
- The base game and the other windows read nothing of this: it only changes the menu.

## Using a new texture on a material

A material is the part of a model that says which colour and texture a surface uses. A texture that the base content does
not have is added as a new resource. Point a material at it with a material patch:

```toml
[[material]]
name = "maruKage_m0"
texture = "textures/MYTEX"
```

with `textures/MYTEX.png` in the same mod. See [Material-Patches](Material-Patches.md).

## Limits and safety

A corrupt PNG is handled by a third-party decoder. If `mod build` ends abruptly while it converts images, suspect the
last PNG it was reading. This can only affect the `mod build` or `mod add` command, never the game: see
[Limits-and-Safety](Limits-and-Safety.md).
