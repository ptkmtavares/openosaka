// SMAA 1x, quality preset HIGH: a WGSL port of SMAA.hlsl (HLSL 4 target) by Jorge Jimenez, Jose I. Echevarria, Belen
// Masia, Fernando Navarro and Diego Gutierrez, https://github.com/iryoku/smaa, MIT licence (see LICENSE beside this
// file). Luma edge detection, diagonal and corner detection on, no predication, no temporal or multisample variants.
//
// Three passes over a render target of the picture's size, chained as in the reference:
//   fs_edges   the picture            -> the edges (Rg8: r = edge at the west side, g = edge at the north side)
//   fs_weights the edges              -> the blending weights (Rgba8: the area each edge covers on both sides of it)
//   fs_blend   the picture + weights  -> the anti-aliased picture
// Every pass draws a full-screen triangle, so a pixel's texture coordinate is its fragment position over the target's
// size (a pixel centre), and the reference's vertex-shader offsets are computed in the fragment shader. The texture
// origin is the top left, as in Direct3D, which the lookup textures and the reference's y direction assume.
//
// WGSL has no loops with a data-dependent bound the GLES 3.0 baseline likes, no derivatives are used, and swizzles
// cannot be assigned: the reference's `while` searches become `for` loops over their maximum step count that stop on
// the same condition, and swizzle assignments are written out.
//
// The bindings used by each entry point (the bind group layouts of `smaa.rs`):
//   fs_edges:   color_image
//   fs_weights: edges_image, area_image, search_image, linear_sampler
//   fs_blend:   color_image, blend_image, linear_sampler
@group(0) @binding(0) var color_image: texture_2d<f32>;
@group(0) @binding(1) var edges_image: texture_2d<f32>;
@group(0) @binding(2) var area_image: texture_2d<f32>;
@group(0) @binding(3) var search_image: texture_2d<f32>;
@group(0) @binding(4) var blend_image: texture_2d<f32>;
@group(0) @binding(5) var linear_sampler: sampler;

// SMAA_THRESHOLD: the least luma difference between two neighbours that makes an edge.
const THRESHOLD: f32 = 0.1;
// SMAA_MAX_SEARCH_STEPS: the horizontal and vertical pattern searches, in steps of two pixels, on each side.
const MAX_SEARCH_STEPS: i32 = 16;
// SMAA_MAX_SEARCH_STEPS_DIAG: the diagonal pattern searches, in steps of one pixel, on each side.
const MAX_SEARCH_STEPS_DIAG: i32 = 8;
// SMAA_CORNER_ROUNDING / 100: how much sharp corners are rounded (25 of 100).
const CORNER_ROUNDING_NORM: f32 = 0.25;
// SMAA_LOCAL_CONTRAST_ADAPTATION_FACTOR: an edge with a neighbouring edge this many times stronger is dropped.
const LOCAL_CONTRAST_ADAPTATION_FACTOR: f32 = 2.0;
// The area texture's metrics: the largest distance it covers (horizontal/vertical and diagonal patterns), its texel
// size and the height of one of its seven sub-textures, as a fraction of the texture.
const AREATEX_MAX_DISTANCE: f32 = 16.0;
const AREATEX_MAX_DISTANCE_DIAG: f32 = 20.0;
const AREATEX_PIXEL_SIZE: vec2<f32> = vec2<f32>(1.0 / 160.0, 1.0 / 560.0);
const AREATEX_SUBTEX_SIZE: f32 = 1.0 / 7.0;
// The search texture as stored (64 by 16) and as the reference addresses it (66 by 33).
const SEARCHTEX_SIZE: vec2<f32> = vec2<f32>(66.0, 33.0);
const SEARCHTEX_PACKED_SIZE: vec2<f32> = vec2<f32>(64.0, 16.0);
// Rec. 709 luma weights of the reference's luma edge detection.
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

@vertex fn vs_smaa(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0),
                                     vec2<f32>(3.0, -1.0),
                                     vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

