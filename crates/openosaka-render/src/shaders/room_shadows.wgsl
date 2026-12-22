__SHADOW_FRAME__

@group(2) @binding(0) var<uniform> shadow_frame: ShadowFrame;
@group(2) @binding(1) var rigid_depth: texture_depth_2d;
@group(2) @binding(2) var moving_depth: texture_depth_2d;
@group(2) @binding(3) var depth_compare: sampler_comparison;
@group(2) @binding(4) var ambient_volume: texture_3d<f32>;
@group(2) @binding(5) var ambient_sampler: sampler;

// Skinned and cloth receivers do not sample the views of skinned and cloth casters, and the parts of Osaka's model
// do not sample the views of its other parts: she does not shadow herself, as in the original.
const DEFORMING_RECEIVER: u32 = __DEFORMING_RECEIVER__u;
const MOVED_RECEIVER: u32 = __MOVED_RECEIVER__u;
// The draw word packs the receiver kind in its low bits and whether the draw is a part of the actor's own model above.
const KIND_MASK: u32 = __KIND_MASK__u;
const ACTOR_SHIFT: u32 = __ACTOR_SHIFT__u;
// The tiles of the moving casters' views in their atlas: the corner and the side, in texels.
__VIEW_TILES__
// The tile of each face in the rigid atlas: its corner and its size, in texels.
__ATLAS_TILES__

// The smallest bias, in room units, that lifts a receiver off its own shadow map texel, and the share of its distance
// from the light that the bias grows by. Sixteen bits steps the depth by 0.031 units (`ATLAS_FAR / 65535`), which the
// floor stays above. Source: tuned on debug captures of the base room with the segway, the kotatsu and the bed, by
// the smallest values that left no acne on them.
const BIAS_FLOOR: f32 = 0.04;
const BIAS_PER_DISTANCE: f32 = 0.002;
// How much more a receiver is lifted where the light grazes it: up to this many times the bias, scaled by how far the
// surface is turned from facing the light. Source: tuned with the biases above.
const GRAZING_BIAS: f32 = 1.5;
// The most a sloped receiver's bias may reach, as a share of its distance from the light, so a surface the light barely
// touches is not lifted far off its shadow (peter-panning): at 0.12 a receiver is lifted by at most 12% of its
// distance. Source: tuned on the same captures.
const MAX_SLOPE_BIAS: f32 = 0.12;
// The texels the slope bias covers: the smooth filter reaches two texels each side of a receiver, so three leave one
// over for the receiver's own texel.
const FILTER_TEXELS: f32 = 3.0;
// How far apart, in texels, the four smooth comparisons of a rigid shadow sit along each axis: their average widens the
// kernel from a four by four texel footprint to seven by seven, which hides the steps of a long silhouette that runs
// close to a texel row, as on the rail of a table, at the cost of a softer shadow edge. The slope bias grows by the
// same texels. Source: tuned by eye on the debug capture of a report that showed the steps (update 365), where 1 and 2
// left them visible and 3 removed them.
const RIGID_SPREAD: f32 = 3.0;
// Where the surface's turn from the light fades the direct light, as the cosine of the angle it faces the light at:
// none lost above the second number, all lost below the first, the original's wrap-around of about 70 to 100 degrees
// either side. Source: the original's light wraps around a body; the numbers are tuned on captures of Osaka's shadow
// and the segway's to match the shade of a cast shadow.
const TERMINATOR_FROM: f32 = -0.15;
const TERMINATOR_TO: f32 = 0.35;

