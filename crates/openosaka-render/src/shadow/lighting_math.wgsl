// Pure functions the shadow shaders share: no bindings, so the scene's shader includes them as well as the lighting
// comparison's.

// The texel and face of a radial cube map of `size` texels per face that `direction` points at.
fn cube_texel(direction: vec3f, size: vec2i) -> vec3i {
    let a = abs(direction);
    var face: i32;
    var uv: vec2f;
    var major: f32;
    if a.x >= a.y && a.x >= a.z {
        major = a.x;
        if direction.x >= 0.0 { face = 0; uv = vec2f(-direction.z, direction.y); }
        else { face = 1; uv = vec2f(direction.z, direction.y); }
    } else if a.y >= a.z {
        major = a.y;
        if direction.y >= 0.0 { face = 2; uv = vec2f(direction.x, -direction.z); }
        else { face = 3; uv = vec2f(direction.x, direction.z); }
    } else {
        major = a.z;
        if direction.z >= 0.0 { face = 4; uv = vec2f(direction.x, direction.y); }
        else { face = 5; uv = vec2f(-direction.x, direction.y); }
    }
    let xy = vec2f(uv.x / major, -uv.y / major) * 0.5 + vec2f(0.5);
    return vec3i(clamp(vec2i(xy * vec2f(size)), vec2i(0), size - vec2i(1)), face);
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