// The render target metrics of the reference (SMAA_RT_METRICS): the texel size and the size.
fn metrics(size: vec2<u32>) -> vec4<f32> {
    let extent = vec2<f32>(size);
    return vec4<f32>(1.0 / extent, extent);
}

fn luma_at(pixel: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(color_image)) - vec2<i32>(1);
    return dot(textureLoad(color_image, clamp(pixel, vec2<i32>(0), last), 0).rgb, LUMA);
}

// SMAALumaEdgeDetectionPS. A pixel with no edge writes zeros, as the reference's `discard` over a cleared target does.
@fragment fn fs_edges(@builtin(position) position: vec4<f32>) -> @location(0) vec2<f32> {
    let pixel = vec2<i32>(position.xy);
    let centre = luma_at(pixel);
    let left = luma_at(pixel + vec2<i32>(-1, 0));
    let top = luma_at(pixel + vec2<i32>(0, -1));
    var delta = vec4<f32>(abs(centre - vec2<f32>(left, top)), 0.0, 0.0);
    var edges = step(vec2<f32>(THRESHOLD), delta.xy);
    if (dot(edges, vec2<f32>(1.0)) == 0.0) {
        return vec2<f32>(0.0);
    }

    let right = luma_at(pixel + vec2<i32>(1, 0));
    let bottom = luma_at(pixel + vec2<i32>(0, 1));
    delta = vec4<f32>(delta.xy, abs(centre - vec2<f32>(right, bottom)));
    var max_delta = max(delta.xy, delta.zw);

    let left_left = luma_at(pixel + vec2<i32>(-2, 0));
    let top_top = luma_at(pixel + vec2<i32>(0, -2));
    delta = vec4<f32>(delta.xy, abs(vec2<f32>(left, top) - vec2<f32>(left_left, top_top)));
    max_delta = max(max_delta, delta.zw);
    let final_delta = max(max_delta.x, max_delta.y);

    // Local contrast adaptation: a neighbouring edge that is much stronger hides this one.
    edges *= step(vec2<f32>(final_delta), LOCAL_CONTRAST_ADAPTATION_FACTOR * delta.xy);
    return edges;
}

fn edges_at(coord: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(edges_image, linear_sampler, coord, 0.0).rg;
}

// A bilinear read of two edges at once holds 0, 1/4, 1/2, 3/4 or 1 of them; this brings the read back to the two binary
// values (SMAADecodeDiagBilinearAccess).
fn decode_diag2(e: vec2<f32>) -> vec2<f32> {
    return round(vec2<f32>(e.x * abs(5.0 * e.x - 5.0 * 0.75), e.y));
}

fn decode_diag4(e: vec4<f32>) -> vec4<f32> {
    let red_blue = e.xz * abs(5.0 * e.xz - vec2<f32>(5.0 * 0.75));
    return round(vec4<f32>(red_blue.x, e.y, red_blue.y, e.w));
}

// SMAASearchDiag1: the result is (distance, last read's average, last edge read).
fn search_diag1(texcoord: vec2<f32>, direction: vec2<f32>, rt: vec4<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    var e = vec2<f32>(0.0);
    let step_size = vec3<f32>(rt.xy, 1.0);
    for (var index = 0; index < MAX_SEARCH_STEPS_DIAG; index++) {
        if (!(coord.z < f32(MAX_SEARCH_STEPS_DIAG - 1) && coord.w > 0.9)) {
            break;
        }
        let moved = step_size * vec3<f32>(direction, 1.0) + coord.xyz;
        coord = vec4<f32>(moved, coord.w);
        e = edges_at(coord.xy);
        coord.w = dot(e, vec2<f32>(0.5));
    }
    return vec4<f32>(coord.zw, e);
}

