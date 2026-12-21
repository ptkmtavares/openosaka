// The light's position, the face's number, and the rectangle of the face that the tile holds: its centre and then the
// scale that takes it to the tile's edges, in `x / z` and `y / z` of the face.
struct Face {
    light: vec4f,
    index: vec4f,
    crop: vec4f,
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

struct AtlasOut {
    @builtin(position) clip: vec4f,
    @location(0) along: f32,
}

@vertex fn vs_atlas(@location(0) position: vec4f) -> AtlasOut {
    let p = face_space(position.xyz - face.light.xyz);
    // The clip depth only clips against the near distance; the fragment writes the depth.
    var out: AtlasOut;
    out.clip = vec4f((p.xy - face.crop.xy * p.z) * face.crop.zw, ATLAS_NEAR, p.z);
    out.along = p.z;
    return out;
}

@fragment fn fs_atlas(in: AtlasOut) -> @builtin(frag_depth) f32 {
    return atlas_depth(in.along);
}