// Four bilinear comparisons, placed and weighted so that together they give the smooth kernel of a four by four texel
// footprint (a quadratic B-spline). The edge of a shadow is then a smooth ramp a few texels wide, with no steps at the
// texel pitch even when the camera magnifies the map. Source: the bicubic PCF filter of the Open 3D Engine
// (`BicubicPcfFilters.azsli`), after the bicubic filtering in fewer taps and the GPU Gems 2 third-order
// texture filter.
fn smooth_depth(map: texture_depth_2d, origin: vec2f, pixel: vec2f, size: vec2f, reference: f32) -> f32 {
    let scaled = pixel + vec2f(0.5);
    let base = floor(scaled);
    let fraction = scaled - base;
    let w0 = 3.0 - 2.0 * fraction;
    let w1 = 1.0 + 2.0 * fraction;
    let o0 = (2.0 - fraction) / w0 - 1.0;
    let o1 = fraction / w1 + 1.0;
    let centre = base - vec2f(0.5);
    let inv = vec2f(1.0) / vec2f(textureDimensions(map));
    // Keep the hardware's four comparisons of each tap inside this tile, not a neighbour in the atlas.
    let low = vec2f(0.5);
    let high = size - vec2f(0.5);
    let a = textureSampleCompareLevel(map, depth_compare, (origin + clamp(centre + vec2f(o0.x, o0.y), low, high)) * inv, reference);
    let b = textureSampleCompareLevel(map, depth_compare, (origin + clamp(centre + vec2f(o1.x, o0.y), low, high)) * inv, reference);
    let c = textureSampleCompareLevel(map, depth_compare, (origin + clamp(centre + vec2f(o0.x, o1.y), low, high)) * inv, reference);
    let d = textureSampleCompareLevel(map, depth_compare, (origin + clamp(centre + vec2f(o1.x, o1.y), low, high)) * inv, reference);
    return (a * w0.x * w0.y + b * w1.x * w0.y + c * w0.x * w1.y + d * w1.x * w1.y) * (1.0 / 16.0);
}

// A comparison reads texels around the receiver. Bias by the receiving plane's depth change across the `texels` the
// filter reaches, one texel spanning `2 * tan_half / size` of the depth, so a sloped surface does not shadow itself in
// regular stripes. `transverse` is the normal's part across the view. Returns the distance of the receiver at `depth`,
// moved that much towards the light.
fn sloped(transverse: f32, depth: f32, normal_span: f32, size: f32, tan_half: f32, texels: f32) -> f32 {
    let slope = min(MAX_SLOPE_BIAS, texels * transverse * tan_half * depth / max(size * abs(normal_span), 1e-4));
    return depth / (1.0 + slope);
}

// The smooth depth comparison for the shadows of fixed geometry. A receiver outside the rectangle of its face that
// holds casters has none between it and the light.
fn rigid_visibility(ray: vec3f, near: f32, n: vec3f, normal_span: f32) -> f32 {
    let face = cube_projection(ray);
    let face_index = u32(face.w);
    let crop = shadow_frame.crops[face_index];
    let tile = ATLAS_TILES[face_index];
    // The face's `x / z` and `y / z`, then the position in the tile from -1 to 1.
    let across = vec2f(face.x * 2.0 - 1.0, 1.0 - face.y * 2.0);
    let edge = (across - crop.xy) * crop.zw;
    if crop.z == 0.0 || any(abs(edge) > vec2f(1.0)) { return 1.0; }
    // The texel with the most of the face's angle, which sets the bias.
    let size = min(crop.z * tile.z, crop.w * tile.w);
    let a = abs(n);
    let transverse = a.x + a.y + a.z - a[face_index >> 1u];
    let biased = atlas_depth(sloped(transverse, face.z * near, normal_span, size, 1.0, FILTER_TEXELS + RIGID_SPREAD));
    let at = (vec2f(edge.x, -edge.y) * 0.5 + vec2f(0.5)) * tile.zw;
    let s = 0.5 * RIGID_SPREAD;
    return 0.25 * (smooth_depth(rigid_depth, tile.xy, at + vec2f(-s, -s), tile.zw, biased)
        + smooth_depth(rigid_depth, tile.xy, at + vec2f(s, -s), tile.zw, biased)
        + smooth_depth(rigid_depth, tile.xy, at + vec2f(-s, s), tile.zw, biased)
        + smooth_depth(rigid_depth, tile.xy, at + vec2f(s, s), tile.zw, biased));
}

