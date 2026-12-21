@group(1) @binding(0) var<storage, read> rigid_tree: array<vec4u>;
@group(1) @binding(1) var<storage, read> moving_tree: array<vec4u>;

fn tree_word(tree: u32, index: u32) -> vec4u {
    if tree == 0u { return rigid_tree[index]; }
    return moving_tree[index];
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

fn visibility(pixel: vec2i, reference: bool) -> vec4f {
    let position = surface(pixel);
    if position.w == 0.0 { return vec4f(1.0, 1.0, 0.0, 1.0); }
    let p = position.xyz;
    let n = normal_at(position.w);
    let scale = scene_scale();
    let bias = max(scale * 0.00002, 1e-5);
    let ao_range = frame.eye.w;
    let origin = p + n * bias;
    let to_light = frame.light.xyz - origin;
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
        let emitter_sample = frame.light.xyz + max(frame.light.w, 0.0) * (disk.x * light_x + disk.y * light_y);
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
