use super::autonomous::speech;
use super::{
    AtomicU64, CLOTH_TYPE6, CLOTH_TYPE7, CameraMatrices, FrameVec, GeometryDef, Mat4, MaterialDef, MeshDef,
    OverlayCamera, PreparedCloth, PrimitiveMode, Range, SceneError, SubmeshDef, contract, ending, math, shop,
};
use openosaka_rules::tables::OverlayLightDef;

/// Vertex-shader constant register of the transform matrix for unskinned families (`c0`).
const MATRIX_REGISTER_PLAIN: usize = 0;
/// Vertex-shader constant register of the transform matrix for the dynamic cloth family (`c4`).
const MATRIX_REGISTER_DYNAMIC: usize = 4;
/// Vertex-shader constant register of the projection for the skinned families (`c8`); the palette follows at `c12`.
const MATRIX_REGISTER_SKIN: usize = 8;
/// Capacity hint: draws one queued entry typically expands into (one per submesh). Sizes the draw buffer only.
pub(crate) const DRAWS_PER_QUEUED_HINT: usize = 4;
/// Capacity hint: palette rows one queued entry typically adds (a few bones, three rows each).
pub(crate) const PALETTE_ROWS_PER_QUEUED_HINT: usize = 16;
/// D3D primitive type of an index span drawn as a triangle list.
pub(crate) const PRIMITIVE_TRIANGLE_LIST: u32 = 4;
/// D3D primitive type of an index span drawn as a triangle strip.
pub(crate) const PRIMITIVE_TRIANGLE_STRIP: u32 = 5;
/// Bytes of a vertex position (three `f32`), which every vertex layout starts with.
pub(crate) const POSITION_BYTES: usize = 12;
/// Bytes of a texture coordinate pair (two `f32`).
pub(crate) const UV_BYTES: usize = 8;
/// Vertex stride of the geometry the overlays generate: position then UV.
pub(crate) const GENERATED_VERTEX_STRIDE: u32 = (POSITION_BYTES + UV_BYTES) as u32;
/// Vertex layout mask of the generated geometry (position and UV).
const GENERATED_VERTEX_MASK: u32 = 0x801;
/// Vertices of the generated balloon triangle.
pub(super) const BALLOON_VERTICES: usize = 3;
/// Index of the balloon vertex whose XY follows the speaker (the tip), rewritten at upload.
const BALLOON_TIP_VERTEX: usize = 2;
/// The two shader rows of an untransformed texture. Every queued draw of the room has it: CONFIRMED live, all 81 UV
/// owners equal the `00467e50` constructor defaults (translation 0, angle 0, scale 1).
pub(crate) const IDENTITY_UV: [[f32; 4]; 2] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
/// Bytes of the balloon's vertex stream.
pub(crate) const BALLOON_VERTEX_BYTES: usize = BALLOON_VERTICES * GENERATED_VERTEX_STRIDE as usize;

/// Which of the source queue's two passes a draw belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueuePass {
    /// Opaque draws: depth writes on, bucketed by distance in front of the camera.
    Primary,
    /// Blended draws (alpha below 1, particles, indicators): depth writes off, bucketed behind the primary range.
    Secondary,
}

/// The vertex program a draw uses, chosen from the geometry's vertex layout (mask and stride) and material type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderFamily {
    /// Room geometry: mask `0x0813`, stride 48.
    Room,
    /// Static props: mask `0x0803`, stride 32.
    Static,
    /// Skinned, four bone weights per vertex: mask `0x0fc3`, stride 64.
    Skin4,
    /// Skinned, three bone weights per vertex: mask `0x0dc3`, stride 60.
    Skin3,
    /// Skinned, two bone weights per vertex: mask `0x0cc3`, stride 56.
    Skin2,
    /// Dynamic cloth (type-6 or type-7 materials): CPU-deformed vertices drawn with the DYA1 program.
    Dynamic,
    /// Static (stride 32) geometry drawn by the 2D overlay camera.
    OverlayStatic,
    /// Room-layout (stride 48) geometry drawn by the 2D overlay camera.
    OverlayRoom,
    /// Generated flat position-plus-UV geometry (balloon, ending mask) drawn by the overlay.
    OverlayFlat,
}

