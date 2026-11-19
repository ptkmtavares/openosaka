//! Mod models: `modpack::convert_model` turns a glTF/GLB into the GLB the runtime reads
//! and proves it with the runtime's own `decode_glb_model` + `validate_model`. The input glTF files are built here (the
//! builder below); the tests are by concern in the child modules.
mod cloth;
mod files;
mod garments;
mod hostile;
mod normalisation;
mod physics;
