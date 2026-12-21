// Pure functions of the lighting comparison's ray tests, after the shadow depth maps' own (`shadow/depth.wgsl`).

fn cube_texel(direction: vec3f, size: vec2i) -> vec3i {
    let projection = cube_projection(direction);
    return vec3i(clamp(vec2i(projection.xy * vec2f(size)), vec2i(0), size - vec2i(1)), i32(projection.w));
}

// A 32-bit integer hash (PCG output permutation): decorrelates ray rotations of neighbouring nodes and pixels.
fn mix_bits(x: u32) -> u32 {
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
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