// The same smooth comparison in the view of the moving casters. A receiver outside the view is beyond its casters.
fn moving_visibility(index: u32, p: vec4f, near: f32, n: vec3f, normal_span: f32) -> f32 {
    let caster = shadow_frame.views[index];
    let depth = dot(caster.depth, p);
    if depth <= ATLAS_NEAR { return 1.0; }
    let view = vec2f(dot(caster.x, p), -dot(caster.y, p)) / depth;
    if any(abs(view) > vec2f(1.0)) { return 1.0; }
    let tile = VIEW_TILES[index];
    let size = tile.z;
    let tan_half = inverseSqrt(dot(caster.x.xyz, caster.x.xyz));
    let transverse = (abs(dot(n, caster.x.xyz)) + abs(dot(n, caster.y.xyz))) * tan_half;
    let biased = atlas_depth(sloped(transverse, depth * near, normal_span, size, tan_half, FILTER_TEXELS));
    return smooth_depth(moving_depth, tile.xy, (view * 0.5 + 0.5) * size, vec2f(size), biased);
}

// No map reads when the lamp-to-receiver segment clears the caster sphere, including the filter footprint.
fn in_shadow_cone(bounds: vec4f, ray: vec3f) -> bool {
    if bounds.w == 0.0 { return false; }
    let center = bounds.xyz - shadow_frame.light.xyz;
    let along = clamp(dot(center, ray) / max(dot(ray, ray), 1e-6), 0.0, 1.0);
    let delta = center - along * ray;
    let reach = bounds.w + shadow_frame.light.w;
    return dot(delta, delta) <= reach * reach;
}

// The share of the direct light a shadow lets through, per channel. It makes the floor in the umbra of a shadow the
// colour the room's painted furniture shadows gave it, about 0.49, 0.55 and 0.60 of its lit colour. Source: the median
// ratio of the original's colours to the corrected ones across the umbra of these shadows, in ten frames of the
// built-in room, and the ambient share of the floor's lit colour, about 0.43, 0.40 and 0.49, measured in the same
// frames.
const SHADOW_LEAK: vec3f = vec3f(0.108, 0.245, 0.208);

// The share of the direct light a surface keeps by how it is turned from the light: all of it within about 70 degrees
// of facing the light, none past about 100 degrees, in between smoothly. The
// original's light wraps around a body, so a surface turned from the light is still lit and this ramp darkens it as a
// shadow does; it is the same shade, so the terminator shows no seam.
fn turned_from_light(facing_light: f32) -> f32 {
    return smoothstep(TERMINATOR_FROM, TERMINATOR_TO, facing_light);
}

// How far from a surface the occlusion volume is read, in voxels: far enough that the surface's own voxel does not
// count twice, near enough that a neighbouring piece of furniture does. Source: tuned on debug captures of the base room
// (the kotatsu's edge, the chair's legs), by the smallest offset that left no dark seam on a flat wall.
const OCCLUSION_OFFSET_VOXELS: f32 = 1.5;

// The share of the ambient light the fixed room blocks around `p`, as baked in the volume. Outside the volume, nothing.
fn room_occlusion(p: vec3f, n: vec3f) -> f32 {
    let voxel = 1.0 / (shadow_frame.ao_scale.xyz * vec3f(textureDimensions(ambient_volume)));
    let offset = OCCLUSION_OFFSET_VOXELS * max(voxel.x, max(voxel.y, voxel.z));
    let at = (p + n * offset - shadow_frame.ao_origin.xyz) * shadow_frame.ao_scale.xyz;
    if any(at < vec3f(0.0)) || any(at > vec3f(1.0)) { return 0.0; }
    return textureSampleLevel(ambient_volume, ambient_sampler, at, 0.0).r;
}

@fragment fn fs_room_shadows(input: PixelLitOutput) -> @location(0) vec4f {
    return room_shadowed(input);
}

