// The same owned source render target supplies both readback and presentation.
// Surface COPY_SRC is optional; this path uses only portable attachment/sample
// support. UNORM -> UNORM textureLoad preserves source bytes without filtering.
@group(0) @binding(0) var source_image: texture_2d<f32>;
// Keep in sync with `look.rs` (`present_bytes`, 48 bytes).
struct Presentation {
    // Surface-space origin (xy) and size (zw); the viewport/scissor confine drawing to this rectangle.
    content: vec4<i32>,
    brightness: f32,
    // The exponent of the gamma: 1 / `color.gamma`.
    inverse_gamma: f32,
    contrast: f32,
    saturation: f32,
    // `graphics.sharpen` as a strength in 0..1.
    sharpen_strength: f32,
    // `graphics.upscale_filter`: 0 linear, UPSCALE_NEAREST or UPSCALE_BICUBIC.
    upscale: u32,
}
@group(0) @binding(1) var<uniform> presentation: Presentation;
@group(0) @binding(2) var source_sampler: sampler;

const UPSCALE_NEAREST: u32 = 1u;
const UPSCALE_BICUBIC: u32 = 2u;
// Rec. 601 luma weights: the grey `color.saturation` moves the colours away from.
const LUMA: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);

@vertex fn vs_present(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

fn load_pixel(position: vec4<f32>) -> vec4<f32> {
    return textureLoad(source_image, vec2<i32>(position.xy) - presentation.content.xy, 0);
}

// The source has another size than the rectangle (`graphics.render_scale` below 1, or a scene shared by outputs of a
// smaller size): it is stretched over the whole rectangle with linear filtering. The fragment position is a pixel
// centre, so the rectangle's pixel i samples at (i + 0.5) / size, the centre of the source's own sampling grid.
fn sample_pixel(position: vec4<f32>) -> vec4<f32> {
    let content = presentation.content;
    let uv = (position.xy - vec2<f32>(content.xy)) / vec2<f32>(content.zw);
    return textureSampleLevel(source_image, source_sampler, uv, 0.0);
}

// Catmull-Rom (B = 0, C = 0.5) with five taps: the two middle texels of each axis, whose weights are both positive, are
// fetched as one linear tap placed so that the hardware's blend reproduces their weights; the two outer texels, whose
// weights are negative, are point reads of their own. The four corner texels carry weights below 1/100 and are left
// out; the weights that are used are renormalised.
fn sample_bicubic(uv: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let position = uv * size;
    let centre = floor(position - vec2<f32>(0.5)) + vec2<f32>(0.5);
    let f = position - centre;
    let w0 = f * (f * (1.0 - 0.5 * f) - 0.5);
    let w1 = 1.0 + f * f * (1.5 * f - 2.5);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (0.5 * f - 0.5);
    let w12 = w1 + w2;
    let near = (centre - vec2<f32>(1.0)) / size;
    let far = (centre + vec2<f32>(2.0)) / size;
    let middle = (centre + w2 / w12) / size;
    var sum = textureSampleLevel(source_image, source_sampler, vec2<f32>(middle.x, near.y), 0.0) * (w12.x * w0.y);
    sum += textureSampleLevel(source_image, source_sampler, vec2<f32>(near.x, middle.y), 0.0) * (w0.x * w12.y);
    sum += textureSampleLevel(source_image, source_sampler, vec2<f32>(middle.x, middle.y), 0.0) * (w12.x * w12.y);
    sum += textureSampleLevel(source_image, source_sampler, vec2<f32>(far.x, middle.y), 0.0) * (w3.x * w12.y);
    sum += textureSampleLevel(source_image, source_sampler, vec2<f32>(middle.x, far.y), 0.0) * (w12.x * w3.y);
    let total = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return clamp(sum / total, vec4<f32>(0.0), vec4<f32>(1.0));
}

// A source larger than the rectangle on some axis (`graphics.render_scale` above 1, a shared scene of a larger output):
// the mean of four linear taps spread over the destination pixel's footprint, at +-1/4 of it on each axis where the
// source is larger. The footprint of a pixel is 1 / content in uv. At a ratio of exactly 2 the four taps sit on the
// centres of the four source texels the pixel covers, an exact 2 by 2 box; at other ratios their linear blends overlap
// into a tent-like filter that still reads every texel of the footprint.
fn sample_area(uv: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let content = vec2<f32>(presentation.content.zw);
    let reach = select(vec2<f32>(0.0), vec2<f32>(0.25) / content, size > content);
    var sum = textureSampleLevel(source_image, source_sampler, uv + vec2<f32>(-reach.x, -reach.y), 0.0);
    sum += textureSampleLevel(source_image, source_sampler, uv + vec2<f32>(reach.x, -reach.y), 0.0);
    sum += textureSampleLevel(source_image, source_sampler, uv + vec2<f32>(-reach.x, reach.y), 0.0);
    sum += textureSampleLevel(source_image, source_sampler, uv + vec2<f32>(reach.x, reach.y), 0.0);
    return sum * 0.25;
}

// The 3D view at the surface position `spot` (a pixel centre, possibly outside the rectangle: the edge pixel repeats):
// copied when the source is the rectangle's size, averaged down when it is larger on some axis, else stretched up with
// the chosen filter.
fn view_at(spot: vec2<f32>) -> vec4<f32> {
    let content = presentation.content;
    let size = vec2<i32>(textureDimensions(source_image));
    let last_texel = size - vec2<i32>(1);
    let inside = spot - vec2<f32>(content.xy);
    if (all(size == content.zw)) {
        return textureLoad(source_image, clamp(vec2<i32>(floor(inside)), vec2<i32>(0), last_texel), 0);
    }
    let uv = inside / vec2<f32>(content.zw);
    if (any(size > content.zw)) {
        return sample_area(uv, vec2<f32>(size));
    }
    if (presentation.upscale == UPSCALE_NEAREST) {
        return textureLoad(source_image, clamp(vec2<i32>(floor(uv * vec2<f32>(size))), vec2<i32>(0), last_texel), 0);
    }
    if (presentation.upscale == UPSCALE_BICUBIC) {
        return sample_bicubic(uv, vec2<f32>(size));
    }
    return textureSampleLevel(source_image, source_sampler, uv, 0.0);
}

// Contrast-adaptive sharpening (AMD FidelityFX CAS, cross footprint): each channel is pushed away from its four
// neighbours by a weight that fades as the local range approaches black or white, so flat areas and clipped edges stay
// put. `presentation.sharpen_strength` picks the weight between -1/8 and -1/5.
fn sharpen_view(spot: vec2<f32>, middle: vec4<f32>) -> vec4<f32> {
    let north = view_at(spot + vec2<f32>(0.0, -1.0)).rgb;
    let south = view_at(spot + vec2<f32>(0.0, 1.0)).rgb;
    let west = view_at(spot + vec2<f32>(-1.0, 0.0)).rgb;
    let east = view_at(spot + vec2<f32>(1.0, 0.0)).rgb;
    let own = middle.rgb;
    let darkest = min(min(min(west, own), min(east, north)), south);
    let lightest = max(max(max(west, own), max(east, north)), south);
    let room = min(darkest, vec3<f32>(1.0) - lightest) / max(lightest, vec3<f32>(1e-5));
    let amplitude = sqrt(clamp(room, vec3<f32>(0.0), vec3<f32>(1.0)));
    let weight = -amplitude / mix(8.0, 5.0, presentation.sharpen_strength);
    let sharpened = (weight * (north + south + west + east) + own) / (vec3<f32>(1.0) + 4.0 * weight);
    return vec4<f32>(clamp(sharpened, vec3<f32>(0.0), vec3<f32>(1.0)), middle.a);
}

// Brightness, contrast, saturation, then gamma; each step runs only when its setting is not neutral, so brightness
// alone is the plain gain it always was (the target's write clamps it).
fn grade(pixel: vec4<f32>) -> vec4<f32> {
    var rgb = pixel.rgb;
    if (presentation.brightness != 1.0) {
        rgb = rgb * presentation.brightness;
    }
    if (presentation.contrast != 1.0) {
        rgb = clamp((rgb - vec3<f32>(0.5)) * presentation.contrast + vec3<f32>(0.5), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (presentation.saturation != 1.0) {
        let grey = vec3<f32>(dot(rgb, LUMA));
        rgb = clamp(mix(grey, rgb, presentation.saturation), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (presentation.inverse_gamma != 1.0) {
        rgb = pow(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(presentation.inverse_gamma));
    }
    return vec4<f32>(rgb, pixel.a);
}

@fragment fn fs_present(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return load_pixel(position);
}

@fragment fn fs_resample(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return sample_pixel(position);
}

@fragment fn fs_process(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    var pixel = view_at(position.xy);
    if (presentation.sharpen_strength > 0.0) {
        pixel = sharpen_view(position.xy, pixel);
    }
    return grade(pixel);
}
