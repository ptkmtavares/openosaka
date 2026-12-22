// What `fn effect` of a mod's shader is given. Appended after the author's text, so the compiler's line numbers are the
// author's. Documented in `docs/modding/Shaders.md`.
struct Effect {
    // A material: the texture coordinate after the game's transforms. A screen effect: 0..1 over the room picture, y down.
    uv: vec2<f32>,
    // A material: the colour the game would draw (texture and lighting), straight alpha. A screen effect: the picture
    // at `uv`.
    color: vec4<f32>,
    // A material: the position in the room. A screen effect: zero.
    position: vec3<f32>,
    // Seconds of game time: it stops while the game is paused and starts again at 0 every hour.
    time: f32,
    // A screen effect: how far it has eased in, 0..1. A material: 1.
    fade: f32,
}