impl ShaderFamily {
    /// Handle of the original game's shader program for this family (`0xf000_00xx` resource id).
    pub const fn source_handle(self) -> u32 {
        match self {
            Self::Room => 0xf000_000d,
            Self::Static => 0xf000_000f,
            Self::Skin4 => 0xf000_0011,
            Self::Skin3 => 0xf000_0013,
            Self::Skin2 => 0xf000_0015,
            Self::Dynamic => 0xf000_0017,
            Self::OverlayStatic => 0xf000_000e,
            Self::OverlayRoom => 0xf000_000c,
            Self::OverlayFlat => 0xf000_0001,
        }
    }

    /// First vertex-shader constant register (`c0`, `c4`, `c8`) that holds this family's transform matrix.
    pub const fn matrix_register_base(self) -> usize {
        match self {
            Self::Room | Self::Static | Self::OverlayStatic | Self::OverlayRoom | Self::OverlayFlat => {
                MATRIX_REGISTER_PLAIN
            }
            Self::Dynamic => MATRIX_REGISTER_DYNAMIC,
            Self::Skin4 | Self::Skin3 | Self::Skin2 => MATRIX_REGISTER_SKIN,
        }
    }
}

/// Where a draw's vertex bytes come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexSource {
    /// The geometry's own vertex bytes.
    Model,
    /// Vertices deformed on the CPU, read from [`PreparedScene::cloths`] by `cloth_index`.
    DynamicCloth,
    /// The generated quad of the speech balloon, which the renderer uploads once.
    Speech,
}

/// Most lights of mods that act in one frame.
pub const MAX_MOD_LIGHTS: usize = 8;

/// A point light a mod's model adds to the room this frame. Not in the original.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreparedModLight {
    /// Which of the scene's light nodes it is: the same node has the same number in every frame of one scene.
    pub id: u32,
    /// Position in world space.
    pub world_position: [f32; 3],
    /// Distance at which it has faded to nothing, in room units.
    pub radius: f32,
    /// Red, green and blue times how bright it is.
    pub color: [f32; 3],
}

/// The lights of mods a frame shows, strongest first. The list is behind the frame's shared vectors and absent while
/// none shows, so a scene without lights carries a pointer instead of room for all of them through every move and clone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModLights(Option<FrameVec<PreparedModLight>>);

impl ModLights {
    /// The lights that show.
    pub fn as_slice(&self) -> &[PreparedModLight] {
        self.0.as_deref().unwrap_or_default()
    }

    /// Whether no light of a mod shows.
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    /// Makes these the lights of `other`, in a buffer of their own that is kept while they keep showing.
    pub(crate) fn copy_from(&mut self, other: &Self) {
        match &other.0 {
            Some(other) => self.0.get_or_insert_default().copy_from(other),
            None => self.0 = None,
        }
    }

    /// Mixes each light that `from` also had towards where it was there: `t` of 0 is `from`, 1 is `self`.
    pub(crate) fn blend_from(&mut self, from: &Self, t: f32) {
        let Some(lights) = &mut self.0 else { return };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        for light in lights.make_mut() {
            let Some(before) = from.as_slice().iter().find(|other| other.id == light.id) else { continue };
            light.world_position =
                std::array::from_fn(|axis| mix(before.world_position[axis], light.world_position[axis]));
            light.color = std::array::from_fn(|channel| mix(before.color[channel], light.color[channel]));
        }
    }
}

impl From<FrameVec<PreparedModLight>> for ModLights {
    fn from(lights: FrameVec<PreparedModLight>) -> Self {
        Self(Some(lights))
    }
}

/// The first [`MAX_MOD_LIGHTS`] of the lights given, in their order.
impl FromIterator<PreparedModLight> for ModLights {
    fn from_iter<I: IntoIterator<Item = PreparedModLight>>(lights: I) -> Self {
        let lights: Vec<_> = lights.into_iter().take(MAX_MOD_LIGHTS).collect();
        Self((!lights.is_empty()).then(|| lights.into()))
    }
}

/// A mod's screen effect over the room picture this frame. Not in the original.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreparedScreen {
    /// The shader, an index into [`SceneAssets::effects`](crate::scene::SceneAssets::effects).
    pub effect: usize,
    /// How far it has eased in, from 0 to 1.
    pub fade: f32,
}

