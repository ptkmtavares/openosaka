// Ray tests against a preorder bounding volume tree laid out by `TreeBuilder`. Each shader that includes this file
// defines `tree_word(tree, index)`, which reads word `index` of the tree it numbers `tree`; tree 0 is the rigid geometry.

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

// The diagonal of the rigid tree's bounds: the ray bias follows the room, whichever geometry moves.
fn rigid_scale() -> f32 {
    if tree_word(0u, 0u).x == 0u { return 1.0; }
    return max(length(bitcast<vec3f>(tree_word(0u, 2u).xyz) - bitcast<vec3f>(tree_word(0u, 1u).xyz)), 1e-3);
}
