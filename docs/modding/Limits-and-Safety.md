# Limits and safety

A mod must stay within size limits, and `mod add` and `mod build` run checks that refuse a mod for its size or its zip.

`mod add` and `mod build` treat a mod as untrusted input. They check a mod's names, sizes and formats before they use a
single byte of it, and the game only ever reads the converted result.

## Size and count limits

| What | Limit |
|---|---|
| One file in the mod (as stored, and when extracted from a zip) | 256 MiB |
| The whole mod (sum of the file sizes) | 1 GiB |
| Files and folders in one mod | 20 000 |
| `mod.toml` | 64 KiB |
| Image side (PNG or KTX2) | 8192 pixels |
| Image decoded (all mip levels) | 512 MiB |
| Sound length | 10 minutes |
| Sound sample rate / channels | 1 to 192 000 Hz / 1 or 2 |
| Model file (GLB or glTF) | 256 MiB |
| Vertices in one model / indices in one model | 2 Mi (2 097 152) / 8 Mi (8 388 608) |
| Vertices in one primitive | 65 535 |
| Indices in one primitive | 4 Mi (4 194 304) |
| Joints in the palette of one material | 28 |
| Light nodes in one model / lights acting at once | 64 / 8 ([Lights](Rules.md#lights)) |
| Nodes, meshes, primitives, materials, images, buffers in one model | 100 000, 10 000, 100 000, 10 000, 1 024, 64 |
| `extras.openosaka` written as a String (what Blender exports) | 1 MiB of JSON |
| Animation segments per component | 16 384 |
| One shapes file / nodes / shapes / materials / vertices in it | 128 KiB / 128 / 512 / 16 / 200 000 ([Shapes](Shapes-and-Particles.md#limits)) |
| One particles file / particles that share nodes / particles with a node each | 16 KiB / 2000 / 128 |
| Rule files in one mod / one rule file | 32 / 256 KiB |
| Shaders in one mod / one shader file | 16 / 64 KiB |
| In one shader: bracket depth / operators in a statement / `else` / module-scope declarations | 32 / 256 / 64 / 256 ([The file](Shaders.md#the-file)) |

The limits on images are in [Textures-and-UI](Textures-and-UI.md), on sounds in [Sounds](Sounds.md), on models in
[Models](Models.md), on animations in [Animations](Animations.md) and on physics (capsules, volumes, profiles, cloth
vertices) in [Secondary-Physics](Secondary-Physics.md).

## Folders and zips are validated without extracting

A folder or a `.zip` must be a regular, plain tree. The checks run on the file list before anything is read:

- Names must be UTF-8 and must not contain control characters, `\`, or `:` (a Windows drive path). No absolute paths,
  no `.` or `..` components, no empty components. A zip entry named `../x` is refused by name.
- No symbolic links and no special files, in a folder or in a zip.
- A zip is read from its central directory and never extracted to disk by the check. Its entries must be stored
  or deflated; encrypted entries are refused; duplicate names are refused, and names that differ only by letter case
  count as duplicates.
- The decompression ratio is at most 200:1 per entry (uncompressed size against compressed size), to stop zip bombs.
  The declared size is also checked against the bytes actually read.
- A `.zip` must have `mod.toml` at its root. Only a lowercase `.zip` extension is an archive.

`mod add` copies the source into the mods directory, validates the copy again, and builds from the copy, so a source that
changes while it is being installed is caught (`mod changed during installation`). Nothing is left behind when a mod is
refused.

## Shaders

A [shader](Shaders.md) is the one part of a mod that runs on the graphics card, on every frame it shows. `mod build`
checks its text (size, no bindings or entry points of its own, a `fn effect`), not what it does: whether it compiles is
only known on the card, and a shader the card refuses is left out with a warning.

The card does not limit how long a shader runs. A shader with a long or endless loop can slow the game to a crawl, and
the operating system may reset the graphics driver, which can end the game or other programs that draw with it. Install
shaders only from mod authors you trust. `graphics.mod_shaders = false` runs none of them.

## The game reads only converted files

The game never opens a mod's source for its content. It reads `.built/<id>/`, and only after checking that the source
still hashes to what `build.toml` recorded. A mod whose source changed, or that has no converted layer, is left out
with a message ([Installing-Mods](Installing-Mods.md)). A mod that passes `mod build` but cannot be assembled into a world
triggers one retry with the base content only.

Treat `.built/` as the game's own data: do not edit it by hand. Edit the source in the mods directory and run
`mod build`.

## What `mod build` does not prove

- That hair and cloth behave well. `mod build` checks names, indices and limits. It does not check whether a hair or
  cloth mesh moves nicely. A model can pass every check and still look wrong (see [Troubleshooting](Troubleshooting.md)
  and [Secondary-Physics](Secondary-Physics.md)).
- Garments of earlier mods when a later mod replaces `OSAKA`. Only the garments in the same mod are checked against
  the new skeleton. The retry with base content protects the game, but the mod that breaks a garment stays installed.
- That a rule function works while the game runs. `mod build` loads the rules and checks their declarations; a function
  that fails only when it is called (a fact it misreads, a gate another rule removed) makes the game start again without
  the mod whose rule file the error names. See [Rules](Rules.md).
- That a shader compiles or runs fast enough on a card. See [Shaders](#shaders).
- That a skinned garment or an actor animation exported from Blender comes out right. Neither has been tried from a real
  Blender export; a static rigid model has ([Blender-Guide](Blender-Guide.md)).
- That a corrupt PNG cannot crash the converter. The PNG reader is a third-party library, and there is no proof that a
  corrupt PNG can never make it panic. If it does, the `mod build` or `mod add` process stops with a panic message. It
  can never take the game down, because the game does not decode PNG files of mods: it reads only the already-converted
  result. If `mod build` stops with a panic, suspect the last PNG. The WAV reader is written for this project, checks
  every offset and size, and was tested with hostile inputs, but that is not a proof either.
- Windows. The converter's tier-1 tests run on Windows in CI; the end-to-end example mods have not been verified there.

## Reporting a problem

`openosaka doctor` checks the installation, including the mods, and prints a fix for each problem it finds.
