@group(1) @binding(0) var<storage, read> rigid_tree: array<vec4u>;
@group(1) @binding(1) var<storage, read> moving_tree: array<vec4u>;

fn tree_word(tree: u32, index: u32) -> vec4u {
    if tree == 0u { return rigid_tree[index]; }
    return moving_tree[index];
}

fn box_hit(origin: vec3f, inv: vec3f, low: vec3f, high: vec3f, limit: f32) -> bool {
    let a = (low - origin) * inv;
    let b = (high - origin) * inv;
    let near = min(a, b);
    let far = max(a, b);
    return max(max(near.x, near.y), max(near.z, 0.0)) <= min(min(far.x, far.y), min(far.z, limit));
}

fn triangle_hit(origin: vec3f, direction: vec3f, a: vec3f, b: vec3f, c: vec3f, limit: f32) -> f32 {
    let e1 = b - a;
    let e2 = c - a;
    let h = cross(direction, e2);
    let det = dot(e1, h);
    if abs(det) < 1e-12 { return limit; }
    let inv_det = 1.0 / det;
    let s = origin - a;
    let u = dot(s, h) * inv_det;
    if u < 0.0 || u > 1.0 { return limit; }
    let q = cross(s, e1);
    let v = dot(direction, q) * inv_det;
    if v < 0.0 || u + v > 1.0 { return limit; }
    let distance = dot(e2, q) * inv_det;
    if distance > 0.0 && distance < limit { return distance; }
    return limit;
}

// Preorder nodes store an escape index, so traversal needs no stack and is bounded by node count.
fn trace_tree(tree: u32, origin: vec3f, direction: vec3f, max_distance: f32) -> f32 {
    let node_count = tree_word(tree, 0u).x;
    let signs = select(vec3f(-1.0), vec3f(1.0), direction >= vec3f(0.0));
    let inv = signs / max(abs(direction), vec3f(1e-20));
    var closest = max_distance;
    var node = 0u;
    loop {
        if node >= node_count { break; }
        let low = tree_word(tree, 1u + 2u * node);
        let high = tree_word(tree, 2u + 2u * node);
        if !box_hit(origin, inv, bitcast<vec3f>(low.xyz), bitcast<vec3f>(high.xyz), closest) {
            node = low.w;
            continue;
        }
        let packed = high.w;
        let count = packed >> 29u;
        let start = packed & 0x1fffffffu;
        for (var i = 0u; i < count; i++) {
            let base = 1u + 2u * node_count + 3u * (start + i);
            closest = triangle_hit(origin, direction, bitcast<vec3f>(tree_word(tree, base).xyz), bitcast<vec3f>(tree_word(tree, base + 1u).xyz), bitcast<vec3f>(tree_word(tree, base + 2u).xyz), closest);
        }
        node++;
    }
    return closest;
}

// Visibility needs any hit before the limit, so traversal stops at the first one instead of seeking the closest.
fn occluded(tree: u32, origin: vec3f, direction: vec3f, limit: f32) -> bool {
    let node_count = tree_word(tree, 0u).x;
    let signs = select(vec3f(-1.0), vec3f(1.0), direction >= vec3f(0.0));
    let inv = signs / max(abs(direction), vec3f(1e-20));
    var node = 0u;
    loop {
        if node >= node_count { break; }
        let low = tree_word(tree, 1u + 2u * node);
        let high = tree_word(tree, 2u + 2u * node);
        if !box_hit(origin, inv, bitcast<vec3f>(low.xyz), bitcast<vec3f>(high.xyz), limit) {
            node = low.w;
            continue;
        }
        let packed = high.w;
        let count = packed >> 29u;
        let start = packed & 0x1fffffffu;
        for (var i = 0u; i < count; i++) {
            let base = 1u + 2u * node_count + 3u * (start + i);
            if triangle_hit(origin, direction, bitcast<vec3f>(tree_word(tree, base).xyz), bitcast<vec3f>(tree_word(tree, base + 1u).xyz), bitcast<vec3f>(tree_word(tree, base + 2u).xyz), limit) < limit {
                return true;
            }
        }
        node++;
    }
    return false;
}

