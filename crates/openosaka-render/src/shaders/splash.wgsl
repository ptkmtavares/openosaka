@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pixels: sampler;

struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex fn vs(@builtin(vertex_index) index: u32) -> Out {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return Out(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(corner.x, 1.0 - corner.y));
}

@fragment fn fs_premultiplied(input: Out) -> @location(0) vec4<f32> {
    return textureSample(image, pixels, input.uv);
}

@fragment fn fs_straight(input: Out) -> @location(0) vec4<f32> {
    let color = textureSample(image, pixels, input.uv);
    return vec4<f32>(color.rgb / max(color.a, 0.0001), color.a);
}
