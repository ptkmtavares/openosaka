# Shaders

Read [`Shaders.md`](../../../docs/modding/Shaders.md): the `Effect` input, the two places a shader acts and their helpers. A `screen_effect` rule and `a.screen` are in [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md).

- Reach for a shader only when a texture, a light, `fadeColor` or a clip cannot do the look. It runs per pixel every frame: no loops over more than a few samples.
- Put a material effect on a base or earlier mod's model with `effect` in a [material patch](../../../docs/modding/Material-Patches.md); a model the mod ships names it in `extras.openosaka`. A patch that names a material a later mod's mesh patch replaces goes before that mod in the load order, and the replacement's materials need a patch of their own after it. A screen effect needs a rule and a script that calls `a.screen`; make it rest on `in.fade` so that it enters and leaves smoothly.
- A spot of the mod's `places.toml` is `place_<name>`, a `vec3<f32>`; `in.position` is in the same room units.
- For stylised shading, build from `surface`, `bright`, `dim`, `normal`, `light` and `shadow` instead of correcting `color`, which is already lit. `shadow` is also low where the surface turns from the light: read cast shadows from it only where `dot(normal, light)` is well above 0.
- An `outline` draws the material twice, and its width is in room units (Osaka is about 150 tall). Leave it out of a shader for blobs, glows and flat cards.
- `maps` are sampled at full size while `graphics.mipmaps` is off: paint them without detail finer than the pixels they cover.
- Animate with `in.time`, not with a random source: the same seed and inputs must give the same picture.
- Verify with `openosaka debug preview`: it prints the compiler's warning for a shader the card refuses, and the picture shows the game's own shading then. An actor's shader needs every outfit, accessory and hour, with `graphics.room_shadows` on and off. Look at the picture with `graphics.mod_shaders=false` too, and check `screen_effect` in `world_state` while and after the script runs.
