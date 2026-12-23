/// The comparison's pure functions, then its bindings and screen-space helpers.
pub(crate) fn common_shader() -> String {
    format!("{}\n{}", include_str!("math.wgsl"), include_str!("common.wgsl"))
}

/// The ray tests against the trees, for shaders that define `tree_word`.
pub(crate) const TRACE_SHADER: &str = include_str!("trace.wgsl");
pub(crate) const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