/// One light as the vertex shaders read it, in world and view space.
#[derive(Clone, Copy)]
pub struct PreparedLight<'source> {
    /// Source call sequence number of the light getter.
    pub sequence: u64,
    /// Name of the source transform node the light is attached to.
    pub source_transform_name: &'source str,
    /// Light colour and intensity, RGBA.
    pub rgba: [f32; 4],
    /// Homogeneous light position in world space.
    pub world_position: [f32; 4],
    /// Homogeneous light position in view space.
    pub view_position: [f32; 4],
}

/// Stable instance identity for blending across frames of a single scene producer.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum BlendQueueId {
    /// A row in the autonomous scene's construction-time queue.
    Scene(usize),
    /// A particle slot in the ending's fixed smoke array.
    Smoke(usize),
    /// A money-wheel slot in the shop.
    ShopWheel(usize),
    /// The speech balloon, by the texture it shows.
    Speech(usize),
}

/// How a draw follows a window that shows more than the 4:3 canvas (`display.fit`). In a 4:3 window
/// an anchored draw is where it is on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasPlace {
    /// Keeps its place and size on the canvas, in the middle of the window.
    Canvas,
    /// Keeps its size, but stands as far from the middle of the window as it would from the middle of the canvas, in
    /// proportion to the height: at `1.0` it follows the window's top edge, at `-1.0` the bottom one, past them it is out
    /// of the window. Drawn in front of the 3D view whatever its depth.
    Anchored(f32),
    /// Covers the whole window, in front of the 3D view whatever its depth.
    Cover,
}

/// One submesh draw with every value the renderer uploads for it: the unit of a [`PreparedScene`].
#[derive(Clone)]
pub struct PreparedDraw<'scene, 'source> {
    /// Position of the draw in the source queue; ties inside a depth bucket resolve by it.
    pub queue_sequence: u64,
    /// Stable instance identity for interpolation; untagged producers use their queue sequence.
    pub blend_queue_id: Option<BlendQueueId>,
    /// Source material-input sequence number of the draw's material (0 for generated overlay draws).
    pub material_sequence: u64,
    /// Source draw context slot; draws sort by it first.
    pub context_slot: u32,
    /// Queue pass the draw was submitted to.
    pub pass: QueuePass,
    /// Depth bucket inside the pass, from the signed view depth; the sort key after pass.
    pub bucket: u32,
    /// Name of the mesh the draw came from in the source queue.
    pub source_mesh_name: &'source str,
    /// Name of the scene node whose world matrix places the draw.
    pub source_transform_name: &'source str,
    /// Index of the HGM asset in `SceneAssets` (`usize::MAX` for generated geometry).
    pub asset_index: usize,
    /// Index of the mesh inside its asset's model.
    pub mesh_index: usize,
    /// Index of the submesh inside its mesh.
    pub submesh_index: usize,
    /// Index into the model's geometries, from the submesh.
    pub geometry_index: usize,
    /// Index into the model's materials, from the submesh.
    pub material_index: usize,
    /// Mesh definition the draw belongs to.
    pub mesh: &'scene MeshDef,
    /// Submesh definition (geometry and material references).
    pub submesh: &'scene SubmeshDef,
    /// Vertex and index buffers the draw reads.
    pub geometry: &'scene GeometryDef,
    /// Material the draw is shaded with.
    pub material: &'scene MaterialDef,
    /// D3D primitive type of the geometry's index span: `5` triangle strip, `4` triangle list.
    pub primitive_type: u32,
    /// First index of the draw's span inside the geometry's index buffer.
    pub first_index: u32,
    /// Number of indices in the draw's span.
    pub index_count: u32,
    /// Number of vertices in the geometry's selected vertex stream.
    pub vertex_count: u32,
    /// Number of primitives the index span draws (triangles or strip triangles).
    pub primitive_count: u32,
    /// Whether the vertex bytes come from the model or from a dynamic cloth.
    pub vertex_source: VertexSource,
    /// Index into `PreparedScene::cloths` for this type-7 geometry.
    pub cloth_index: Option<usize>,
    /// Vertex program the draw uses.
    pub shader_family: ShaderFamily,
    /// Whether the draw writes depth (primary pass and opaque overlay draws).
    pub depth_write: bool,
    /// Name of the bound texture resource; `None` for materials without a texture (they sample `WHITETEX`).
    pub texture_resource_name: Option<&'source str>,
    /// Frame inside the bound texture resource (the face selector for `osaka_face`, otherwise 0).
    pub texture_frame: usize,
    /// Index into `SceneAssets::textures` of the texture frame the renderer binds.
    pub texture_frame_id: usize,
    /// First vertex-shader constant register of `matrix_rows`; see [`ShaderFamily::matrix_register_base`].
    pub matrix_register_base: usize,
    /// Matrix uploaded at `matrix_register_base`, already transposed into shader rows.
    pub matrix_rows: [[f32; 4]; 4],
    /// The matrix depends on the main-camera perspective projection (world*view*P, view*P, or P for skins), so a
    /// frame retained across a canvas aspect change rescales its clip-X row ([`PreparedScene::reproject`]). `false`
    /// for overlay-camera draws and other phases.
    pub perspective_projection: bool,
    /// How the draw follows a window larger than the canvas.
    pub place: CanvasPlace,
    /// World matrix of the draw (row-vector layout, row-major: translation in elements 12..15).
    pub world: Mat4,
    /// Rows of [`PreparedScene::palette_rows`] holding this draw's bone palette; empty for unskinned draws.
    pub palette_rows: Range<usize>,
    /// Material colour; alpha is `1 - transparency`.
    pub material_rgba: [f32; 4],
    /// Per-material term the renderer adds to the ambient vector (`None`: zero).
    pub material_extra: Option<[f32; 4]>,
    /// Raw material flag bytes of the source material input; carried through, not interpreted here.
    pub source_flags: [u8; 3],
    /// Ambient colour of the draw before `material_extra` is added.
    pub ambient: [f32; 4],
    /// Two shader rows of the 2D texture-coordinate transform (identity: `[1,0,0,0]`, `[0,1,0,0]`).
    pub uv_rows: [[f32; 4]; 2],
    /// Index into [`PreparedScene::lights`] of the light this draw is lit by.
    pub light_index: usize,
    /// Light position in the draw's object space (world light through the inverse world matrix).
    pub object_light_position: [f32; 4],
    /// Generated geometry (no HGM source): the balloon triangle. Its buffers are not HGM-owned.
    pub generated: bool,
    /// Live generated balloon vertex 2 XY, uploaded after the final callback of the pass.
    /// The immutable constructor geometry remains the source for every other byte.
    pub balloon_tip: Option<[f32; 2]>,
}

