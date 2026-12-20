// Room shadows evaluated by the scene's own fragments: a rigid receiver reads the visibility baked on its triangle, and
// every receiver traces the deforming and the recently moved geometry toward the main light's emitter.

struct ShadowFrame {
    // xyz: the main light's world position; w: its emitter radius.
    light: vec4<f32>,
    // xyz: the eye's world position; w: the ambient occlusion range.
    eye: vec4<f32>,
    // x: the number of spheres; y: the first word of the moved tree in `frame_trees`, after the deforming tree.
    counts: vec4<u32>,
    // A sphere around all the spheres, to skip receivers none can reach.
    bounds: vec4<f32>,
    // The deforming geometry as spheres, for contact occlusion: centre and radius.
    spheres: array<vec4<f32>, __MAX_SPHERES__>,
}

@group(2) @binding(0) var<uniform> shadow_frame: ShadowFrame;
// The deforming tree, then the moved tree: rebuilt for every frame, uploaded with the frame constants.
@group(2) @binding(1) var<storage, read> frame_trees: array<vec4<u32>>;
@group(2) @binding(2) var<storage, read> rigid_tree: array<vec4<u32>>;
// Two entries per rigid triangle: its first node, its texels along the two edges leaving its grid corner, and that
// corner; then its unit face normal.
@group(2) @binding(3) var<storage, read> node_table: array<vec4<u32>>;
@group(2) @binding(4) var<storage, read> rigid_vertices: array<vec4<f32>>;
// Two words per node, for the front then the back side of its triangle: direct and ambient visibility, unorm16x2.
@group(2) @binding(5) var<storage, read> nodes: array<u32>;
// Rigid radial depth around the main light, for receivers without nodes.
@group(2) @binding(6) var raster_rigid: texture_2d_array<f32>;

const RIGID_TREE: u32 = 0u;
const DEFORMING_TREE: u32 = 1u;
const MOVED_TREE: u32 = 2u;

// `DrawBlock::indices.z`: how the draw receives room shadows.
const RECEIVER_DEFORMING: u32 = 2u;
const RECEIVER_MOVED: u32 = 3u;

// Rays toward the emitter per pixel, and the most a pixel traces where those disagree: a penumbra gets the full count,
// full light and full shadow only the first.
const LIGHT_RAYS: u32 = 8u;
const PENUMBRA_RAYS: u32 = 32u;
// Every pixel samples the emitter at the same points, so a penumbra is smooth instead of noisy.
const LIGHT_ROTATION: f32 = 0.5;
// Rays per pixel of the ambient occlusion traced near recently moved rigid geometry, which has no baked nodes.
const MOVED_AO_RAYS: u32 = 32u;

fn tree_word(tree: u32, index: u32) -> vec4<u32> {
    if tree == RIGID_TREE { return rigid_tree[index]; }
    return frame_trees[select(shadow_frame.counts.y, 0u, tree == DEFORMING_TREE) + index];
}

fn face_of(triangle: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(node_table[2u * triangle + 1u].xyz);
}

// Bilinear direct and ambient visibility from the four nodes around `p` on rigid triangle `triangle`, on the side
// `toward` faces.
fn baked(triangle: u32, p: vec3<f32>, toward: vec3<f32>) -> vec2<f32> {
    let grid = node_table[2u * triangle];
    let side = select(0u, 1u, dot(face_of(triangle), toward) < 0.0);
    let a = rigid_vertices[3u * triangle].xyz;
    let e1 = rigid_vertices[3u * triangle + 1u].xyz - a;
    let e2 = rigid_vertices[3u * triangle + 2u].xyz - a;
    // Project onto the dominant plane. Subtracting squared edge dot products loses the area of thin triangles.
    let area = cross(e1, e2);
    let magnitude = abs(area);
    let axis = select(select(2u, 1u, magnitude.y >= magnitude.z), 0u, magnitude.x >= max(magnitude.y, magnitude.z));
    let offset = p - a;
    let weights = saturate(vec2<f32>(cross(offset, e2)[axis], cross(e1, offset)[axis]) / area[axis]);
    var weight = array<f32, 3>(1.0 - weights.x - weights.y, weights.x, weights.y);
    let at = vec2<f32>(weight[(grid.w + 1u) % 3u], weight[(grid.w + 2u) % 3u]) * vec2<f32>(grid.yz);
    let cell = min(vec2<u32>(max(at, vec2<f32>(0.0))), grid.yz - 1u);
    let fraction = clamp(at - vec2<f32>(cell), vec2<f32>(0.0), vec2<f32>(1.0));
    let columns = grid.z + 1u;
    let first = grid.x + cell.x * columns + cell.y;
    let n00 = unpack2x16unorm(nodes[2u * first + side]);
    let n01 = unpack2x16unorm(nodes[2u * (first + 1u) + side]);
    let n10 = unpack2x16unorm(nodes[2u * (first + columns) + side]);
    let n11 = unpack2x16unorm(nodes[2u * (first + columns + 1u) + side]);
    return mix(mix(n00, n01, fraction.y), mix(n10, n11, fraction.y), fraction.x);
}

