// The deforming geometry's distance from the main light, seen from the light through a frustum fitted around it.
struct DeformingView {
    // World to clip rows.
    rows: array<vec4f, 4>,
    // xyz: the main light's position.
    light: vec4f,
}

@group(0) @binding(0) var<uniform> view: DeformingView;

struct DeformingVertex {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
}

@vertex fn deforming_vertex(@location(0) world: vec4f) -> DeformingVertex {
    let clip = vec4f(dot(view.rows[0], world), dot(view.rows[1], world), dot(view.rows[2], world),
                     dot(view.rows[3], world));
    return DeformingVertex(clip, world.xyz);
}

@fragment fn deforming_fragment(input: DeformingVertex) -> @location(0) vec4f {
    return vec4f(distance(input.world, view.light.xyz), 0.0, 0.0, 1.0);
}