impl PreparedDraw<'_, '_> {
    /// Consumed bytes of a generated draw. Balloon uploads replace only vertex 2 XY in a fixed
    /// 60-byte stack buffer; the immutable constructor source is never modified.
    pub fn generated_vertex_bytes<'a>(
        &'a self,
        scratch: &'a mut [u8; BALLOON_VERTEX_BYTES],
    ) -> Result<&'a [u8], SceneError> {
        let source = self.geometry.vertex_bytes.as_slice();
        let Some(tip) = self.balloon_tip else { return Ok(source) };
        if source.len() != scratch.len() {
            return Err(contract("projected balloon tip requires its 3-vertex, stride-20 stream".into()));
        }
        scratch.copy_from_slice(source);
        let tip_at = BALLOON_TIP_VERTEX * GENERATED_VERTEX_STRIDE as usize;
        scratch[tip_at..tip_at + 4].copy_from_slice(&tip[0].to_le_bytes());
        scratch[tip_at + 4..tip_at + 8].copy_from_slice(&tip[1].to_le_bytes());
        Ok(scratch)
    }
}

/// A card of written lines on the TV shop's name plate in a pass: the renderer composes it into the plate's texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedCard<'source> {
    /// The lines of the item's name.
    pub lines: &'source [String],
    /// The price written with them.
    pub price: u32,
}

