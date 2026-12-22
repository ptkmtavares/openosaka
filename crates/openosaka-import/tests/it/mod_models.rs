//! Mod models: `modpack::convert_model` turns a glTF/GLB into the GLB the runtime reads
//! and proves it with the runtime's own `decode_glb_model` + `validate_model`. The input builder lives in
//! `support/mod_models.rs`; the tests are by concern in the child modules.
mod cloth;
mod files;
mod garments;
mod hostile;
mod lights;
mod neighbours;
mod normalisation;
mod physics;
