// Lays the in-game menu's layer over the finished frame with `color.ui_brightness`.
// The layer holds premultiplied colours as egui-wgpu accumulates them. Scaling the premultiplied RGB scales the
// colour as it looks over any background and leaves alpha alone, as the interface of the scene does per vertex; the
// pipeline's blend (One, OneMinusSrcAlpha) lays it over the frame and the write clamps what a gain above 1 pushes past
// white.
@group(0) @binding(0) var layer: texture_2d<f32>;
// Keep in sync with `ui.rs` (`GAIN_BYTES`): the gain, padded to the 16 bytes of a uniform block.
struct Grade {
    gain: f32,
}
@group(0) @binding(1) var<uniform> grade: Grade;

@vertex fn vs_grade(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment fn fs_grade(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = textureLoad(layer, vec2<i32>(position.xy), 0);
    return vec4<f32>(pixel.rgb * grade.gain, pixel.a);
}