/// Everything the renderer needs to draw one pass: camera, draws, palettes, lights, cloth and overlay.
#[derive(Clone)]
pub struct PreparedScene<'scene, 'source> {
    /// Label of the producer that built this scene (`autonomous` or a reference-capture phase).
    pub phase: &'static str,
    /// Unique producer identity stable across all phases and redraws of one SceneState.
    pub producer_id: u64,
    /// Pass counter: unchanged while the same pass is prepared again, changes with every new pass and reprojection.
    pub revision: u64,
    /// View and projection of the main camera.
    pub camera: CameraMatrices,
    /// Projection matrix of `camera` as shader rows.
    pub projection_rows: [[f32; 4]; 4],
    /// View-times-projection matrix of `camera` as shader rows (the dynamic-cloth `c4` rows).
    pub pv_rows: [[f32; 4]; 4],
    /// Draws in submission order: context, pass, depth bucket, then queue sequence.
    pub draws: FrameVec<PreparedDraw<'scene, 'source>>,
    /// Bone palettes of every skinned draw, three shader rows per bone; draws index them by `palette_rows`.
    pub palette_rows: FrameVec<[[f32; 4]; 3]>,
    /// What the picture of the room, below the interface, is multiplied by; `None` for the picture as it is.
    pub fade: Option<[f32; 3]>,
    /// Colour the target is cleared to before the pass.
    pub clear_rgba: [f32; 4],
    /// Depth the depth buffer is cleared to before the pass.
    pub clear_depth: f32,
    /// Ambient colour of the scene's time of day.
    pub ambient: [f32; 4],
    /// Lights draws select by `light_index`: the main light, then the overlay light when an overlay is drawn.
    pub lights: FrameVec<PreparedLight<'source>>,
    /// The point lights of mods that add to the draws of the main light.
    pub mod_lights: ModLights,
    /// The mod's screen effect over the room picture; `None` while none runs.
    pub screen: Option<PreparedScreen>,
    /// Seconds of game time the mods' shaders read; it starts again at 0 every hour.
    pub shader_seconds: f32,
    /// Deformed vertex output of every dynamic garment; draws select one by `cloth_index`.
    pub cloths: FrameVec<PreparedCloth>,
    /// The card to compose for the TV shop's name plate; `None` when the plate shows no composed card.
    pub card: Option<PreparedCard<'source>>,
    /// Orthographic camera of the 2D overlay draws; `None` when no overlay is drawn.
    pub overlay: Option<OverlayCamera>,
    /// Layout metadata of the 2D overlay (shop, ending or speech balloon) draws, for [`PreparedScene::reproject`].
    pub(crate) ui: Option<RetainedUi>,
}

pub(crate) static NEXT_SCENE_PRODUCER_ID: AtomicU64 = AtomicU64::new(1);

/// Logical 2D-interface layout of a canvas: the UI viewport and the two TV shop roots derived from it
/// (`openosaka_sim::shop::ShopRoots::tv(0)` and `tv(1)`; the balloon reads the same pair). Supplied by the owner of the
/// canvas; a retained frame picks the root of its own captured shop stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiLayout {
    /// Canvas size in pixels, width then height.
    pub viewport: (u32, u32),
    /// Shop TV root XY while the shop is opening (before its first update).
    pub tv_open: [f32; 2],
    /// Shop TV root XY once the shop is live (from its first update).
    pub tv_live: [f32; 2],
}

/// What a retained frame needs of its overlay to re-lay it out without the simulation: where its overlay draws
/// start, the layout it was prepared for, and the captured shop/ending stage.
#[derive(Clone, Debug)]
pub(crate) struct RetainedUi {
    /// Index of the first overlay draw in [`PreparedScene::draws`].
    pub(crate) draw_start: usize,
    /// Index of the first overlay palette row in [`PreparedScene::palette_rows`].
    pub(crate) palette_start: usize,
    /// The UI viewport the overlay was laid out for.
    pub(crate) viewport: (u32, u32),
    /// Which overlay the draws belong to.
    pub(crate) kind: UiKind,
    /// The speech balloon, whose draw is the last one, after the overlay's.
    pub(crate) speech: Option<SpeechAnchor>,
}

/// Where the speech balloon stands: what a re-layout needs to place it on another canvas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpeechAnchor {
    /// The point over her head, in normalized device coordinates of the main camera.
    pub(crate) point: [f32; 2],
    /// The balloon's width and height in UI pixels.
    pub(crate) size: [f32; 2],
}

