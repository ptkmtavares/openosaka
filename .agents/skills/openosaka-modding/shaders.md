# Shaders

Read [`Shaders.md`](../../../docs/modding/Shaders.md): the `Effect` input, the two places a shader acts and their helpers. A `screen_effect` rule and `a.screen` are in [`Rules-Reference.md`](../../../docs/modding/Rules-Reference.md).

- Reach for a shader only when a texture, a light, `fadeColor` or a clip cannot do the look. It runs per pixel every frame: no loops over more than a few samples.
- A material effect needs a model the mod provides, so a base material needs the model replaced or copied into the mod. A screen effect needs a rule and a script that calls `a.screen`; make it rest on `in.fade` so that it enters and leaves smoothly.
- A spot of the mod's `places.toml` is `place_<name>`, a `vec3<f32>`; `in.position` is in the same room units.
- Animate with `in.time`, not with a random source: the same seed and inputs must give the same picture.
- Verify with `openosaka debug preview`: it prints the compiler's warning for a shader the card refuses, and the picture shows the game's own shading then. Look at the picture with `graphics.mod_shaders=false` too, and check `screen_effect` in `world_state` while and after the script runs.
