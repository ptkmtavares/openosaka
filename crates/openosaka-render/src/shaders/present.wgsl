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
    // `graphics.post_aa`: 0 off, POST_AA_FXAA.
    post_aa: u32,
}
@group(0) @binding(1) var<uniform> presentation: Presentation;
@group(0) @binding(2) var source_sampler: sampler;

const UPSCALE_NEAREST: u32 = 1u;
const UPSCALE_BICUBIC: u32 = 2u;
const POST_AA_FXAA: u32 = 1u;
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

// FXAA 3.11 (Timothy Lottes, NVIDIA), "Quality" algorithm, PC preset 39 (12 search steps), ported to the present pass.
// It runs on the output of `view_at`, so it composes with MSAA, supersampling and the upscale filter, and it only
// ever reads the 3D view: the 2D interface is drawn after the pass and is never filtered. It softens edges slightly
// and helps most when the scene is not multisampled.
//
// 1. Edge detection: the luma range of the cross neighbourhood must reach FXAA_EDGE_THRESHOLD of the brightest luma
//    (and FXAA_EDGE_THRESHOLD_MIN, so near-black noise is ignored). A pixel below that is returned unchanged, bit for
//    bit: flat areas and low-contrast texture detail are never touched.
// 2. The edge is classified horizontal or vertical from the 3x3 neighbourhood, and the side of the pixel that holds
//    the steeper luma step is picked.
// 3. A search walks both ways along the edge, half a pixel off the pixel centre toward that side, until the luma
//    leaves the edge's gradient (or the steps run out); the pixel's distance to the nearer end says how far across the
//    edge it moves.
// 4. The pixel is blended with its neighbour across the edge by that fraction, or by the sub-pixel amount if larger
//    (it removes isolated one-pixel aliasing that has no long edge).
//
// Luma is Rec. 601 (`LUMA`) rather than the green channel the original offers as a shortcut: red and blue edges of
// equal green are found too. It is computed in the stored (gamma) values, where the threshold matches the eye.
// Edge threshold (the original's "high quality" 1/8): the least luma range, relative to the local maximum, of an edge.
const FXAA_EDGE_THRESHOLD: f32 = 0.125;
// Edge threshold floor (the original's "high quality" 1/16): the least absolute luma range of an edge.
const FXAA_EDGE_THRESHOLD_MIN: f32 = 0.0625;
// Sub-pixel aliasing removal: 0 off, 1 full, the original's default 3/4.
const FXAA_SUBPIXEL: f32 = 0.75;
// The search steps along the edge, in pixels (the original's preset 39); the first is taken before the loop.
const FXAA_STEPS: array<f32, 12> = array<f32, 12>(1.0, 1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 2.0, 4.0, 8.0);

// The luma of the 3D view at `spot`, as a bilinear read of the rectangle's pixels would give it: a copied view reads
// whole texels, so its four neighbours are blended here; a resampled view is continuous already.
fn fxaa_luma_at(spot: vec2<f32>) -> f32 {
    let content = presentation.content;
    if (!all(vec2<i32>(textureDimensions(source_image)) == content.zw)) {
        return dot(view_at(spot).rgb, LUMA);
    }
    let base = floor(spot - vec2<f32>(0.5));
    let corner = base + vec2<f32>(0.5);
    let f = spot - corner;
    let top = mix(dot(view_at(corner).rgb, LUMA), dot(view_at(corner + vec2<f32>(1.0, 0.0)).rgb, LUMA), f.x);
    let bottom = mix(
        dot(view_at(corner + vec2<f32>(0.0, 1.0)).rgb, LUMA),
        dot(view_at(corner + vec2<f32>(1.0, 1.0)).rgb, LUMA),
        f.x
    );
    return mix(top, bottom, f.y);
}

