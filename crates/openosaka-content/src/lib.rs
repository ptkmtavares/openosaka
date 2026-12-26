//! Imported game content: models, animations, textures, sounds, UI, saves and the store that loads them.
//! `contract`, `mods`, `patch` and `physics` define the model and mod contracts; layer bookkeeping is exposed through
//! the load-order and build-record types.

pub mod anim;
pub mod contract;
pub mod cue;
/// Error type shared by content loading.
pub mod error;
pub mod font;
mod layers;
pub mod model;
pub mod mods;
pub mod native_save;
pub mod patch;
pub mod physics;
pub mod places;
mod rig;
pub mod save;
/// The WGSL fragment shaders of mods.
pub mod shader;
/// Decoded sound members and the audio error type.
pub mod sound;
/// Content store that resolves logical names to files under the content root and decodes them.
pub mod store;
/// Decoded texture images and their mip chains.
pub mod texture;
/// UI clip masks and cursor images decoded from content.
pub mod ui;
pub mod vertex;

pub use anim::{ClipGroup, CurveSegment, ScalarTrack, TargetKind};
pub use contract::OSAKA_ROOT_SCALE;
/// Version of a layer's `content.toml` and of what the game expects in it: 2 has the composed shop card.
pub const CONTENT_FORMAT: u32 = 2;
pub use cue::{CUES, MUSIC_MEMBER, cue_member};
pub use error::{ContentError, Result};
pub use layers::{
    BUILD_API, BUILD_RECORD_FILE, BUILT_DIR, BuildRecord, CONTENT_MANIFEST_FILE, MANIFEST_FILE, MAX_ORDER_BYTES,
    MAX_SLUG_LEN, ModInfo, ORDER_FILE, OrderFile, SourceHash, built_dir, hash_file, is_valid_slug, parse_order,
    read_order_file,
};
pub use model::{
    ClothDef, GeometryDef, LightDef, MaterialDef, MeshDef, ModelAsset, NodeReference, PrimitiveMode, SceneNode,
    ShaderKind, SubmeshDef, TextureRecord, TransformNode,
};
pub use mods::{MAX_RULE_FILE_BYTES, MAX_RULE_FILES, MOD_API, ModRules, RuleFile};
pub use places::{MAX_PLACES_BYTES, PLACES_FILE, Place, Places};
pub use shader::{MAX_SHADER_BYTES, MAX_SHADERS, ModShader};
pub use sound::{AudioError, Member};
pub use store::{ContentStore, Origin};
pub use texture::{Bc7Texture, DecodedTexture, TextureImage, TextureLevels, ktx2_summary};
pub use ui::{ClipMask, CursorImage};
pub use vertex::{VertexLayout, vertex_layout};
