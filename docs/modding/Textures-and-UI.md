# Textures and UI images

Images go in `textures/` (textures of models) or `ui/` (the splash screen, cursors and masks). Both accept PNG and
KTX2; `mod build` converts a PNG into the KTX2 format the game reads.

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
| `textures/` and every pixel opaque | UASTC with a full chain of mipmaps. If UASTC would fall below 40 dB PSNR (very noisy images) the image is stored lossless instead. |
| `textures/` and any pixel with alpha below 255 | Lossless RGBA8 with a full chain of mipmaps. |
| `ui/<name>` | Lossless RGBA8, one level, no mipmaps (the pixels are used exactly as drawn). |
| `ui/clip_<n>` | One-channel mask, lossless, one level. The value is the luminance of the image. |

## Masks: `ui/clip_<n>`

The names `clip_640`, `clip_800` and `clip_1200` in the base content are single-channel masks, one per canvas size.
A mask named `clip_<n>` must be exactly `<n>` x `<n>` pixels. Any other `ui/` name is an ordinary RGBA image.

Provide a PNG: its luminance (0.299 R + 0.587 G + 0.114 B) becomes the mask value of each pixel. A KTX2 for a mask must
be an `R8_UNORM` image of the right size.

## Mipmaps and the `graphics.mipmaps` setting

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
the game keep textures compressed on the graphics card. Only a UASTC texture whose width and height are both multiples
of 4 qualifies: it is uploaded as BC7 (a quarter of the memory, and visually the same), on a card that supports BC7 and
never on a software renderer. A texture stored lossless (any pixel with alpha, or a very noisy image) or with another
size is uploaded as plain pixels, so give your textures sides that are multiples of 4 to get the saving. `off` uploads
plain pixels everywhere. The setting only takes effect at startup.

## Using a new texture on a material

A texture that the base content does not have is added as a new resource. Point a material at it with a material patch:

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
