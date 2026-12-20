// Two entries per rigid triangle: its first node, its texels along the two edges leaving its grid corner, and that
// corner; then its unit face normal. Nodes sit at the texel corners, (texels + 1) per edge, and those past the far
// edge are folded back onto it.
@group(2) @binding(0) var<storage, read> node_table: array<vec4u>;
@group(2) @binding(1) var<storage, read> rigid_vertices: array<vec4f>;
@group(2) @binding(2) var<storage, read> node_owner: array<u32>;
// Two words per node, for the front then the back side of its triangle: direct and ambient visibility, unorm16x2.
@group(2) @binding(3) var<storage, read_write> nodes: array<u32>;
@group(2) @binding(4) var<uniform> occluders: Occluders;
// The deforming geometry's distance from the main light through `occluders.deforming_view`.
@group(2) @binding(5) var deforming_map: texture_2d<f32>;
// Rigid radial depth around the main light, for receivers that have no nodes.
@group(3) @binding(0) var raster_rigid: texture_2d_array<f32>;
// Radial depth of the rigid geometry that moved recently, drawn every frame when `occluders.deforming.z` is 1.
@group(3) @binding(1) var raster_moved: texture_2d_array<f32>;

struct Occluders {
    // x: the number of spheres.
    count: vec4u,
    // A sphere around all of them, to skip receivers none can reach.
    bounds: vec4f,
    // Deforming geometry as spheres, for contact occlusion: centre and radius.
    spheres: array<vec4f, 32>,
    // World to clip rows of the frustum `deforming_map` was drawn through.
    deforming_view: array<vec4f, 4>,
    // x: map texels per radian near the frustum's axis; y: 1 when there is deforming geometry; z: 1 when there is
    // recently moved rigid geometry in `raster_moved`.
    deforming: vec4f,
}

const BAKE_RAYS: u32 = 64u;
// Rays per pixel of the ambient occlusion traced on every frame near recently moved rigid geometry, which has no baked
// nodes; the bake's estimator, with fewer rays.
const MOVED_AO_RAYS: u32 = 32u;

