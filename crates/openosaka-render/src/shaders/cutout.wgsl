// The window cut: the whole frame gets an alpha of one (only alpha is written), then the hidden area is written
// transparent black, which every alpha mode composites as nothing.

@vertex fn vs_whole(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@vertex fn vs_hidden(@location(0) position: vec2<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(position, 0.0, 1.0);
}

@fragment fn fs_opaque() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}

@fragment fn fs_hidden() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