// SMAASearchDiag2: as `search_diag1`, with the bilinear reads decoded; it starts a quarter pixel to the right.
fn search_diag2(texcoord: vec2<f32>, direction: vec2<f32>, rt: vec4<f32>) -> vec4<f32> {
    var coord = vec4<f32>(texcoord, -1.0, 1.0);
    coord.x += 0.25 * rt.x;
    var e = vec2<f32>(0.0);
    let step_size = vec3<f32>(rt.xy, 1.0);
    for (var index = 0; index < MAX_SEARCH_STEPS_DIAG; index++) {
        if (!(coord.z < f32(MAX_SEARCH_STEPS_DIAG - 1) && coord.w > 0.9)) {
            break;
        }
        let moved = step_size * vec3<f32>(direction, 1.0) + coord.xyz;
        coord = vec4<f32>(moved, coord.w);
        e = decode_diag2(edges_at(coord.xy));
        coord.w = dot(e, vec2<f32>(0.5));
    }
    return vec4<f32>(coord.zw, e);
}

// SMAAAreaDiag: the area of the diagonal pattern with the distances `dist` and crossing edges `e`.
fn area_diag(dist: vec2<f32>, e: vec2<f32>) -> vec2<f32> {
    var texcoord = AREATEX_MAX_DISTANCE_DIAG * e + dist;
    texcoord = AREATEX_PIXEL_SIZE * texcoord + 0.5 * AREATEX_PIXEL_SIZE;
    texcoord.x += 0.5;
    return textureSampleLevel(area_image, linear_sampler, texcoord, 0.0).rg;
}

// SMAACalculateDiagWeights, without sub-sample indices (SMAA 1x passes zeros).
fn diag_weights(texcoord: vec2<f32>, edge: vec2<f32>, rt: vec4<f32>) -> vec2<f32> {
    var weights = vec2<f32>(0.0);
    var d = vec4<f32>(0.0);
    var end = vec2<f32>(0.0);

    if (edge.x > 0.0) {
        let found = search_diag1(texcoord, vec2<f32>(-1.0, 1.0), rt);
        end = found.zw;
        d.x = found.x + select(0.0, 1.0, end.y > 0.9);
        d.z = found.y;
    }
    let found_back = search_diag1(texcoord, vec2<f32>(1.0, -1.0), rt);
    d.y = found_back.x;
    d.w = found_back.y;

    if (d.x + d.y > 2.0) {
        let coords = vec4<f32>(-d.x + 0.25, d.x, d.y, -d.y - 0.25) * rt.xyxy + texcoord.xyxy;
        let c_left = textureSampleLevel(edges_image, linear_sampler, coords.xy, 0.0, vec2<i32>(-1, 0)).rg;
        let c_right = textureSampleLevel(edges_image, linear_sampler, coords.zw, 0.0, vec2<i32>(1, 0)).rg;
        let decoded = decode_diag4(vec4<f32>(c_left, c_right));
        let c = vec4<f32>(decoded.y, decoded.x, decoded.w, decoded.z);
        var cc = 2.0 * c.xz + c.yw;
        cc = select(cc, vec2<f32>(0.0), d.zw >= vec2<f32>(0.9));
        weights += area_diag(d.xy, cc);
    }

    d = vec4<f32>(0.0);
    let found_down = search_diag2(texcoord, vec2<f32>(-1.0, -1.0), rt);
    d.x = found_down.x;
    d.z = found_down.y;
    if (textureSampleLevel(edges_image, linear_sampler, texcoord, 0.0, vec2<i32>(1, 0)).r > 0.0) {
        let found_up = search_diag2(texcoord, vec2<f32>(1.0, 1.0), rt);
        end = found_up.zw;
        d.y = found_up.x + select(0.0, 1.0, end.y > 0.9);
        d.w = found_up.y;
    }

    if (d.x + d.y > 2.0) {
        let coords = vec4<f32>(-d.x, -d.x, d.y, d.y) * rt.xyxy + texcoord.xyxy;
        let c = vec4<f32>(
            textureSampleLevel(edges_image, linear_sampler, coords.xy, 0.0, vec2<i32>(-1, 0)).g,
            textureSampleLevel(edges_image, linear_sampler, coords.xy, 0.0, vec2<i32>(0, -1)).r,
            textureSampleLevel(edges_image, linear_sampler, coords.zw, 0.0, vec2<i32>(1, 0)).g,
            textureSampleLevel(edges_image, linear_sampler, coords.zw, 0.0, vec2<i32>(1, 0)).r
        );
        var cc = 2.0 * c.xz + c.yw;
        cc = select(cc, vec2<f32>(0.0), d.zw >= vec2<f32>(0.9));
        weights += area_diag(d.xy, cc).yx;
    }
    return weights;
}

