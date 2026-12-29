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
    // The rest is for a material. A screen effect: zero, but `surface`, the picture at `uv`, and `shadow` and `bright`, 1.
    // The direction the surface faces, smooth over its triangles and on the side that is seen; unit, in the room.
    normal: vec3<f32>,
    // Towards the camera; unit.
    view: vec3<f32>,
    // Towards the room's light; unit.
    light: vec3<f32>,
    // The share of the room's light the shadows let through, 0..1. An outline, and a room without shadows: 1.
    shadow: f32,
    // The colour of the surface itself, without light, and the alpha of `color`.
    surface: vec4<f32>,
    // The light on a surface that faces the room's light, the room's ambient light included.
    bright: vec3<f32>,
    // The light on a surface turned from it: the ambient light alone.
    dim: vec3<f32>,
    // The light of the lights of mods.
    lamps: vec3<f32>,
}
