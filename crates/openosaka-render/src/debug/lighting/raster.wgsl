@group(1) @binding(0) var rigid_shadow: texture_2d_array<f32>;
@group(1) @binding(1) var moving_shadow: texture_2d_array<f32>;

fn shadow_depth(direction: vec3f) -> f32 {
    let texel = cube_texel(direction, vec2i(textureDimensions(rigid_shadow)));
    return min(textureLoad(rigid_shadow, texel.xy, texel.z, 0).x, textureLoad(moving_shadow, texel.xy, texel.z, 0).x);
}

fn direct_visibility(p: vec3f, n: vec3f) -> f32 {
    let ray = p - frame.light.xyz;
    let distance = length(ray);
    if distance < 0.02 { return 1.0; }
    let direction = ray / distance;
    let bias = max(0.01, distance * 0.002) * (1.0 + 2.0 * (1.0 - abs(dot(n, direction))));
    let helper = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(direction.y) > 0.9);
    let tangent = normalize(cross(helper, direction));
    let bitangent = cross(direction, tangent);
    let search = min(0.18, frame.light.w / distance);
    var blockers = 0.0;
    var sum = 0.0;
    for (var i = 0u; i < 9u; i++) {
        let angle = f32(i) * 2.39996323;
        let radius = sqrt(f32(i) / 8.0) * search;
        let depth = shadow_depth(direction + radius * (tangent * cos(angle) + bitangent * sin(angle)));
        if depth < distance - bias {
            sum += depth;
            blockers += 1.0;
        }
    }
    let blocker = select(distance, sum / max(blockers, 1.0), blockers > 0.0);
    let penumbra = min(0.18, frame.light.w * max(distance - blocker, 0.0) / max(blocker * distance, 0.001));
    var visible = 0.0;
    for (var i = 0u; i < 16u; i++) {
        let angle = f32(i) * 2.39996323;
        let radius = sqrt((f32(i) + 0.5) / 16.0);
        let offset = (tangent * cos(angle) + bitangent * sin(angle)) * radius * max(penumbra, 0.003);
        let depth = shadow_depth(direction + offset);
        visible += select(0.0, 1.0, distance - bias <= depth);
    }
    return visible / 16.0;
}

@fragment fn raster_mask(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let point = surface(pixel);
    if point.w == 0.0 { return vec4f(1.0, 1.0, 0.0, 1.0); }
    let n = normal_at(point.w);
    return vec4f(direct_visibility(point.xyz, n), contact_visibility(pixel, point.xyz, n, false), 1.0, 1.0);
}