// A 32-bit integer hash (PCG output permutation): decorrelates ray rotations of neighbouring nodes.
fn mix_bits(x: u32) -> u32 {
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn face_of(triangle: u32) -> vec3f {
    return bitcast<vec3f>(node_table[2u * triangle + 1u].xyz);
}

@compute @workgroup_size(64)
fn bake(@builtin(global_invocation_id) id: vec3u, @builtin(num_workgroups) groups: vec3u) {
    let node = id.y * groups.x * 64u + id.x;
    if node >= arrayLength(&node_owner) { return; }
    let triangle = node_owner[node];
    let grid = node_table[2u * triangle];
    let local = node - grid.x;
    let columns = grid.z + 1u;
    var uv = vec2f(f32(local / columns) / f32(grid.y), f32(local % columns) / f32(grid.z));
    if uv.x + uv.y > 1.0 { uv /= uv.x + uv.y; }
    let a = rigid_vertices[3u * triangle + grid.w].xyz;
    let b = rigid_vertices[3u * triangle + (grid.w + 1u) % 3u].xyz;
    let c = rigid_vertices[3u * triangle + (grid.w + 2u) % 3u].xyz;
    let p = a * (1.0 - uv.x - uv.y) + b * uv.x + c * uv.y;
    let rotation = f32(mix_bits(node) >> 8u) / 16777216.0;
    let bias = max(rigid_scale() * 0.00002, 1e-5);
    let ao_range = lab.eye.w;
    for (var side = 0u; side < 2u; side++) {
        let n = select(face_of(triangle), -face_of(triangle), side == 1u);
        let origin = p + n * bias;
        let to_light = lab.light.xyz - origin;
        let light_axis = select(n, normalize(to_light), dot(to_light, to_light) > 1e-20);
        let light_x = basis_x(light_axis);
        let light_y = cross(light_axis, light_x);
        let tangent = basis_x(n);
        let bitangent = cross(n, tangent);
        var direct = 0u;
        var ambient = 0u;
        for (var i = 0u; i < BAKE_RAYS; i++) {
            let s = sequence(i, rotation);
            let disk = sqrt(s.x) * vec2f(cos(s.y), sin(s.y));
            let emitter_sample = lab.light.xyz + max(lab.light.w, 0.0) * (disk.x * light_x + disk.y * light_y);
            let ray = emitter_sample - origin;
            let distance = length(ray);
            let limit = distance - bias;
            if distance <= bias || !occluded(0u, origin, ray / distance, limit) { direct++; }
            let direction = normalize(tangent * disk.x + bitangent * disk.y + n * sqrt(max(0.0, 1.0 - s.x)));
            if !occluded(0u, origin, direction, ao_range) { ambient++; }
        }
        nodes[2u * node + side] = pack2x16unorm(vec2f(f32(direct), f32(ambient)) / f32(BAKE_RAYS));
    }
}

// Bilinear direct and ambient visibility from the four nodes around the pixel's point on its rigid triangle.
fn baked(pixel: vec2i, toward: vec3f) -> vec2f {
    let surface_id = textureLoad(surfaces, pixel, 0).xy;
    let triangle = surface_id.x - 1u;
    let grid = node_table[2u * triangle];
    let side = select(0u, 1u, dot(face_of(triangle), toward) < 0.0);
    let weights = unpack2x16unorm(surface_id.y);
    var weight = array<f32, 3>(1.0 - weights.x - weights.y, weights.x, weights.y);
    let at = vec2f(weight[(grid.w + 1u) % 3u], weight[(grid.w + 2u) % 3u]) * vec2f(grid.yz);
    let cell = min(vec2u(max(at, vec2f(0.0))), grid.yz - 1u);
    let fraction = clamp(at - vec2f(cell), vec2f(0.0), vec2f(1.0));
    let columns = grid.z + 1u;
    let first = grid.x + cell.x * columns + cell.y;
    let n00 = unpack2x16unorm(nodes[2u * first + side]);
    let n01 = unpack2x16unorm(nodes[2u * (first + 1u) + side]);
    let n10 = unpack2x16unorm(nodes[2u * (first + columns) + side]);
    let n11 = unpack2x16unorm(nodes[2u * (first + columns + 1u) + side]);
    return mix(mix(n00, n01, fraction.y), mix(n10, n11, fraction.y), fraction.x);
}

fn deforming_depth_at(texel: vec2f) -> f32 {
    let size = vec2i(textureDimensions(deforming_map));
    return textureLoad(deforming_map, clamp(vec2i(texel), vec2i(0), size - vec2i(1)), 0).x;
}

// Soft shadow of the deforming geometry: a blocker search over the emitter's footprint in the fitted map, then a
// filter as wide as the penumbra that blocker distance gives.
fn deforming_shadow(p: vec3f) -> f32 {
    if occluders.deforming.y == 0.0 { return 1.0; }
    let world = vec4f(p, 1.0);
    let clip = vec4f(dot(occluders.deforming_view[0], world), dot(occluders.deforming_view[1], world),
                     dot(occluders.deforming_view[2], world), dot(occluders.deforming_view[3], world));
    if clip.w <= 0.0 { return 1.0; }
    let ndc = clip.xy / clip.w;
    if any(abs(ndc) > vec2f(1.0)) { return 1.0; }
    let size = vec2f(textureDimensions(deforming_map));
    let texel = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * size;
    let distance = length(p - lab.light.xyz);
    let bias = max(0.5, distance * 0.004);
    let per_radian = occluders.deforming.x;
    let search = max(lab.light.w / distance * per_radian, 1.0);
    var blockers = 0.0;
    var sum = 0.0;
    for (var i = 0u; i < 12u; i++) {
        let angle = f32(i) * 2.39996323;
        let offset = sqrt((f32(i) + 0.5) / 12.0) * search * vec2f(cos(angle), sin(angle));
        let depth = deforming_depth_at(texel + offset);
        if depth < distance - bias {
            sum += depth;
            blockers += 1.0;
        }
    }
    if blockers == 0.0 { return 1.0; }
    let blocker = sum / blockers;
    let penumbra = max(lab.light.w * (distance - blocker) / (blocker * distance) * per_radian, 1.0);
    var lit = 0.0;
    for (var i = 0u; i < 16u; i++) {
        let angle = f32(i) * 2.39996323 + 0.7;
        let offset = sqrt((f32(i) + 0.5) / 16.0) * penumbra * vec2f(cos(angle), sin(angle));
        lit += select(0.0, 1.0, deforming_depth_at(texel + offset) >= distance - bias);
    }
    return lit / 16.0;
}

// Ambient occlusion of the deforming spheres: the cosine-weighted solid angle each one subtends.
fn sphere_ambient(p: vec3f, n: vec3f) -> f32 {
    if distance(occluders.bounds.xyz, p) > occluders.bounds.w + lab.eye.w { return 1.0; }
    var visibility = 1.0;
    for (var k = 0u; k < occluders.count.x; k++) {
        let sphere = occluders.spheres[k];
        let offset = sphere.xyz - p;
        let squared = dot(offset, offset);
        let distance = sqrt(squared);
        if distance > sphere.w + lab.eye.w { continue; }
        let facing = clamp(dot(n, offset) / max(distance, 1e-4), 0.0, 1.0);
        visibility *= 1.0 - facing * min(1.0, sphere.w * sphere.w / max(squared, 1e-4));
    }
    return visibility;
}

// Direct visibility from radial depth around the light: a fixed ring of taps over the emitter.
fn raster_direct(faces: texture_2d_array<f32>, p: vec3f, n: vec3f) -> f32 {
    let ray = p - lab.light.xyz;
    let distance = length(ray);
    if distance < 0.02 { return 1.0; }
    let direction = ray / distance;
    let bias = max(0.01, distance * 0.002) * (1.0 + 2.0 * (1.0 - abs(dot(n, direction))));
    let helper = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(direction.y) > 0.9);
    let tangent = normalize(cross(helper, direction));
    let bitangent = cross(direction, tangent);
    let spread = min(0.18, lab.light.w / distance) * 0.5;
    let size = vec2i(textureDimensions(faces));
    var visible = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let angle = f32(i) * 2.39996323;
        let radius = sqrt((f32(i) + 0.5) / 8.0) * spread;
        let texel = cube_texel(direction + radius * (tangent * cos(angle) + bitangent * sin(angle)), size);
        visible += select(0.0, 1.0, distance - bias <= textureLoad(faces, texel.xy, texel.z, 0).x);
    }
    return visible / 8.0;
}