// The share of the emitter `origin` sees past `tree`: rays to points of the emitter's disk, `LIGHT_RAYS` of them, up to
// `PENUMBRA_RAYS` when those disagree. 1 without tracing when the way to the light misses the tree's bounds grown by
// the emitter radius, which hold every ray's hits.
fn emitter_visibility(tree: u32, origin: vec3<f32>) -> f32 {
    if tree_word(tree, 0u).x == 0u { return 1.0; }
    let to_light = shadow_frame.light.xyz - origin;
    let distance = length(to_light);
    if distance < 1e-3 { return 1.0; }
    let radius = max(shadow_frame.light.w, 0.0);
    let axis = to_light / distance;
    let signs = select(vec3<f32>(-1.0), vec3<f32>(1.0), axis >= vec3<f32>(0.0));
    let inv = signs / max(abs(axis), vec3<f32>(1e-20));
    let low = bitcast<vec3<f32>>(tree_word(tree, 1u).xyz) - vec3<f32>(radius);
    let high = bitcast<vec3<f32>>(tree_word(tree, 2u).xyz) + vec3<f32>(radius);
    if !box_hit(origin, inv, low, high, distance) { return 1.0; }
    let light_x = basis_x(axis);
    let light_y = cross(axis, light_x);
    var visible = 0u;
    var rays = 0u;
    for (var i = 0u; i < PENUMBRA_RAYS; i++) {
        if i == LIGHT_RAYS && (visible == 0u || visible == LIGHT_RAYS) { break; }
        let s = sequence(i, LIGHT_ROTATION);
        let disk = sqrt(s.x) * vec2<f32>(cos(s.y), sin(s.y));
        let ray = shadow_frame.light.xyz + radius * (disk.x * light_x + disk.y * light_y) - origin;
        let span = length(ray);
        if !occluded(tree, origin, ray / span, span) { visible++; }
        rays++;
    }
    return f32(visible) / f32(rays);
}

// Ambient occlusion of the deforming spheres: the cosine-weighted solid angle each one subtends.
fn sphere_ambient(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let range = shadow_frame.eye.w;
    if distance(shadow_frame.bounds.xyz, p) > shadow_frame.bounds.w + range { return 1.0; }
    var visibility = 1.0;
    for (var k = 0u; k < shadow_frame.counts.x; k++) {
        let sphere = shadow_frame.spheres[k];
        let offset = sphere.xyz - p;
        let squared = dot(offset, offset);
        let distance = sqrt(squared);
        if distance > sphere.w + range { continue; }
        let facing = clamp(dot(n, offset) / max(distance, 1e-4), 0.0, 1.0);
        visibility *= 1.0 - facing * min(1.0, sphere.w * sphere.w / max(squared, 1e-4));
    }
    return visibility;
}

// Direct visibility from the rigid radial depth, for receivers without nodes: a fixed ring of taps over the emitter.
fn rigid_raster_direct(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let ray = p - shadow_frame.light.xyz;
    let distance = length(ray);
    if distance < 0.02 { return 1.0; }
    let direction = ray / distance;
    let bias = max(0.01, distance * 0.002) * (1.0 + 2.0 * (1.0 - abs(dot(n, direction))));
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(direction.y) > 0.9);
    let tangent = normalize(cross(helper, direction));
    let bitangent = cross(direction, tangent);
    let spread = min(0.18, shadow_frame.light.w / distance) * 0.5;
    let size = vec2<i32>(textureDimensions(raster_rigid));
    var visible = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let angle = f32(i) * 2.39996323;
        let radius = sqrt((f32(i) + 0.5) / 8.0) * spread;
        let texel = cube_texel(direction + radius * (tangent * cos(angle) + bitangent * sin(angle)), size);
        visible += select(0.0, 1.0, distance - bias <= textureLoad(raster_rigid, texel.xy, texel.z, 0).x);
    }
    return visible / 8.0;
}

// Whether `p` lies within the ambient occlusion range of the moved tree's bounds.
fn near_moved(p: vec3<f32>) -> bool {
    if tree_word(MOVED_TREE, 0u).x == 0u { return false; }
    let reach = vec3<f32>(shadow_frame.eye.w);
    let low = bitcast<vec3<f32>>(tree_word(MOVED_TREE, 1u).xyz) - reach;
    let high = bitcast<vec3<f32>>(tree_word(MOVED_TREE, 2u).xyz) + reach;
    return all(p >= low) && all(p <= high);
}