/// The overlay a retained frame carries and what its re-layout needs of it.
#[derive(Clone, Debug)]
pub(crate) enum UiKind {
    /// The TV shop.
    Shop {
        /// Root the overlay draws were placed under; `tv_live` is the captured stage (`updates > 0`).
        tv_root: [f32; 2],
        /// Whether the shop was live (`updates > 0`) when the overlay was prepared.
        tv_live: bool,
        /// The balloon reads the live root from the second shop update (`updates > 1`).
        balloon_live: bool,
        /// Main camera of the latest balloon tip (callback one, then the final callback); `None` on the open frame.
        balloon_camera: Option<CameraMatrices>,
    },
    /// The ending's credits and mask.
    Ending,
    /// Neither: the frame's interface is the speech balloon alone.
    Speech,
}

/// A new canvas for a retained frame: the aspect and UI layout under a fresh revision. The frame keeps its own
/// captured FOV, view, poses and palettes.
#[derive(Clone, Copy, Debug)]
pub struct Reprojection {
    pub(super) aspect: f32,
    pub(super) revision: u64,
    pub(super) ui: UiLayout,
    /// The overlay constants of the rules the frame was drawn under.
    pub(super) overlay: OverlayLightDef,
}

/// `math::projection` with a new aspect and the same FOV, near and far: only `P[0] = cot / aspect` depends on it.
fn retarget_aspect(projection: &Mat4, aspect: f32) -> Mat4 {
    let mut retargeted = *projection;
    retargeted[0] = projection[5] / aspect;
    retargeted
}

impl PreparedScene<'_, '_> {
    /// The index of the first draw of the 2D interface the scene carries (the TV shop's overlay, the ending's credit
    /// indicator or a speech balloon), or `None` when there is none. The interface is the tail of [`PreparedScene::draws`]: every draw
    /// from this index on is drawn after the whole 3D view, which is what lets a renderer draw the view at a smaller size
    /// and the interface at the full one. The ending's fade mask and credits backdrop are sorted among the view's draws
    /// and are not part of it.
    pub fn interface_start(&self) -> Option<usize> {
        self.ui.as_ref().map(|ui| ui.draw_start)
    }

    /// Re-lays out a frame already shown for a new canvas, from its own retained state only: no later camera, pose,
    /// time or simulation state enters. The main camera keeps its captured FOV (`P[5]`) and view; perspective draws
    /// (the scene, the smoke with its own captured FOV, skins) take the new `P[0]`: skins take `P` exactly and dynamic
    /// cloth takes the generated `V*P` exactly. Other draws rescale their clip-X row by `P'[0] / P[0]` (one rounding
    /// per reprojection). The overlay is rebuilt for the new UI viewport and roots; the revision changes.
    pub fn reproject(&mut self, to: &Reprojection) {
        let projection = retarget_aspect(&self.camera.projection, to.aspect);
        let scale = projection[0] / self.camera.projection[0];
        self.camera.projection = projection;
        self.projection_rows = shader_rows(&projection);
        self.pv_rows = shader_rows(&math::multiply(&self.camera.view, &projection));
        for draw in self.draws.make_mut().iter_mut().filter(|draw| draw.perspective_projection) {
            if matches!(draw.shader_family, ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Skin2) {
                draw.matrix_rows = self.projection_rows;
            } else if draw.shader_family == ShaderFamily::Dynamic {
                // The dynamic shader consumes the scene's c4 PV, including its exact multiply/rounding order.
                draw.matrix_rows = self.pv_rows;
            } else {
                draw.matrix_rows[0].iter_mut().for_each(|value| *value *= scale);
            }
        }
        self.reproject_ui(to, scale);
        self.revision = to.revision;
    }

