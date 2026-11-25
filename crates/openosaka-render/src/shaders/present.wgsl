// The same owned source render target supplies both readback and presentation.
// Surface COPY_SRC is optional; this path uses only portable attachment/sample
// support. UNORM -> UNORM textureLoad preserves source bytes without filtering.
@group(0) @binding(0) var source_image: texture_2d<f32>;
struct Presentation {
    // Surface-space origin (xy) and size (zw); the viewport/scissor confine drawing to this rectangle.
    content: vec4<i32>,
    brightness: f32,
}
@group(0) @binding(1) var<uniform> presentation: Presentation;
@group(0) @binding(2) var source_sampler: sampler;

@vertex fn vs_present(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

fn load_pixel(position: vec4<f32>) -> vec4<f32> {
    return textureLoad(source_image, vec2<i32>(position.xy) - presentation.content.xy, 0);
}

// The source has another size than the rectangle (`graphics.render_scale`, or a scene shared by outputs of another
// size): it is stretched over the whole rectangle with linear filtering. The fragment position is a pixel centre, so
// the rectangle's pixel i samples at (i + 0.5) / size, the centre of the source's own sampling grid.
fn sample_pixel(position: vec4<f32>) -> vec4<f32> {
    let content = presentation.content;
    let uv = (position.xy - vec2<f32>(content.xy)) / vec2<f32>(content.zw);
    return textureSampleLevel(source_image, source_sampler, uv, 0.0);
}

fn adjust(pixel: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(pixel.rgb * presentation.brightness, pixel.a);
}

@fragment fn fs_present(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return load_pixel(position);
}

@fragment fn fs_resample(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return sample_pixel(position);
}

@fragment fn fs_adjust(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return adjust(load_pixel(position));
}

@fragment fn fs_resample_adjust(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return adjust(sample_pixel(position));
}