// Ambient visibility over the hemisphere of `n` with the bake's estimator: against the recently moved geometry, and
// against the rigid geometry too when `with_rigid` (a receiver without baked nodes).
fn traced_ambient(pixel: vec2<f32>, origin: vec3<f32>, n: vec3<f32>, with_rigid: bool) -> f32 {
    let tangent = basis_x(n);
    let bitangent = cross(n, tangent);
    let rotation = f32(mix_bits(u32(pixel.x) * 73856093u ^ u32(pixel.y) * 19349663u) >> 8u) / 16777216.0;
    let range = shadow_frame.eye.w;
    var open = 0u;
    for (var i = 0u; i < MOVED_AO_RAYS; i++) {
        let s = sequence(i, rotation);
        let disk = sqrt(s.x) * vec2<f32>(cos(s.y), sin(s.y));
        let direction = normalize(tangent * disk.x + bitangent * disk.y + n * sqrt(max(0.0, 1.0 - s.x)));
        if !occluded(MOVED_TREE, origin, direction, range)
            && !(with_rigid && occluded(RIGID_TREE, origin, direction, range)) {
            open++;
        }
    }
    return f32(open) / f32(MOVED_AO_RAYS);
}

// Direct and ambient visibility of the receiving point `p`, whose flat normal facing the eye is `n`, on primitive
// `primitive` of the draw.
fn room_visibility(p: vec3<f32>, n: vec3<f32>, primitive: u32, pixel: vec2<f32>) -> vec2<f32> {
    let kind = draw.indices.z;
    let origin = p + n * max(rigid_scale() * 0.00002, 1e-5);
    let moved = emitter_visibility(MOVED_TREE, origin);
    if kind == RECEIVER_DEFORMING {
        // Skinned and cloth receivers keep full ambient light.
        return vec2<f32>(rigid_raster_direct(p, n) * moved, 1.0);
    }
    let deforming = emitter_visibility(DEFORMING_TREE, origin);
    if kind == RECEIVER_MOVED {
        // Recently moved rigid geometry has no baked nodes: its ambient occlusion is traced until it settles.
        let ambient = traced_ambient(pixel, origin, n, true) * sphere_ambient(p, n);
        return vec2<f32>(rigid_raster_direct(p, n) * deforming * moved, ambient);
    }
    let rigid = baked(draw.indices.w + primitive, p, n);
    var ambient = rigid.y * sphere_ambient(p, n);
    if near_moved(p) {
        ambient *= traced_ambient(pixel, origin, n, false);
    }
    return vec2<f32>(rigid.x * deforming * moved, ambient);
}

// Shadow strengths fitted to the base room's desk in the fixed-camera lamp-on capture, in output RGB order.
const ROOM_SHADOW_STRENGTH: vec3<f32> = vec3<f32>(0.672, 0.590, 0.599);
const ROOM_DIRECT_WEIGHT: f32 = 0.78;
const ROOM_AMBIENT_WEIGHT: f32 = 0.55;

fn exposure(rgb: vec3<f32>) -> vec3<f32> {
    return round(saturate(rgb) * 255.0) / 255.0;
}

@fragment fn fs_room_shadows(input: PixelLitOutput, @builtin(primitive_index) primitive: u32) -> @location(0) vec4<f32> {
    let texel = __SAMPLE_SOURCE__;
    let lit = vec4<f32>(input.lit_position, 1.0);
    let p = vec3<f32>(dot(draw.lit_to_world[0], lit), dot(draw.lit_to_world[1], lit), dot(draw.lit_to_world[2], lit));
    // Derivatives before any branch: the flat normal of the receiving triangle, turned toward the eye.
    let face = cross(dpdx(p), dpdy(p));
    let normal = vec4<f32>(normalize(input.normal.xyz), input.normal.w);
    let light = direct_light(input.lit_position, normal, input.light_position, frame.lights[draw.indices.y].rgba);
    let global = input.global_multiplier != 0u;
    let full = texel * source_diffuse(light, draw.ambient.xyz, input.color, global);
    if draw.indices.z == 0u {
        return full;
    }
    let to_eye = shadow_frame.eye.xyz - p;
    var n = select(normalize(to_eye), normalize(face), dot(face, face) > 1e-20);
    n = select(n, -n, dot(n, to_eye) < 0.0);
    let visibility = room_visibility(p, n, primitive, input.position.xy);
    if all(visibility == vec2<f32>(1.0)) {
        return full;
    }
    // Separate the two light contributions after applying the source's clamp and texture modulation.
    let ambient = exposure(texel.rgb * source_diffuse(vec4<f32>(0.0), draw.ambient.xyz, input.color, global).rgb);
    let extra = exposure(texel.rgb * source_diffuse(vec4<f32>(0.0), draw.material_extra.xyz, input.color, global).rgb);
    let direct_loss = max(exposure(full.rgb) - ambient, vec3<f32>(0.0)) * (ROOM_DIRECT_WEIGHT * (1.0 - visibility.x));
    let ambient_loss = max(ambient - extra, vec3<f32>(0.0)) * (ROOM_AMBIENT_WEIGHT * (1.0 - visibility.y));
    return vec4<f32>(exposure(full.rgb) - ROOM_SHADOW_STRENGTH * (direct_loss + ambient_loss), full.a);
}