    fn reproject_ui(&mut self, to: &Reprojection, aspect_scale: f32) {
        let Some(ui) = self.ui.as_mut() else { return };
        let layout = to.ui;
        let view = shop::overlay_view();
        let projection = shop::overlay_projection(layout.viewport);
        let camera = OverlayCamera::of(layout.viewport);
        let overlay_matrix = |world: &Mat4| shader_rows(&math::multiply(&math::multiply(world, &view), &projection));
        // The overlay's draws end where the balloon's begins.
        let end = self.draws.len() - usize::from(ui.speech.is_some());
        if let Some(speech) = &mut ui.speech
            && let Some(draw) = self.draws.make_mut().last_mut()
        {
            speech.point[0] *= aspect_scale;
            draw.world = speech::world(speech, layout.viewport);
            draw.matrix_rows = overlay_matrix(&draw.world);
        }
        match &mut ui.kind {
            UiKind::Shop { tv_root, tv_live, balloon_live, balloon_camera } => {
                // Every shop draw sits under the TV root: a root change translates the world, and the skins' palettes.
                let root = if *tv_live { layout.tv_live } else { layout.tv_open };
                let delta = [root[0] - tv_root[0], root[1] - tv_root[1]];
                for palette in &mut self.palette_rows.make_mut()[ui.palette_start..] {
                    palette[0][3] += delta[0];
                    palette[1][3] += delta[1];
                }
                for draw in &mut self.draws.make_mut()[ui.draw_start..end] {
                    if draw.shader_family == ShaderFamily::Skin3 {
                        draw.matrix_rows = camera.projection_rows;
                    } else {
                        draw.world[12] += delta[0];
                        draw.world[13] += delta[1];
                        draw.matrix_rows = overlay_matrix(&draw.world);
                    }
                }
                if let Some(main) = balloon_camera {
                    main.projection = retarget_aspect(&main.projection, to.aspect);
                    let balloon_root = if *balloon_live { layout.tv_live } else { layout.tv_open };
                    let tip = shop::balloon_tip(
                        &to.overlay,
                        layout.viewport,
                        balloon_root,
                        &math::multiply(&main.view, &main.projection),
                    );
                    if let Some(draw) =
                        self.draws.make_mut()[ui.draw_start..].iter_mut().find(|draw| draw.balloon_tip.is_some())
                    {
                        draw.balloon_tip = Some(tip);
                    }
                }
                *tv_root = root;
            }
            UiKind::Ending => {
                // The credits root scales x and y by the viewport height: world' = world * diag(r, r, 1, 1).
                let scale = ending::credits_root(layout.viewport.1)[0] / ending::credits_root(ui.viewport.1)[0];
                for draw in &mut self.draws.make_mut()[ui.draw_start..end] {
                    if !draw.generated {
                        for row in 0..4 {
                            draw.world[row * 4] *= scale;
                            draw.world[row * 4 + 1] *= scale;
                        }
                        // Scaling a finite non-zero amount keeps an invertible world invertible.
                        if let Ok(light) = shop::object_light(&to.overlay, &draw.world) {
                            draw.object_light_position = light;
                        }
                    }
                    draw.matrix_rows = overlay_matrix(&draw.world);
                }
            }
            UiKind::Speech => {}
        }
        ui.viewport = layout.viewport;
        self.overlay = Some(camera);
    }
}

pub(crate) fn shader_rows(matrix: &Mat4) -> [[f32; 4]; 4] {
    std::array::from_fn(|row| std::array::from_fn(|column| matrix[column * 4 + row]))
}

/// A one-submesh model the overlays generate (balloon triangle, ending mask): position+UV vertices of the flat
/// program (stride 20), a strip index span and a `dummyTex` material.
pub(crate) struct GeneratedModel {
    /// The model's single mesh.
    pub mesh: MeshDef,
    /// The mesh's single submesh.
    pub submesh: SubmeshDef,
    /// Vertex and index buffers.
    pub geometry: GeometryDef,
    /// Material of the submesh.
    pub material: MaterialDef,
}

impl GeneratedModel {
    pub(crate) fn new(
        mesh: &str,
        geometry: &str,
        material: &str,
        rgba: [f32; 4],
        vertices: Vec<u8>,
        indices: &[u16],
    ) -> Self {
        let submesh = SubmeshDef {
            material: material.to_owned(),
            geometry: geometry.to_owned(),
            material_index: 0,
            geometry_index: 0,
        };
        Self {
            mesh: MeshDef { name: mesh.to_owned(), submeshes: vec![submesh.clone()] },
            submesh,
            geometry: GeometryDef {
                name: geometry.to_owned(),
                vertex_count: (vertices.len() / GENERATED_VERTEX_STRIDE as usize) as u32,
                vertex_bytes: vertices,
                index_bytes: indices.iter().flat_map(|index| index.to_le_bytes()).collect(),
                index_count: indices.len() as u32,
                mode: PrimitiveMode::TriangleStrip,
                stride: GENERATED_VERTEX_STRIDE,
                mask: GENERATED_VERTEX_MASK,
            },
            material: MaterialDef {
                name: material.to_owned(),
                shader: openosaka_content::ShaderKind::Static,
                source_type: 0,
                resource: "dummyTex".to_owned(),
                source_resource: "dummyTex".to_owned(),
                rgba,
                extra: None,
                bone_names: Vec::new(),
                cloth: None,
                texture_name: None,
                effect: None,
                maps: Vec::new(),
            },
        }
    }

