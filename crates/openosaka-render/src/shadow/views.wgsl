__SHADOW_FRAME__
@group(0) @binding(0) var<uniform> casters: ShadowFrame;

// The instance is the view. The clip depth over `w` is the depth the map stores, so the pass needs no fragment shader.
@vertex fn vs_view(@location(0) position: vec4f, @builtin(instance_index) index: u32) -> @builtin(position) vec4f {
    let p = vec4f(position.xyz, 1.0);
    let view = casters.views[index];
    let depth = dot(view.depth, p);
    return vec4f(dot(view.x, p), dot(view.y, p), view.fit.x * depth + view.fit.y, depth);
}
