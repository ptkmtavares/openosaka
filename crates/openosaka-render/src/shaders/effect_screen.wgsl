// A screen effect of a mod: `fn effect` run over every pixel of the room picture, drawn back over it.

@group(0) @binding(0) var oo_room_texture: texture_2d<f32>;
@group(0) @binding(1) var oo_room_sampler: sampler;
// The frame constants of the scene programs as rows: the last holds the time and the fade.
@group(1) @binding(0) var<uniform> oo_frame: array<vec4<f32>, __FRAME_ROWS__>;

// The room picture as it was before the effect.
fn room(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(oo_room_texture, oo_room_sampler, uv, 0.0);
}

struct oo_ScreenVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// One triangle over the whole viewport, without vertex buffers.
@vertex fn oo_vs_screen(@builtin(vertex_index) index: u32) -> oo_ScreenVertex {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return oo_ScreenVertex(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment fn oo_fs_screen(input: oo_ScreenVertex) -> @location(0) vec4<f32> {
    let frame = oo_frame[__FRAME_ROWS__ - 1];
    let picture = room(input.uv);
    let zero = vec3<f32>(0.0);
    return effect(Effect(input.uv, picture, zero, frame.x, frame.y, zero, zero, zero, 1.0, picture, vec3<f32>(1.0), zero,
                         zero));
}