// SMAASearchLength: how much length the last step of a search adds, from the bilinear read of the edges it ended on.
fn search_length(e: vec2<f32>, offset: f32) -> f32 {
    var scale = SEARCHTEX_SIZE * vec2<f32>(0.5, -1.0);
    var bias = SEARCHTEX_SIZE * vec2<f32>(offset, 1.0);
    scale += vec2<f32>(-1.0, 1.0);
    bias += vec2<f32>(0.5, -0.5);
    scale *= 1.0 / SEARCHTEX_PACKED_SIZE;
    bias *= 1.0 / SEARCHTEX_PACKED_SIZE;
    return textureSampleLevel(search_image, linear_sampler, scale * e + bias, 0.0).r;
}

// The four searches of the second pass (SMAASearchXLeft, XRight, YUp, YDown). The texture coordinate they start from
// was offset in the reference's vertex shader to read two edges of a row or column with one bilinear fetch.
fn search_x_left(start: vec2<f32>, end: f32, rt: vec4<f32>) -> f32 {
    var texcoord = start;
    var e = vec2<f32>(0.0, 1.0);
    for (var index = 0; index < MAX_SEARCH_STEPS; index++) {
        if (!(texcoord.x > end && e.y > 0.8281 && e.x == 0.0)) {
            break;
        }
        e = edges_at(texcoord);
        texcoord = vec2<f32>(-2.0, 0.0) * rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.0) + 3.25;
    return rt.x * offset + texcoord.x;
}

fn search_x_right(start: vec2<f32>, end: f32, rt: vec4<f32>) -> f32 {
    var texcoord = start;
    var e = vec2<f32>(0.0, 1.0);
    for (var index = 0; index < MAX_SEARCH_STEPS; index++) {
        if (!(texcoord.x < end && e.y > 0.8281 && e.x == 0.0)) {
            break;
        }
        e = edges_at(texcoord);
        texcoord = vec2<f32>(2.0, 0.0) * rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.5) + 3.25;
    return -rt.x * offset + texcoord.x;
}

fn search_y_up(start: vec2<f32>, end: f32, rt: vec4<f32>) -> f32 {
    var texcoord = start;
    var e = vec2<f32>(1.0, 0.0);
    for (var index = 0; index < MAX_SEARCH_STEPS; index++) {
        if (!(texcoord.y > end && e.x > 0.8281 && e.y == 0.0)) {
            break;
        }
        e = edges_at(texcoord);
        texcoord = vec2<f32>(0.0, -2.0) * rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.0) + 3.25;
    return rt.y * offset + texcoord.y;
}

fn search_y_down(start: vec2<f32>, end: f32, rt: vec4<f32>) -> f32 {
    var texcoord = start;
    var e = vec2<f32>(1.0, 0.0);
    for (var index = 0; index < MAX_SEARCH_STEPS; index++) {
        if (!(texcoord.y < end && e.x > 0.8281 && e.y == 0.0)) {
            break;
        }
        e = edges_at(texcoord);
        texcoord = vec2<f32>(0.0, 2.0) * rt.xy + texcoord;
    }
    let offset = -(255.0 / 127.0) * search_length(e.yx, 0.5) + 3.25;
    return -rt.y * offset + texcoord.y;
}

