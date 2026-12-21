// The lighting comparison's radial depth: the distance from the light to each fragment, drawn into a face of the
// shadow atlas's projection (`shadow/atlas.wgsl`).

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