// The lit colour of a surface under the room shadows, which a mod's material effect takes too.
fn room_shadowed(input: PixelLitOutput) -> vec4f {
    let texel = __SAMPLE_SOURCE__;
    let normal = vec4f(normalize(input.normal.xyz), input.normal.w);
    let light = direct_light(input.lit_position, normal, input.light_position, frame.lights[draw.indices.y].rgba);
    let global = input.global_multiplier != 0u;
    let full = texel * source_diffuse(light, draw.ambient.xyz, input.color, global);
    let kind = draw.indices.z & KIND_MASK;
    let actor = (draw.indices.z >> ACTOR_SHIFT) != 0u;
    if kind == 0u { return full; }
    let lit = vec4f(input.lit_position, 1.0);
    let p = vec3f(dot(draw.lit_to_world[0], lit), dot(draw.lit_to_world[1], lit), dot(draw.lit_to_world[2], lit));
    let face = cross(dpdx(p), dpdy(p));
    let to_eye = shadow_frame.eye.xyz - p;
    var facing = select(normalize(to_eye), normalize(face), dot(face, face) > 1e-20);
    facing = select(facing, -facing, dot(facing, to_eye) < 0.0);
    // Decide on the shading normal, which is smooth across the triangles: the flat face normal of a curved body
    // changes from one facet to the next, and with it which facets are shadowed, in stair steps. The face normal
    // only picks the side the surface is seen from.
    let smooth_world = vec3f(
        dot(draw.lit_to_world[0].xyz, normal.xyz),
        dot(draw.lit_to_world[1].xyz, normal.xyz),
        dot(draw.lit_to_world[2].xyz, normal.xyz),
    );
    var n = facing;
    if dot(smooth_world, smooth_world) > 1e-12 {
        n = normalize(smooth_world);
        n = select(n, -n, dot(n, facing) < 0.0);
    }
    let ray = p - shadow_frame.light.xyz;
    let span = length(ray);
    var visible = 1.0;
    let normal_span = dot(n, ray);
    // A surface that stands in a depth map is compared with its own triangles there, which slope as the triangles do
    // and not as the smooth normal says: the smooth normal of a bumpy body understates the slope between bumps, and
    // the body shadows itself in streaks. The steeper of the two slopes biases it. A skinned or cloth receiver is in no
    // map it samples, so its normal stays smooth.
    let slope_normal = select(facing, n, kind == DEFORMING_RECEIVER);
    let slope_span = select(min(abs(dot(facing, ray)), abs(normal_span)), normal_span, kind == DEFORMING_RECEIVER);
    if span > 0.02 {
        // Compare a point moved towards the light, by more where the light grazes the surface.
        let bias = max(BIAS_FLOOR, span * BIAS_PER_DISTANCE) * (1.0 + GRAZING_BIAS * (1.0 - abs(slope_span / span)));
        let near = 1.0 - bias / span;
        // The original's light wraps around a body: a surface turned from the light still gets about half of it at
        // the terminator. So a shadow must not stop at the terminator either, or it ends in a straight line down
        // the body. A fixed receiver stands in the rigid map, which would shadow its far side with itself, so the
        // rigid map is read on the side facing the light only; a moved receiver is in its own view too, so it takes
        // the views on that side only, and every other receiver takes them on both.
        let lit_side = normal_span < 0.0;
        if shadow_frame.counts.x != 0u && lit_side {
            visible = rigid_visibility(ray, near, slope_normal, slope_span);
        }
        let skipped = select(0u, shadow_frame.counts.z, kind == DEFORMING_RECEIVER)
            | select(0u, shadow_frame.counts.w, actor);
        for (var index = 0u; index < shadow_frame.counts.y; index++) {
            let shadowing = ((skipped >> index) & 1u) == 0u && (lit_side || kind != MOVED_RECEIVER);
            if shadowing && in_shadow_cone(shadow_frame.views[index].bounds, ray) {
                visible *= moving_visibility(index, vec4f(p, 1.0), near, slope_normal, slope_span);
            }
        }
    }
    if kind != DEFORMING_RECEIVER && span > 0.02 {
        visible *= turned_from_light(-normal_span / span);
    }
    // Skinned and cloth surfaces fold and bend, so the direction a lookup offset along their normal takes changes from
    // one fold to the next, and so would the occlusion.
    let occlusion = select(room_occlusion(p, n), 0.0, kind == DEFORMING_RECEIVER);
    if visible == 1.0 && occlusion == 0.0 { return full; }
    // A shadow takes away most of the direct light and leaves the ambient, so a surface turned from the light, which
    // has only ambient light, is no brighter than a shadowed one and no seam shows where the light grazes it. The
    // occlusion takes away part of the ambient light only.
    let ambient = texel.rgb * source_diffuse(vec4f(0.0), draw.ambient.xyz, input.color, global).rgb;
    let direct = max(full.rgb - ambient, vec3f(0.0));
    return vec4f(ambient * (1.0 - occlusion) + direct * mix(SHADOW_LEAK, vec3f(1.0), visible), full.a);
}