// SMAAArea: the areas on both sides of an edge of length `dist` (square roots of the two distances) with the crossing
// edges `e1` and `e2` at its ends.
fn area(dist: vec2<f32>, e1: f32, e2: f32) -> vec2<f32> {
    var texcoord = AREATEX_MAX_DISTANCE * round(4.0 * vec2<f32>(e1, e2)) + dist;
    texcoord = AREATEX_PIXEL_SIZE * texcoord + 0.5 * AREATEX_PIXEL_SIZE;
    return textureSampleLevel(area_image, linear_sampler, texcoord, 0.0).rg;
}

// SMAADetectHorizontalCornerPattern and SMAADetectVerticalCornerPattern: sharp corners get less blending.
fn horizontal_corner(weights: vec2<f32>, texcoord: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding /= left_right.x + left_right.y;
    var factor = vec2<f32>(1.0);
    factor.x -= rounding.x * textureSampleLevel(edges_image, linear_sampler, texcoord.xy, 0.0, vec2<i32>(0, 1)).r;
    factor.x -= rounding.y * textureSampleLevel(edges_image, linear_sampler, texcoord.zw, 0.0, vec2<i32>(1, 1)).r;
    factor.y -= rounding.x * textureSampleLevel(edges_image, linear_sampler, texcoord.xy, 0.0, vec2<i32>(0, -2)).r;
    factor.y -= rounding.y * textureSampleLevel(edges_image, linear_sampler, texcoord.zw, 0.0, vec2<i32>(1, -2)).r;
    return weights * clamp(factor, vec2<f32>(0.0), vec2<f32>(1.0));
}

fn vertical_corner(weights: vec2<f32>, texcoord: vec4<f32>, d: vec2<f32>) -> vec2<f32> {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING_NORM) * left_right;
    rounding /= left_right.x + left_right.y;
    var factor = vec2<f32>(1.0);
    factor.x -= rounding.x * textureSampleLevel(edges_image, linear_sampler, texcoord.xy, 0.0, vec2<i32>(1, 0)).g;
    factor.x -= rounding.y * textureSampleLevel(edges_image, linear_sampler, texcoord.zw, 0.0, vec2<i32>(1, 1)).g;
    factor.y -= rounding.x * textureSampleLevel(edges_image, linear_sampler, texcoord.xy, 0.0, vec2<i32>(-2, 0)).g;
    factor.y -= rounding.y * textureSampleLevel(edges_image, linear_sampler, texcoord.zw, 0.0, vec2<i32>(-2, 1)).g;
    return weights * clamp(factor, vec2<f32>(0.0), vec2<f32>(1.0));
}

