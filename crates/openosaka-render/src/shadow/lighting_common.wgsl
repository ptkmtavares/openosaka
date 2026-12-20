struct Frame {
    camera: array<vec4f, 4>,
    eye: vec4f,
    light: vec4f,
    image: vec4f,
}

@group(0) @binding(0) var<uniform> lab: Frame;
@group(0) @binding(1) var positions: texture_2d<f32>;
// x: rigid triangle index + 1, or 0 on deforming geometry and the background; y: its barycentrics as unorm16x2, or 1 on
// recently moved rigid geometry.
@group(0) @binding(2) var surfaces: texture_2d<u32>;

@vertex fn fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

fn inside(pixel: vec2i) -> bool {
    return all(pixel >= vec2i(0)) && all(pixel < vec2i(textureDimensions(positions)));
}

fn surface(pixel: vec2i) -> vec4f {
    if !inside(pixel) {
        return vec4f(0.0);
    }
    return textureLoad(positions, pixel, 0);
}

fn derivative(pixel: vec2i, step: vec2i, p: vec3f) -> vec3f {
    let forward = surface(pixel + step);
    let back = surface(pixel - step);
    let a = forward.xyz - p;
    let b = p - back.xyz;
    if forward.w != 0.0 && (back.w == 0.0 || dot(a, a) < dot(b, b)) {
        return a;
    }
    return select(vec3f(0.0), b, back.w != 0.0);
}

fn oct_fold(p: vec2f) -> vec2f {
    return (vec2f(1.0) - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
}

fn encode_normal(n: vec3f) -> f32 {
    let o = n.xy / dot(abs(n), vec3f(1.0));
    let uv = select(o, oct_fold(o), n.z < 0.0) * 0.5 + 0.5;
    let bits = vec2u(round(uv * 2047.0));
    // A float exactly holds both 11-bit coordinates. Reserve zero for pixels without a receiver.
    return f32(1u + (bits.x | (bits.y << 11u)));
}

// The position pass stores the packed normal negated on deforming geometry.
fn deforming(packed: f32) -> bool {
    return packed < 0.0;
}

fn normal_at(packed: f32) -> vec3f {
    let bits = u32(abs(packed)) - 1u;
    let o = vec2f(f32(bits & 2047u), f32(bits >> 11u)) * (2.0 / 2047.0) - 1.0;
    let z = 1.0 - abs(o.x) - abs(o.y);
    return normalize(vec3f(select(o, oct_fold(o), z < 0.0), z));
}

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

// Screen-space horizon occlusion within `lab.eye.w`. With `deforming_only`, only deforming pixels occlude.
fn contact_visibility(pixel: vec2i, p: vec3f, n: vec3f, deforming_only: bool) -> f32 {
    let world_radius = lab.eye.w;
    let units_per_pixel = max(0.2,
        min(length(derivative(pixel, vec2i(1, 0), p)), length(derivative(pixel, vec2i(0, 1), p))));
    let pixel_radius = clamp(world_radius / units_per_pixel, 4.0, 40.0);
    var total = 0u;
    for (var direction = 0u; direction < 8u; direction++) {
        let angle = f32(direction) * 0.78539816;
        let axis = vec2f(cos(angle), sin(angle));
        var mask = 0u;
        for (var step = 1u; step <= 5u; step++) {
            let q = surface(pixel + vec2i(round(axis * (pixel_radius * f32(step) / 5.0))));
            if q.w == 0.0 || (deforming_only && !deforming(q.w)) { continue; }
            let front = q.xyz - p;
            let d = length(front);
            if d < 0.15 || d > world_radius { continue; }
            // Occupy only the interval from the visible sample to a point just behind it in camera space.
            let back = front + normalize(q.xyz - lab.eye.xyz) * 2.0;
            let a = saturate(dot(front, n) / d);
            let b = saturate(dot(normalize(back), n));
            let high = max(a, b);
            if high < 0.15 { continue; }
            let low = min(a, b);
            let first = u32(floor(low * low * 7.999));
            let last = u32(floor(high * high * 7.999));
            mask |= ((1u << (last + 1u)) - 1u) & ~((1u << first) - 1u);
        }
        total += countOneBits(mask);
    }
    return 1.0 - f32(total) / 64.0;
}

struct CameraVertex {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) @interpolate(flat) deforming: u32,
    @location(2) @interpolate(flat) triangle: u32,
    // Weights of the triangle's second and third vertices.
    @location(3) barycentric: vec2f,
}

struct CameraTargets {
    @location(0) position: vec4f,
    @location(1) surface: vec2u,
}

// Deforming geometry is drawn as instance 1 and recently moved rigid geometry as instance 2; both are receivers without
// baked nodes. Every stream is an unindexed triangle list.
@vertex fn world_in_camera(@location(0) world: vec4f, @builtin(instance_index) instance: u32,
                           @builtin(vertex_index) vertex: u32) -> CameraVertex {
    var clip = vec4f(dot(lab.camera[0], world), dot(lab.camera[1], world),
                     dot(lab.camera[2], world), dot(lab.camera[3], world));
    clip = vec4f(clip.xy * lab.image.xy + lab.image.zw * clip.w, clip.zw);
    let corner = vertex % 3u;
    return CameraVertex(clip, world.xyz, instance, vertex / 3u, vec2f(f32(corner == 1u), f32(corner == 2u)));
}

@fragment fn write_world(input: CameraVertex) -> CameraTargets {
    let eye = normalize(lab.eye.xyz - input.world);
    let area = cross(dpdx(input.world), dpdy(input.world));
    let squared = dot(area, area);
    let unit = select(eye, area * inverseSqrt(max(squared, 1e-20)), squared > 1e-20);
    let normal = select(unit, -unit, dot(unit, eye) < 0.0);
    let packed = encode_normal(normal);
    let surface = select(vec2u(input.triangle + 1u, pack2x16unorm(saturate(input.barycentric))),
                         vec2u(0u, u32(input.deforming == 2u)), input.deforming != 0u);
    return CameraTargets(vec4f(input.world, select(packed, -packed, input.deforming != 0u)), surface);
}
