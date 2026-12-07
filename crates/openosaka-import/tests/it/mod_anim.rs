//! Mod animations (`modpack::convert_animation`): a GLB with standard `translation`/`rotation`/`scale`
//! channels becomes `OPENOSAKA_scalar_tracks`. Every curve is sampled through the runtime's own evaluator
//! (`openosaka_core::curve::CachedCurve` over the decoded `ClipGroup`, rotations composed by `openosaka_core::math::local_matrix`);
//! only the glTF side (slerp of the input keys) is written here. The input builder lives in `support/mod_anim.rs`;
//! the tests are by concern in the child modules.
mod conversion;
mod refusal;