// The shadow of the rigid geometry that moved recently; 1 when there is none.
fn moved_shadow(p: vec3f, n: vec3f) -> f32 {
    if occluders.deforming.z == 0.0 { return 1.0; }
    return raster_direct(raster_moved, p, n);
}

// Whether `p` lies within the ambient occlusion range of the recently moved geometry's bounds (the root of tree 1).
fn near_moved(p: vec3f) -> bool {
    if occluders.deforming.z == 0.0 || tree_word(1u, 0u).x == 0u { return false; }
    let reach = vec3f(lab.eye.w);
    let low = bitcast<vec3f>(tree_word(1u, 1u).xyz) - reach;
    let high = bitcast<vec3f>(tree_word(1u, 2u).xyz) + reach;
    return all(p >= low) && all(p <= high);
}

// Ambient visibility over the hemisphere of `n` with the bake's rays: against the recently moved geometry, and against
// the rigid geometry too when `with_rigid` (a receiver that has no baked nodes).
fn traced_ambient(pixel: vec2i, p: vec3f, n: vec3f, with_rigid: bool) -> f32 {
    let origin = p + n * max(rigid_scale() * 0.00002, 1e-5);
    let tangent = basis_x(n);
    let bitangent = cross(n, tangent);
    let rotation = f32(mix_bits(u32(pixel.x) * 73856093u ^ u32(pixel.y) * 19349663u) >> 8u) / 16777216.0;
    let range = lab.eye.w;
    var open = 0u;
    for (var i = 0u; i < MOVED_AO_RAYS; i++) {
        let s = sequence(i, rotation);
        let disk = sqrt(s.x) * vec2f(cos(s.y), sin(s.y));
        let direction = normalize(tangent * disk.x + bitangent * disk.y + n * sqrt(max(0.0, 1.0 - s.x)));
        if !occluded(1u, origin, direction, range) && !(with_rigid && occluded(0u, origin, direction, range)) {
            open++;
        }
    }
    return f32(open) / f32(MOVED_AO_RAYS);
}

@fragment
fn hybrid(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let point = surface(pixel);
    if point.w == 0.0 { return vec4f(1.0, 1.0, 0.0, 1.0); }
    let n = normal_at(point.w);
    let moved = moved_shadow(point.xyz, n);
    if deforming(point.w) {
        let direct = raster_direct(raster_rigid, point.xyz, n) * moved;
        // Skinned and cloth receivers keep full ambient light; recently moved rigid geometry has no baked nodes, so
        // its ambient occlusion is traced on every frame until it settles and is baked.
        if textureLoad(surfaces, pixel, 0).y == 0u { return vec4f(direct, 1.0, 1.0, 1.0); }
        let ambient = traced_ambient(pixel, point.xyz, n, true) * sphere_ambient(point.xyz, n);
        return vec4f(direct, ambient, 1.0, 1.0);
    }
    let rigid = baked(pixel, n);
    var ambient = rigid.y * sphere_ambient(point.xyz, n);
    if near_moved(point.xyz) {
        ambient *= traced_ambient(pixel, point.xyz, n, false);
    }
    return vec4f(rigid.x * deforming_shadow(point.xyz) * moved, ambient, 1.0, 1.0);
}
