use crate::blend;
use crate::error::contract;
use crate::pose::{CachedTarget, FACE_SELECTOR_COMPONENT, TEXTURE_TARGET_TYPE};
use crate::{
    SceneError,
    camera::{CameraConfig, CameraController, CameraFsm, CameraInitialState, CameraInput, CameraMatrices, CameraMode},
    pose::{CachedClip, PoseNodeId, PoseState},
    secondary::{
        BodyEvent, CLOTH_TYPE6, CLOTH_TYPE7, ClothFrame, ColliderParents, DynamicCloth, FNV_OFFSET_BASIS, FNV_PRIME,
        HAIR_SUBSTEPS, Hair, PreparedCloth,
    },
};
use openosaka_content::{
    ClipGroup, ContentError, ContentStore, GeometryDef, MaterialDef, MeshDef, ModelAsset, NodeReference,
    OSAKA_ROOT_SCALE, PrimitiveMode, SubmeshDef, TextureImage,
};
use openosaka_core::math::{self, Mat4, Vec3};
use std::path::Path;
use std::{
    collections::HashMap,
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};
mod body_skin;
pub(crate) mod colliders;
mod ending_overlay;
mod menu_overlay;
mod modern_hair;
#[cfg(test)]
mod no_names;
#[cfg(test)]
mod setup_derivation;
mod tv_overlay;
pub use body_skin::BodyMesh;
use colliders::ColliderWorld;
pub use colliders::{BodyWitness, CapsuleView, GarmentCost, Penetration, SecondaryStats};
use ending_overlay::EndingScene;
pub use ending_overlay::{ENDING_MODELS, EndingOverlay, SmokePuff};
pub use menu_overlay::{
    MENU_MODELS, MenuDialog, MenuScene, MenuSetting, MenuTarget, MenuView, menu_hit, menu_targets,
    source_scale as menu_source_scale,
};
use modern_hair::{ModernHair, derive_strand_radii};
use tv_overlay::ShopScene;
pub use tv_overlay::{
    CLOTHING_SPRITES, CandidateDisplay, ITEM_HANDLE_GROUPS, OverlayCamera, SHOP_MODELS, ShopClips, ShopOverlay,
    candidate_display, tv_item_texture,
};

mod assets;
mod autonomous;
mod blend_plan;
mod frame_vec;
mod prepared;
mod queue;
mod reference;
mod setup;
#[cfg(test)]
mod tests;
use assets::*;
pub use assets::{
    AUTONOMOUS_GARMENT_MODELS, AUTONOMOUS_MODELS, Asset, BoneBinding, ITEM_MODELS, NamedTexture, SELECTED_MODELS,
    SceneAssets, TextureResource,
};
pub use autonomous::{AutonomousScene, ClothShape, ClothView};
pub use blend_plan::BlendPlan;
pub use frame_vec::FrameVec;
use frame_vec::{FramePool, IN_FLIGHT};
use prepared::*;
pub use prepared::{
    PreparedDraw, PreparedLight, PreparedScene, QueuePass, Reprojection, ShaderFamily, UiLayout, VertexSource,
};
use queue::*;
use reference::*;
pub use reference::{
    inputs::ReferenceInputs,
    replay::prepare_reference,
    state::{REFERENCE_CLIP_GROUPS, SceneState, load_reference_clips},
};
use setup::*;
pub use setup::{AuthoritativePose, CameraProjection, PoseWrite, SceneSetup, model_source};
