# Textures and UI

Read [`Textures-and-UI.md`](../../../docs/modding/Textures-and-UI.md) and [`Mod-Layout.md`](../../../docs/modding/Mod-Layout.md). Separate model and catalog textures under `textures/` from UI resources under `ui/`.

- Replace an existing resource by logical name. For a new image, specify its consumer: a material, face slot, shop card, clothing sprite or ending material. Follow the topic for that consumer's exact naming rules.
- Check the required color or mask encoding, alpha, cursor behavior and dimensions for the specific asset. Keep `ui/clip_<n>` masks distinct from ordinary color images. Check mipmaps and compression in the converted asset when quality at another zoom or device matters.

Inspect the resource at its real display size and context: cursor, splash, window silhouette, character, TV shop or credits. A packaged image appearing in `mod list` is not proof that the game uses it.
