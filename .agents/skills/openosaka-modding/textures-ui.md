# Textures and UI

Read [`Textures-and-UI.md`](../../../docs/modding/Textures-and-UI.md) and [`Mod-Layout.md`](../../../docs/modding/Mod-Layout.md). Separate model and catalog textures under `textures/` from UI resources under `ui/`.

- Open the original before drawing over it: `openosaka mod export textures/<name> <file.png>` (or `ui/<name>`) writes what the game shows, with its size, alpha and layout. Keep exports out of the package: they derive from the original game. A face texture is mirrored on her ([layout](../../../docs/modding/Room-and-Rig.md#the-face-texture)).
- Replace an existing resource by logical name. For a new image, specify its consumer: a material, face slot, shop card, clothing sprite or ending material. Follow the topic for that consumer's exact naming rules.
- Check the required color or mask encoding, alpha, cursor behavior and dimensions for the specific asset. Keep `ui/clip_<n>` masks distinct from ordinary color images. Check mipmaps and compression in the converted asset when quality at another zoom or device matters. A model texture is compressed, with alpha or without, when it looks the same; the guide's conversion table has the limits. Give it sides that are multiples of 4, and provide a KTX2 when every pixel must stay exact.

The OpenOsaka menu reads one new kind of UI image: `ui/sticker_<item key>`, a 128 pixel square PNG with alpha that replaces the picture OpenOsaka ships for an item of the game, or the class disc of an item a mod adds, on the shelf and the sticker rows (`Textures-and-UI.md`, "Item pictures in the menu"). The consumer is `stickers_reply` in `crates/openosaka-app/src/menu_data.rs`, through `ContentStore::load_ui_image`; the contract is `STICKER_IMAGE_PREFIX` in `openosaka-menu`'s `host.rs`. Review both when either changes. Make the picture with `scripts/item-sticker.py` (Pillow), not by hand: it draws a die-cut edge, rim and shadow from the item alone on a transparent background.

Inspect the resource at its real display size and context: cursor, splash, window silhouette, character, TV shop or credits. A packaged image appearing in `mod list` is not proof that the game uses it.