fn fxaa_view(spot: vec2<f32>, middle: vec4<f32>) -> vec4<f32> {
    let luma_m = dot(middle.rgb, LUMA);
    var luma_n = dot(view_at(spot + vec2<f32>(0.0, -1.0)).rgb, LUMA);
    var luma_s = dot(view_at(spot + vec2<f32>(0.0, 1.0)).rgb, LUMA);
    let luma_w = dot(view_at(spot + vec2<f32>(-1.0, 0.0)).rgb, LUMA);
    let luma_e = dot(view_at(spot + vec2<f32>(1.0, 0.0)).rgb, LUMA);
    let range_max = max(max(luma_n, luma_s), max(max(luma_w, luma_e), luma_m));
    let range_min = min(min(luma_n, luma_s), min(min(luma_w, luma_e), luma_m));
    let range = range_max - range_min;
    if (range < max(FXAA_EDGE_THRESHOLD_MIN, range_max * FXAA_EDGE_THRESHOLD)) {
        return middle;
    }

    let luma_nw = dot(view_at(spot + vec2<f32>(-1.0, -1.0)).rgb, LUMA);
    let luma_ne = dot(view_at(spot + vec2<f32>(1.0, -1.0)).rgb, LUMA);
    let luma_sw = dot(view_at(spot + vec2<f32>(-1.0, 1.0)).rgb, LUMA);
    let luma_se = dot(view_at(spot + vec2<f32>(1.0, 1.0)).rgb, LUMA);

    // Sub-pixel aliasing: how far the pixel is from the weighted mean of its eight neighbours.
    let luma_ns = luma_n + luma_s;
    let luma_we = luma_w + luma_e;
    let luma_nwsw = luma_nw + luma_sw;
    let luma_nese = luma_ne + luma_se;
    let neighbours = (luma_ns + luma_we) * 2.0 + luma_nwsw + luma_nese;
    let subpix_ratio = clamp(abs(neighbours / 12.0 - luma_m) / range, 0.0, 1.0);

    // Edge orientation: second derivatives of luma across the two axes, weighted over three rows or columns.
    let edge_horz = abs(luma_nwsw - 2.0 * luma_w) + abs(luma_ns - 2.0 * luma_m) * 2.0 + abs(luma_nese - 2.0 * luma_e);
    let edge_vert =
        abs(luma_nw + luma_ne - 2.0 * luma_n) + abs(luma_we - 2.0 * luma_m) * 2.0 + abs(luma_sw + luma_se - 2.0 * luma_s);
    let horz_span = edge_horz >= edge_vert;

    // The two sides of the pixel across the edge: north and south of a horizontal edge, west and east of a vertical one.
    if (!horz_span) {
        luma_n = luma_w;
        luma_s = luma_e;
    }
    let gradient_n = luma_n - luma_m;
    let gradient_s = luma_s - luma_m;
    let pair_n = abs(gradient_n) >= abs(gradient_s);
    let gradient = max(abs(gradient_n), abs(gradient_s));
    // The edge lies between the pixel and the side with the steeper step; `side` is that side's direction (-1 north or west).
    let side = select(1.0, -1.0, pair_n);
    let luma_pair = select(luma_s, luma_n, pair_n) + luma_m;

    // Search along the edge, `along` is its direction and `across` the unit step across it.
    let along = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), horz_span);
    let across = select(vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), horz_span);
    let edge_spot = spot + across * (side * 0.5);
    let gradient_scaled = gradient * 0.25;
    let luma_mean = luma_pair * 0.5;
    let middle_below = luma_m - luma_mean < 0.0;

    var steps = FXAA_STEPS;
    var pos_n = edge_spot - along * steps[0];
    var pos_p = edge_spot + along * steps[0];
    var end_n = fxaa_luma_at(pos_n) - luma_mean;
    var end_p = fxaa_luma_at(pos_p) - luma_mean;
    var done_n = abs(end_n) >= gradient_scaled;
    var done_p = abs(end_p) >= gradient_scaled;
    if (!done_n) {
        pos_n -= along * steps[1];
    }
    if (!done_p) {
        pos_p += along * steps[1];
    }
    for (var index = 2; index < 12; index++) {
        if (done_n && done_p) {
            break;
        }
        if (!done_n) {
            end_n = fxaa_luma_at(pos_n) - luma_mean;
            done_n = abs(end_n) >= gradient_scaled;
            if (!done_n) {
                pos_n -= along * steps[index];
            }
        }
        if (!done_p) {
            end_p = fxaa_luma_at(pos_p) - luma_mean;
            done_p = abs(end_p) >= gradient_scaled;
            if (!done_p) {
                pos_p += along * steps[index];
            }
        }
    }

    // The distances to the two ends of the edge; the pixel moves toward the nearer end only when that end really
    // leaves the edge on the pixel's own side of it (the end's luma and the pixel's differ in sign about the mean).
    let dst_n = dot(spot - pos_n, along);
    let dst_p = dot(pos_p - spot, along);
    let good_n = (end_n < 0.0) != middle_below;
    let good_p = (end_p < 0.0) != middle_below;
    let toward_n = dst_n < dst_p;
    let good_span = select(good_p, good_n, toward_n);
    let offset_span = 0.5 - min(dst_n, dst_p) / (dst_n + dst_p);
    let subpix = (-2.0 * subpix_ratio + 3.0) * subpix_ratio * subpix_ratio;
    let offset_subpix = subpix * subpix * FXAA_SUBPIXEL;
    let shift = max(select(0.0, offset_span, good_span), offset_subpix);

    // The bilinear read half a `shift` across the edge is the pixel blended with its neighbour on that side.
    let neighbour = view_at(spot + across * side).rgb;
    return vec4<f32>(mix(middle.rgb, neighbour, shift), middle.a);
}

// Contrast-adaptive sharpening (AMD FidelityFX CAS, cross footprint): each channel is pushed away from its four
// neighbours by a weight that fades as the local range approaches black or white, so flat areas and clipped edges stay
// put. `presentation.sharpen_strength` picks the weight between -1/8 and -1/5. The neighbours are the unfiltered
// view, not the FXAA output (only the centre pixel is anti-aliased), so after FXAA the sharpening compares each pixel
// with its aliased neighbours and brings back part of the edge FXAA removed.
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
    if (presentation.post_aa == POST_AA_FXAA) {
        pixel = fxaa_view(position.xy, pixel);
    }
    if (presentation.sharpen_strength > 0.0) {
        pixel = sharpen_view(position.xy, pixel);
    }
    return grade(pixel);
}