fn trace(origin: vec3f, direction: vec3f, limit: f32) -> f32 {
    let rigid = trace_tree(0u, origin, direction, limit);
    return trace_tree(1u, origin, direction, rigid);
}

fn scene_scale() -> f32 {
    var low = vec3f(1e30);
    var high = vec3f(-1e30);
    var has_bounds = false;
    for (var tree = 0u; tree < 2u; tree++) {
        if tree_word(tree, 0u).x != 0u {
            low = min(low, bitcast<vec3f>(tree_word(tree, 1u).xyz));
            high = max(high, bitcast<vec3f>(tree_word(tree, 2u).xyz));
            has_bounds = true;
        }
    }
    if !has_bounds { return 1.0; }
    return max(length(high - low), 1e-3);
}

// The diagonal of the rigid tree's bounds: the bake's ray bias follows the room, whichever geometry moves.
fn rigid_scale() -> f32 {
    if tree_word(0u, 0u).x == 0u { return 1.0; }
    return max(length(bitcast<vec3f>(tree_word(0u, 2u).xyz) - bitcast<vec3f>(tree_word(0u, 1u).xyz)), 1e-3);
}

fn basis_x(n: vec3f) -> vec3f {
    let helper = select(vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0), abs(n.z) > 0.9);
    return normalize(cross(helper, n));
}

fn sequence(index: u32, rotation: f32) -> vec2f {
    let radius = fract(f32(reverseBits(index + 1u)) * 2.3283064365386963e-10 + rotation);
    let angle = 6.28318530718 * fract(f32(index) * 0.61803398875 + rotation);
    return vec2f(radius, angle);
}

fn visibility(pixel: vec2i, reference: bool) -> vec4f {
    let position = surface(pixel);
    if position.w == 0.0 { return vec4f(1.0, 1.0, 0.0, 1.0); }
    let p = position.xyz;
    let n = normal_at(position.w);
    let scale = scene_scale();
    let bias = max(scale * 0.00002, 1e-5);
    let ao_range = lab.eye.w;
    let origin = p + n * bias;
    let to_light = lab.light.xyz - origin;
    let light_axis = select(n, normalize(to_light), dot(to_light, to_light) > 1e-20);
    let light_x = basis_x(light_axis);
    let light_y = cross(light_axis, light_x);
    let tangent = basis_x(n);
    let bitangent = cross(n, tangent);
    let rotation = fract(sin(dot(vec2f(pixel), vec2f(12.9898, 78.233))) * 43758.5453);
    var direct = 0.0;
    var ambient = 0.0;
    var near_blocker = false;
    var samples = select(4u, 64u, reference);
    var i = 0u;
    loop {
        if i >= samples { break; }
        let s = sequence(i, rotation);
        let disk = sqrt(s.x) * vec2f(cos(s.y), sin(s.y));
        let emitter_sample = lab.light.xyz + max(lab.light.w, 0.0) * (disk.x * light_x + disk.y * light_y);
        let ray = emitter_sample - origin;
        let distance = length(ray);
        if distance <= bias || trace(origin, ray / distance, distance - bias) >= distance - bias { direct += 1.0; }
        let ao_direction = normalize(tangent * disk.x + bitangent * disk.y + n * sqrt(max(0.0, 1.0 - s.x)));
        let ao_hit = trace(origin, ao_direction, ao_range);
        if ao_hit >= ao_range { ambient += 1.0; }
        if ao_hit < ao_range * 0.35 { near_blocker = true; }
        i++;
        if !reference && i == 4u && ((direct > 0.0 && direct < 4.0) || (ambient > 0.0 && ambient < 4.0) || near_blocker) {
            samples = 16u;
        }
    }
    return vec4f(direct / f32(samples), ambient / f32(samples), 1.0, 1.0);
}

@fragment
fn world_mask(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return visibility(vec2i(position.xy), false);
}

@fragment
fn world_reference(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return visibility(vec2i(position.xy), true);
}
