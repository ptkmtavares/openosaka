# Room decorations

Read [Room decorations](../../../docs/modding/Mod-Layout.md#room-decorations) and [`Animations.md`](../../../docs/modding/Animations.md). Use the decoration template for a known-good source layout.

- Snow, petals, dust and sparks are one file, `decor/<slug>.particles.toml`, and a burst or smoke column for a clip is `models/<NAME>.particles.toml` with a `prop` and the clip's `effects` entry ([Shapes and particles](../../../docs/modding/Shapes-and-Particles.md)). Capture across the loop seam and both clips of a split burst.
- Put the TOML declaration in `decor/` and bind it to its paired private rigid model. Choose a room position (or a place of `places.toml`, `position = "<name>"`) in the
  game's coordinate system ([axes and furniture positions](../../../docs/modding/Room-and-Rig.md)). Add private clips, an ordered weighted list and a cycle duration only for an animated decoration.
- To show it only at times (night, an owned item, a chance per hour), add a `decor_visibility` rule named `<mod>:<slug>` with a `when` over the facts. It draws nothing from the game: `f.draw` is fixed for the hour. Capture both states: `world_start` at an hour where it holds and one where it does not.
- Keep the model and clips in the owner's namespace. Animation channels target the paired model's named transforms. A decoration is visual only; use [Items, shop and ending](items-shop-ending.md) for a purchasable object and [Secondary physics](physics.md) for the supported collider surface.
- For a cycle sound, verify the selector and ownership limits in [Audio](audio.md).
- Park the particles of an effect between showings by scaling their node to almost nothing (a mesh within 0.025 world units of its node is not drawn). Each part left visible costs a draw per frame, so merge parts that move together and check `openosaka debug bench --render` with the decoration in the room.

Capture placement and visibility in the room. For animation, verify each intended variant at a cycle boundary, its timing, and the static path if the pack contains static props too.
