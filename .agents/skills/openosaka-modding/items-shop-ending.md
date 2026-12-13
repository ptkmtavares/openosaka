# Items, shop and ending

Read [Items, clothes, the shop and the ending](../../../docs/modding/Rules.md#items-clothes-the-shop-and-the-ending), [Models, cards and images](../../../docs/modding/Rules.md#models-cards-and-images) and [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md).

- Start with the `item` class and key. Add the matching `accessory` or `garment` entry for a wearable. Keep required items and classes. For a room item, add an `item_model` if it should appear in the room and shop. Use [Decorations](decorations.md) if it should always be visual and have no ownership.
- Use `shop_card` and `clothing_sprite` for shop images, and `item_handle` for a posed model on offer. Use the model, scene element, clip and image names from the relevant catalog. Check [Models and patches](models-patches.md) for garment binding and [Textures and UI](textures-ui.md) for images.
- Edit the `shop` and `ending` prototypes for timing. Follow `end_texture` and `end_material` to bind credits images; use [Audio](audio.md) for ending music. Check what references an item before removing it or changing its name.

Prove the relevant offer, purchase or expiry path, then inspect the worn or displayed asset. Use a scratch save to verify enable/disable and reload for ownership changes. For the ending, drive the scene through the affected phase and inspect the credits or music, not only the trigger.