    /// A draw of the model's submesh under `world` with the flat program, as the balloons and the ending's mask are
    /// drawn: blended, unlit, without depth writes, with the texture `texture_frame_id` of `SceneAssets::textures`. A
    /// caller overrides what differs.
    pub(crate) fn draw(
        &'static self,
        transform_name: &'static str,
        world: Mat4,
        matrix: &Mat4,
        texture_frame_id: usize,
    ) -> PreparedDraw<'static, 'static> {
        let vertex_count = self.geometry.vertex_count;
        PreparedDraw {
            queue_sequence: 0,
            blend_queue_id: None,
            material_sequence: 0,
            context_slot: 0,
            pass: QueuePass::Secondary,
            bucket: 0,
            source_mesh_name: &self.mesh.name,
            source_transform_name: transform_name,
            asset_index: usize::MAX,
            mesh_index: 0,
            submesh_index: 0,
            geometry_index: 0,
            material_index: 0,
            mesh: &self.mesh,
            submesh: &self.submesh,
            geometry: &self.geometry,
            material: &self.material,
            primitive_type: PRIMITIVE_TRIANGLE_STRIP,
            first_index: 0,
            index_count: self.geometry.index_count,
            vertex_count,
            primitive_count: vertex_count - 2,
            vertex_source: VertexSource::Model,
            cloth_index: None,
            shader_family: ShaderFamily::OverlayFlat,
            depth_write: false,
            texture_resource_name: None,
            texture_frame: 0,
            texture_frame_id,
            matrix_register_base: ShaderFamily::OverlayFlat.matrix_register_base(),
            matrix_rows: shader_rows(matrix),
            perspective_projection: false,
            place: CanvasPlace::Canvas,
            world,
            palette_rows: 0..0,
            material_rgba: self.material.rgba,
            material_extra: None,
            source_flags: [0; 3],
            ambient: [0.0; 4],
            uv_rows: IDENTITY_UV,
            light_index: 0,
            object_light_position: [0.0; 4],
            generated: false,
            balloon_tip: None,
        }
    }
}

pub(crate) fn shader_family(geometry: &GeometryDef, material: &MaterialDef) -> Result<ShaderFamily, SceneError> {
    let family = if matches!(material.source_type, CLOTH_TYPE6 | CLOTH_TYPE7) {
        // CONFIRMED: type6 (0cc3/56) and type7 (0dc3/60) use the same DYA1 vertex program.
        if matches!(
            (material.source_type, geometry.mask, geometry.stride),
            (CLOTH_TYPE6, 0x0cc3, 56) | (CLOTH_TYPE7, 0x0dc3, 60)
        ) {
            ShaderFamily::Dynamic
        } else {
            return Err(contract(format!(
                "{}/{}: type-{} geometry layout mask=0x{:x}, stride={} is unsupported",
                material.name, geometry.name, material.source_type, geometry.mask, geometry.stride
            )));
        }
    } else {
        match (geometry.mask, geometry.stride) {
            (0x0803, 32) => ShaderFamily::Static,
            (0x0813, 48) => ShaderFamily::Room,
            (0x0fc3, 64) => ShaderFamily::Skin4,
            (0x0dc3, 60) => ShaderFamily::Skin3,
            (0x0cc3, 56) => ShaderFamily::Skin2,
            (mask, stride) => {
                return Err(contract(format!(
                    "{}/{}: source geometry layout mask=0x{mask:x}, stride={stride} has no qualified shader family",
                    material.name, geometry.name
                )));
            }
        }
    };
    Ok(family)
}
