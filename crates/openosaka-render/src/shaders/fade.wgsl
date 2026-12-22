// The screen fade: a triangle over the whole target whose blend multiplies what is there by the blend constant, so the
// colour written here is never read.

@vertex fn vs_fade(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment fn fs_fade() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}
