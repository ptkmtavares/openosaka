__SHADOW_FRAME__
@group(0) @binding(0) var<uniform> casters: ShadowFrame;

struct ViewOut {
    @builtin(position) clip: vec4f,
    @location(0) along: f32,
}

// The instance is the view.
@vertex fn vs_view(@location(0) position: vec4f, @builtin(instance_index) index: u32) -> ViewOut {
    let p = vec4f(position.xyz, 1.0);
    let view = casters.views[index];
    var out: ViewOut;
    out.clip = vec4f(dot(view.x, p), dot(view.y, p), ATLAS_NEAR, dot(view.depth, p));
    out.along = out.clip.w;
    return out;
}

// Reversed linear depth along the view, as the rigid atlas stores it.
@fragment fn fs_view(in: ViewOut) -> @builtin(frag_depth) f32 {
    return atlas_depth(in.along);
}