// SMAABlendingWeightCalculationPS.
@fragment fn fs_weights(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let rt = metrics(textureDimensions(edges_image));
    let texcoord = position.xy * rt.xy;
    let pixcoord = position.xy;
    // The reference's vertex shader outputs: the search starts, a quarter pixel off the pixel to read two edges at once,
    // and the ends of the searches.
    let offset0 = rt.xyxy * vec4<f32>(-0.25, -0.125, 1.25, -0.125) + texcoord.xyxy;
    let offset1 = rt.xyxy * vec4<f32>(-0.125, -0.25, -0.125, 1.25) + texcoord.xyxy;
    let offset2 = rt.xxyy * vec4<f32>(-2.0, 2.0, -2.0, 2.0) * f32(MAX_SEARCH_STEPS)
        + vec4<f32>(offset0.x, offset0.z, offset1.y, offset1.w);

    var weights = vec4<f32>(0.0);
    var e = edges_at(texcoord);

    if (e.g > 0.0) {
        // Edge at the north side: diagonals first.
        let diagonal = diag_weights(texcoord, e, rt);
        weights = vec4<f32>(diagonal, weights.ba);
        if (weights.r == -weights.g) {
            var d = vec2<f32>(0.0);
            var coords = vec3<f32>(0.0);
            coords.x = search_x_left(offset0.xy, offset2.x, rt);
            coords.y = offset1.y;
            d.x = coords.x;
            let e1 = textureSampleLevel(edges_image, linear_sampler, coords.xy, 0.0).r;
            coords.z = search_x_right(offset0.zw, offset2.y, rt);
            d.y = coords.z;
            d = abs(round(rt.zz * d - pixcoord.xx));
            let sqrt_d = sqrt(d);
            let e2 = textureSampleLevel(edges_image, linear_sampler, coords.zy, 0.0, vec2<i32>(1, 0)).r;
            let horizontal = area(sqrt_d, e1, e2);
            coords.y = texcoord.y;
            weights = vec4<f32>(
                horizontal_corner(horizontal, vec4<f32>(coords.x, coords.y, coords.z, coords.y), d),
                weights.ba
            );
        } else {
            // A diagonal was found: no vertical processing.
            e.r = 0.0;
        }
    }

    if (e.r > 0.0) {
        // Edge at the west side.
        var d = vec2<f32>(0.0);
        var coords = vec3<f32>(0.0);
        coords.y = search_y_up(offset1.xy, offset2.z, rt);
        coords.x = offset0.x;
        d.x = coords.y;
        let e1 = textureSampleLevel(edges_image, linear_sampler, coords.xy, 0.0).g;
        coords.z = search_y_down(offset1.zw, offset2.w, rt);
        d.y = coords.z;
        d = abs(round(rt.ww * d - pixcoord.yy));
        let sqrt_d = sqrt(d);
        let e2 = textureSampleLevel(edges_image, linear_sampler, coords.xz, 0.0, vec2<i32>(0, 1)).g;
        let vertical = area(sqrt_d, e1, e2);
        coords.x = texcoord.x;
        weights = vec4<f32>(
            weights.rg,
            vertical_corner(vertical, vec4<f32>(coords.x, coords.y, coords.x, coords.z), d)
        );
    }
    return weights;
}

// SMAANeighborhoodBlendingPS: a pixel with no weight around it is copied as it is; else it is the blend of the two
// pixels across its strongest edge, found with bilinear reads placed by the weights.
@fragment fn fs_blend(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = textureDimensions(color_image);
    let rt = metrics(size);
    let texcoord = position.xy * rt.xy;
    let offset = rt.xyxy * vec4<f32>(1.0, 0.0, 0.0, 1.0) + texcoord.xyxy;

    let own = textureSampleLevel(blend_image, linear_sampler, texcoord, 0.0);
    let a = vec4<f32>(
        textureSampleLevel(blend_image, linear_sampler, offset.xy, 0.0).a,
        textureSampleLevel(blend_image, linear_sampler, offset.zw, 0.0).g,
        own.z,
        own.x
    );
    if (dot(a, vec4<f32>(1.0)) < 1e-5) {
        return textureLoad(color_image, vec2<i32>(position.xy), 0);
    }
    // Blend horizontally when the strongest weight is horizontal (max(horizontal) > max(vertical)).
    let horizontal = max(a.x, a.z) > max(a.y, a.w);
    var blending_offset = vec4<f32>(0.0, a.y, 0.0, a.w);
    var blending_weight = a.yw;
    if (horizontal) {
        blending_offset = vec4<f32>(a.x, 0.0, a.z, 0.0);
        blending_weight = a.xz;
    }
    blending_weight /= dot(blending_weight, vec2<f32>(1.0));
    let blending_coord = blending_offset * vec4<f32>(rt.xy, -rt.xy) + texcoord.xyxy;
    var color = blending_weight.x * textureSampleLevel(color_image, linear_sampler, blending_coord.xy, 0.0);
    color += blending_weight.y * textureSampleLevel(color_image, linear_sampler, blending_coord.zw, 0.0);
    return color;
}
