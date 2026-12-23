// The lighting comparison's radial depth: the distance from the light to each fragment, drawn into a face of the cube
// around it.

// The light's position and the face's number.
struct Face {
    light: vec4f,
    index: vec4f,
}
@group(0) @binding(0) var<uniform> face: Face;

fn face_space(d: vec3f) -> vec3f {
    var p: vec3f;
    switch u32(face.index.x) {
        case 0u: { p = vec3f(-d.z, d.y, d.x); }
        case 1u: { p = vec3f(d.z, d.y, -d.x); }
        case 2u: { p = vec3f(d.x, -d.z, d.y); }
        case 3u: { p = vec3f(d.x, d.z, -d.y); }
        case 4u: { p = vec3f(d.x, d.y, d.z); }
        default: { p = vec3f(-d.x, d.y, -d.z); }
    }
    return p;
}

struct VertexOut {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
}

@vertex fn vs_depth(@location(0) position: vec4f) -> VertexOut {
    let p = face_space(position.xyz - face.light.xyz);
    var out: VertexOut;
    out.clip = vec4f(p.xy, p.z - 0.01, p.z);
    out.world = position.xyz;
    return out;
}

@fragment fn fs_depth(in: VertexOut) -> @location(0) f32 {
    return length(in.world - face.light.xyz);
}
