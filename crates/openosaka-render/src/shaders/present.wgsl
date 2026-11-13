// The same owned source render target supplies both readback and presentation.
// Surface COPY_SRC is optional; this path uses only portable attachment/sample
// support. UNORM -> UNORM textureLoad preserves source bytes without filtering.
@group(0) @binding(0) var source_image: texture_2d<f32>;
// Surface-space origin of the content rectangle; the viewport/scissor already confine drawing to it.
@group(0) @binding(1) var<uniform> content_origin: vec4<i32>;

@vertex fn vs_present(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment fn fs_present(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source_image, vec2<i32>(position.xy) - content_origin.xy, 0);
}
