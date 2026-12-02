//! Imported game content: decoded models, animations, textures, sounds, and the store that loads them, plus the keyed
//! item states of a save (`save`) and the native profile codec (`native_save`).

/// Scalar animation tracks and clip groups decoded from GLB animation data.
pub mod anim;
pub mod contract;
pub mod cue;
/// Error type shared by content loading.
pub mod error;
mod layers;
/// Decoded model assets: nodes, transforms, materials, geometry, and meshes.
pub mod model;
/// Versioned mod manifests and decoration contracts.
pub mod mods;
/// The native profile image (`OPENOSV`): its encoder, decoder and validation.
pub mod native_save;
pub mod patch;
/// The facts the modern secondary physics reads about a model: body capsules, room volumes, hair, garment profiles.
pub mod physics;
/// Keyed item states and the persisted progression view shared by the original and the native save.
pub mod save;
/// Decoded sound members and the audio error type.
pub mod sound;
/// Content store that resolves logical names to files under the content root and decodes them.
pub mod store;
/// Decoded texture images and their mip chains.
pub mod texture;
/// UI clip masks and cursor images decoded from content.
pub mod ui;
/// Source vertex layouts of the model geometry.
pub mod vertex;

pub use anim::{ClipGroup, CurveSegment, ScalarTrack, TargetKind};
pub use contract::OSAKA_ROOT_SCALE;
pub use cue::{CUES, MUSIC_MEMBER, cue_member};
pub use error::{ContentError, Result};
pub use layers::{BUILD_API, BuildRecord, ModInfo, OrderFile, SourceHash, hash_file, is_valid_mod_id, parse_order};
pub use model::{
    ClothDef, GeometryDef, MaterialDef, MeshDef, ModelAsset, NodeReference, PrimitiveMode, SceneNode, ShaderKind,
    SubmeshDef, TextureRecord, TransformNode,
};
pub use sound::{AudioError, DecodedSound, Member};
pub use store::ContentStore;
pub use texture::{Bc7Texture, DecodedTexture, TextureImage, TextureLevels};
pub use ui::{ClipMask, CursorImage};
pub use vertex::{VertexLayout, vertex_layout};
