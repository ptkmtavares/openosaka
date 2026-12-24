pub(super) mod inputs;
pub(super) mod replay;
pub(super) mod state;
use crate::scene::{
    CLEAR_FLAGS, CachedClip, CachedTarget, Channel, DRAWS_PER_QUEUED_HINT, HAIR_ANCHORS, HAIR_NAMES, HAIR_OVERRIDES,
    NEXT_SCENE_PRODUCER_ID, PALETTE_ROWS_PER_QUEUED_HINT, PoseNodeId, PoseState, PreparedDraw, PreparedLight,
    PreparedScene, QueuePass, SOURCE_EPSILON, SceneAssets, ShaderFamily, TargetKind, VertexSource, argb_rgba, contract,
    depth_bucket, primitive, resolve_mesh_asset, resolve_pose_node, resolve_queue_submeshes,
    resolve_skin_consumer_nodes, sequence_list, shader_family, shader_rows, source_name_matches,
};
use crate::{
    SceneError,
    camera::{CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMatrices, CameraMode},
    physics::{CLOTH_TYPE7, ClothFrame, ColliderParents, DynamicCloth, HAIR_SUBSTEPS, Hair, PreparedCloth},
};
pub use inputs::ReferenceInputs;
use inputs::parse_float_array;
pub(crate) use inputs::parse_value;
use inputs::{CallbackInput, CallbackKind, parse_word_array};
use openosaka_content::{ClipGroup, ContentStore};
use openosaka_core::math::{self, Mat4, Vec3};
pub use replay::prepare_reference;
use replay::same_vec3_words;
use state::{QueuedSceneEntry, parse_f32_word};
pub use state::{REFERENCE_CLIP_GROUPS, SceneState, load_reference_clips};
use std::{collections::HashMap, path::Path, sync::atomic::Ordering};
