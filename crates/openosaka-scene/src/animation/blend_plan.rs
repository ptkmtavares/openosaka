use super::blend;
use crate::camera::CameraMatrices;
use crate::scene::{BlendQueueId, CanvasPlace, PreparedDraw, PreparedScene, SceneAssets, shader_rows};
use openosaka_core::math::{self, Mat4};
use std::sync::atomic::{AtomicU64, Ordering};

/// Revisions of blended scenes: a separate range, so they never collide with a scene's own revisions.
const FIRST_BLEND_REVISION: u64 = 1 << 62;
static NEXT_BLEND_REVISION: AtomicU64 = AtomicU64::new(FIRST_BLEND_REVISION);

/// The same drawn object in both frames: only its numbers may differ.
fn same_draw(a: &PreparedDraw<'_, '_>, b: &PreparedDraw<'_, '_>) -> bool {
    a.asset_index == b.asset_index
        && a.mesh_index == b.mesh_index
        && a.submesh_index == b.submesh_index
        && a.geometry_index == b.geometry_index
        && a.material_index == b.material_index
        && a.pass == b.pass
        && a.cloth_index == b.cloth_index
        && a.generated == b.generated
        && a.shader_family == b.shader_family
        && a.vertex_source == b.vertex_source
        && a.matrix_register_base == b.matrix_register_base
        && a.palette_rows == b.palette_rows
        && a.perspective_projection == b.perspective_projection
        && a.index_count == b.index_count
        && a.source_transform_name == b.source_transform_name
}

/// A stable instance or another producer's queue sequence, plus its material and mesh identity.
/// The depth bucket is left out: it follows the camera, so a turn can reorder draws without changing them.
type DrawIdentity = (u32, Option<BlendQueueId>, u64, u64, usize, usize, usize);

fn draw_identity(draw: &PreparedDraw<'_, '_>) -> DrawIdentity {
    (
        draw.context_slot,
        draw.blend_queue_id,
        if draw.blend_queue_id.is_some() { 0 } else { draw.queue_sequence },
        draw.material_sequence,
        draw.asset_index,
        draw.mesh_index,
        draw.submesh_index,
    )
}

/// What [`pair_draws`] found.
#[derive(Clone, Copy)]
enum Pairing {
    /// Each draw of `to` is at the same index in `from`.
    InPlace,
    /// Each draw of `to` is at `PairScratch::sources[index]` in `from`.
    Moved,
}

/// The scratch of [`pair_draws`], kept between pairs so that pairing allocates nothing once it has grown.
#[derive(Default)]
struct PairScratch {
    /// Identity and index of every draw of `from` and of `to`, sorted by identity.
    from: Vec<(DrawIdentity, usize)>,
    to: Vec<(DrawIdentity, usize)>,
    /// For each draw of `to`, where it is in `from`; filled when the pairing is [`Pairing::Moved`].
    sources: Vec<usize>,
}

/// How the draws of `to` pair with those of `from`; `None` when the two frames do not hold the same draws. Draws that
/// only changed places in the depth order (the camera turned) are matched by [`draw_identity`]; equal identities pair
/// in their order. Frames in the same order (the usual case) pair by position and use no scratch.
fn pair_draws(
    scratch: &mut PairScratch,
    from: &[PreparedDraw<'_, '_>],
    to: &[PreparedDraw<'_, '_>],
) -> Option<Pairing> {
    if from.len() != to.len() {
        return None;
    }
    if from.iter().zip(to).all(|(a, b)| a.blend_queue_id == b.blend_queue_id && same_draw(a, b)) {
        return Some(Pairing::InPlace);
    }
    let keyed = |keys: &mut Vec<(DrawIdentity, usize)>, draws: &[PreparedDraw<'_, '_>]| {
        keys.clear();
        keys.extend(draws.iter().enumerate().map(|(index, draw)| (draw_identity(draw), index)));
        keys.sort_unstable();
    };
    keyed(&mut scratch.from, from);
    keyed(&mut scratch.to, to);
    scratch.sources.clear();
    scratch.sources.resize(to.len(), 0);
    for (&(identity_a, a), &(identity_b, b)) in scratch.from.iter().zip(&scratch.to) {
        if identity_a != identity_b || !same_draw(&from[a], &to[b]) {
            return None;
        }
        scratch.sources[b] = a;
    }
    Some(Pairing::Moved)
}

/// Rows 0..3 of the shader form of an affine matrix (`[R | t]`); `None` when its last column is not `(0,0,0,1)`.
fn affine_rows(m: &Mat4) -> Option<[[f32; 4]; 3]> {
    (m[3] == 0.0 && m[7] == 0.0 && m[11] == 0.0 && m[15] == 1.0)
        .then(|| std::array::from_fn(|row| std::array::from_fn(|column| m[column * 4 + row])))
}

fn affine_matrix(rows: &[[f32; 4]; 3]) -> Mat4 {
    std::array::from_fn(|index| {
        let (column, row) = (index / 4, index % 4);
        if row < 3 {
            rows[row][column]
        } else if column == 3 {
            1.0
        } else {
            0.0
        }
    })
}

/// The t-independent part of [`mix_transform`]: the affine decomposition when both are affine, else linear.
#[derive(Default)]
enum TransformEnds {
    Affine(blend::AffineEnds),
    #[default]
    Linear,
}

impl TransformEnds {
    fn new(a: &Mat4, b: &Mat4) -> Self {
        match (affine_rows(a), affine_rows(b)) {
            (Some(ra), Some(rb)) => Self::Affine(blend::AffineEnds::new(&ra, &rb)),
            _ => Self::Linear,
        }
    }
}

/// Rotation-safe mix of two transforms; a non-affine pair mixes linearly.
fn mix_transform(ends: &TransformEnds, a: &Mat4, b: &Mat4, t: f32) -> Mat4 {
    match (ends, affine_rows(a), affine_rows(b)) {
        (TransformEnds::Affine(ends), Some(ra), Some(rb)) => affine_matrix(&blend::mix_affine_with(ends, &ra, &rb, t)),
        _ => blend::mix_all(a, b, t),
    }
}

/// The camera composition a draw uses for its shader rows.
#[derive(Clone, Copy)]
enum RowSource {
    WorldViewProjection,
    ViewProjection,
    Projection,
}

impl RowSource {
    const ALL: [Self; 3] = [Self::WorldViewProjection, Self::ViewProjection, Self::Projection];
}

fn composed_rows(kind: RowSource, world: &Mat4, view: &Mat4, projection: &Mat4) -> [[f32; 4]; 4] {
    match kind {
        RowSource::WorldViewProjection => shader_rows(&math::multiply(&math::multiply(world, view), projection)),
        RowSource::ViewProjection => shader_rows(&math::multiply(view, projection)),
        RowSource::Projection => shader_rows(projection),
    }
}

/// Everything about blending a fixed `(from, to)` pair that does not depend on `t`, so each present only pays for
/// the `t`-dependent mixing ([`BlendPlan::apply`]). One plan serves every pair of a run: [`fit`](Self::fit) refills it
/// in the storage it already has.
#[derive(Default)]
pub struct BlendPlan {
    view: TransformEnds,
    /// Whether `pv_rows` / `projection_rows` are still the product of the camera in both frames.
    pv_holds: bool,
    projection_holds: bool,
    draws: Vec<DrawPlan>,
    palette: Vec<blend::AffineEnds>,
    /// The scratch of the pairing of the draws.
    pairing: PairScratch,
    /// The revision of the scene this plan last wrote: that scene still holds everything `to` fixes, so the next
    /// [`apply`](Self::apply) into it only rewrites what depends on `t`. A value below [`FIRST_BLEND_REVISION`] means none.
    written: AtomicU64,
}

struct DrawPlan {
    /// Index in `from` of the same draw (equal to its index in `to` unless the depth order changed).
    source: usize,
    world: TransformEnds,
    /// The composition of world transform and camera that rebuilds `matrix_rows` in both frames, if any.
    kind: Option<RowSource>,
}

impl BlendPlan {
    /// A plan whose storage already holds the largest frame pair of `assets` ([`SceneAssets::draw_capacity`] draws and
    /// [`SceneAssets::palette_capacity`] palette rows), so that no pair ever makes it grow.
    pub fn for_assets(assets: &SceneAssets) -> Self {
        let (draws, palette_rows) = (assets.draw_capacity(), assets.palette_capacity());
        Self {
            draws: Vec::with_capacity(draws),
            palette: Vec::with_capacity(palette_rows),
            pairing: PairScratch {
                from: Vec::with_capacity(draws),
                to: Vec::with_capacity(draws),
                sources: Vec::with_capacity(draws),
            },
            ..Self::default()
        }
    }

    /// Plans the blend from `from` to `to`, replacing what the plan held, and answers whether it can: `false` when the
    /// two frames are not the same drawn structure (an item appeared, the shop opened, ...), and the caller shows `to`;
    /// the plan then holds nothing and must not be applied. The same draws in another depth order (the camera turned)
    /// still blend. Once the plan has held a pair as large, this allocates nothing.
    pub fn fit(&mut self, from: &PreparedScene<'_, '_>, to: &PreparedScene<'_, '_>) -> bool {
        *self.written.get_mut() = 0;
        self.draws.clear();
        self.palette.clear();
        if from.producer_id != to.producer_id
            || from.phase != to.phase
            || from.palette_rows.len() != to.palette_rows.len()
            || from.lights.len() != to.lights.len()
            || from.cloths.len() != to.cloths.len()
            || from.overlay.is_some() != to.overlay.is_some()
        {
            return false;
        }
        let Some(pairing) = pair_draws(&mut self.pairing, &from.draws, &to.draws) else { return false };
        if !from.cloths.iter().zip(&to.cloths).all(|(a, b)| a.blendable(b)) {
            return false;
        }
        let camera_rows = |camera: &CameraMatrices| {
            [
                composed_rows(RowSource::ViewProjection, &math::IDENTITY, &camera.view, &camera.projection),
                shader_rows(&camera.projection),
            ]
        };
        let (from_rows, to_rows) = (camera_rows(&from.camera), camera_rows(&to.camera));
        let sources = &self.pairing.sources;
        self.draws.extend(to.draws.iter().enumerate().map(|(index, b)| {
            let source = match pairing {
                Pairing::InPlace => index,
                Pairing::Moved => sources[index],
            };
            let a = &from.draws[source];
            DrawPlan {
                source,
                world: TransformEnds::new(&a.world, &b.world),
                kind: RowSource::ALL.into_iter().find(|&kind| {
                    let (left, right) = match kind {
                        RowSource::WorldViewProjection => (
                            composed_rows(kind, &a.world, &from.camera.view, &from.camera.projection),
                            composed_rows(kind, &b.world, &to.camera.view, &to.camera.projection),
                        ),
                        RowSource::ViewProjection => (from_rows[0], to_rows[0]),
                        RowSource::Projection => (from_rows[1], to_rows[1]),
                    };
                    left == a.matrix_rows && right == b.matrix_rows
                }),
            }
        }));
        self.palette.extend(from.palette_rows.iter().zip(&to.palette_rows).map(|(a, b)| blend::AffineEnds::new(a, b)));
        self.view = TransformEnds::new(&from.camera.view, &to.camera.view);
        self.pv_holds = from_rows[0] == from.pv_rows && to_rows[0] == to.pv_rows;
        self.projection_holds = from_rows[1] == from.projection_rows && to_rows[1] == to.projection_rows;
        true
    }

    /// Writes into `out` the presented state `t` of the way from `from` to `to` (`0 <= t <= 1`): cameras, per-draw
    /// matrices, skin palettes, cloth vertices, lights, colors and sky. Transforms mix as translation, rotation
    /// (nlerp) and stretch, so bones keep their length; a draw matrix that is the product of its world transform
    /// and the camera in both frames is rebuilt from the mixed pieces. Discrete data (textures, gates, overlay
    /// text) comes from `to`. `out` may hold any earlier result and keeps its allocations; it gets a fresh
    /// revision. `from` and `to` must be the pair the plan was built from. An `out` this plan wrote last, and nobody
    /// changed since (its revision is the one the plan remembers), skips the copy of what `to` fixes: draws, lights,
    /// overlay and UI.
    pub fn apply<'scene, 'source>(
        &self,
        from: &PreparedScene<'scene, 'source>,
        to: &PreparedScene<'scene, 'source>,
        t: f32,
        out: &mut PreparedScene<'scene, 'source>,
    ) {
        let written = self.written.load(Ordering::Relaxed);
        let kept = written >= FIRST_BLEND_REVISION && out.revision == written;
        out.phase = to.phase;
        out.producer_id = to.producer_id;
        out.clear_depth = to.clear_depth;
        if !kept {
            out.draws.copy_from(&to.draws);
            out.palette_rows.copy_from(&to.palette_rows);
            out.lights.copy_from(&to.lights);
            out.overlay.clone_from(&to.overlay);
            out.ui.clone_from(&to.ui);
        }
        let cloths = out.cloths.make_mut();
        cloths.truncate(to.cloths.len());
        let kept_cloths = cloths.len();
        cloths.extend_from_slice(&to.cloths[kept_cloths..]);
        for ((a, b), cloth) in from.cloths.iter().zip(&to.cloths).zip(cloths) {
            a.blend_into(b, t, cloth);
        }
        out.revision = NEXT_BLEND_REVISION.fetch_add(1, Ordering::Relaxed);
        self.written.store(out.revision, Ordering::Relaxed);
        let (view, projection) = (
            mix_transform(&self.view, &from.camera.view, &to.camera.view, t),
            blend::mix_all(&from.camera.projection, &to.camera.projection, t),
        );
        let camera_rows =
            [composed_rows(RowSource::ViewProjection, &math::IDENTITY, &view, &projection), shader_rows(&projection)];
        out.pv_rows = if self.pv_holds { camera_rows[0] } else { blend::mix_rows(&from.pv_rows, &to.pv_rows, t) };
        out.projection_rows = if self.projection_holds {
            camera_rows[1]
        } else {
            blend::mix_rows(&from.projection_rows, &to.projection_rows, t)
        };
        out.camera = CameraMatrices { projection, view };
        out.clear_rgba = blend::mix_all(&from.clear_rgba, &to.clear_rgba, t);
        out.ambient = blend::mix_all(&from.ambient, &to.ambient, t);
        out.mod_lights.copy_from(&to.mod_lights);
        out.mod_lights.blend_from(&from.mod_lights, t);
        // The effect of the newer frame, eased from the same effect's fade in the older one.
        out.screen = to.screen.map(|mut screen| {
            if let Some(before) = from.screen.filter(|before| before.effect == screen.effect) {
                screen.fade = before.fade + (screen.fade - before.fade) * t;
            }
            screen
        });
        out.fade = mix_fade(from.fade, to.fade, t);
        out.card = to.card;
        // Across the hour's wrap the newer time stands.
        out.shader_seconds = if to.shader_seconds < from.shader_seconds {
            to.shader_seconds
        } else {
            from.shader_seconds + (to.shader_seconds - from.shader_seconds) * t
        };
        for (((palette, a), b), ends) in
            out.palette_rows.make_mut().iter_mut().zip(&from.palette_rows).zip(&to.palette_rows).zip(&self.palette)
        {
            *palette = blend::mix_affine_with(ends, a, b, t);
        }
        for ((light, a), b) in out.lights.make_mut().iter_mut().zip(&from.lights).zip(&to.lights) {
            light.rgba = blend::mix_all(&a.rgba, &b.rgba, t);
            light.world_position = blend::mix_all(&a.world_position, &b.world_position, t);
            light.view_position = blend::mix_all(&a.view_position, &b.view_position, t);
        }
        for ((draw, b), plan) in out.draws.make_mut().iter_mut().zip(&to.draws).zip(&self.draws) {
            let a = &from.draws[plan.source];
            let world = mix_transform(&plan.world, &a.world, &b.world, t);
            draw.matrix_rows = match plan.kind {
                Some(RowSource::WorldViewProjection) => {
                    composed_rows(RowSource::WorldViewProjection, &world, &view, &projection)
                }
                Some(RowSource::ViewProjection) => camera_rows[0],
                Some(RowSource::Projection) => camera_rows[1],
                None => blend::mix_rows(&a.matrix_rows, &b.matrix_rows, t),
            };
            draw.world = world;
            draw.material_rgba = blend::mix_all(&a.material_rgba, &b.material_rgba, t);
            draw.place = match (a.place, b.place) {
                (CanvasPlace::Anchored(a), CanvasPlace::Anchored(b)) => CanvasPlace::Anchored(blend::mix(a, b, t)),
                (_, place) => place,
            };
        }
        if let (Some(overlay), Some(a), Some(b)) = (out.overlay.as_mut(), from.overlay.as_ref(), to.overlay.as_ref()) {
            overlay.pv_rows = blend::mix_rows(&a.pv_rows, &b.pv_rows, t);
            overlay.projection_rows = blend::mix_rows(&a.projection_rows, &b.projection_rows, t);
        }
    }
}

/// The screen fade between two frames; without one the picture stands as it is, a fade of 1.
fn mix_fade(from: Option<[f32; 3]>, to: Option<[f32; 3]>, t: f32) -> Option<[f32; 3]> {
    const PLAIN: [f32; 3] = [1.0; 3];
    if from.is_none() && to.is_none() {
        return None;
    }
    Some(blend::mix_all(&from.unwrap_or(PLAIN), &to.unwrap_or(PLAIN), t)).filter(|fade| *fade != PLAIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{PreparedCard, QueuePass, ShaderFamily, VertexSource};
    use openosaka_content::model::{GeometryDef, MaterialDef, MeshDef, PrimitiveMode, ShaderKind, SubmeshDef};

    fn frame<'scene, 'source>(draws: Vec<PreparedDraw<'scene, 'source>>) -> PreparedScene<'scene, 'source> {
        PreparedScene {
            phase: "test",
            producer_id: 1,
            revision: 0,
            camera: CameraMatrices { view: math::IDENTITY, projection: math::IDENTITY },
            projection_rows: [[0.0; 4]; 4],
            pv_rows: [[0.0; 4]; 4],
            draws: draws.into(),
            palette_rows: Vec::new().into(),
            clear_rgba: [0.0; 4],
            clear_depth: 1.0,
            ambient: [0.0; 4],
            lights: Vec::new().into(),
            mod_lights: Default::default(),
            screen: None,
            shader_seconds: 0.0,
            fade: None,
            cloths: Vec::new().into(),
            card: None,
            overlay: None,
            ui: None,
        }
    }

    #[test]
    fn a_screen_fade_and_a_shop_card_follow_the_newer_frame() {
        let lines = ["Card".to_owned()];
        let mut dark = frame(Vec::new());
        dark.fade = Some([0.0, 0.5, 1.0]);
        dark.card = Some(PreparedCard { lines: &lines, price: 300 });
        let plain = frame(Vec::new());
        let mut plan = BlendPlan::default();
        assert!(plan.fit(&dark, &dark));
        // The storage of the last blended frame is written again and again, as a window does.
        let mut shown = dark.clone();
        plan.apply(&dark, &dark, 0.5, &mut shown);
        assert_eq!((shown.fade, shown.card), (dark.fade, dark.card));
        assert!(plan.fit(&dark, &plain));
        plan.apply(&dark, &plain, 0.5, &mut shown);
        assert_eq!((shown.fade, shown.card), (Some([0.5, 0.75, 1.0]), None));
        assert!(plan.fit(&plain, &plain));
        plan.apply(&plain, &plain, 0.5, &mut shown);
        assert_eq!(shown.fade, None);
    }

    #[test]
    fn reordered_instances_interpolate_from_their_own_previous_positions() {
        let submesh = SubmeshDef { material: "m".into(), geometry: "g".into(), material_index: 0, geometry_index: 0 };
        let mesh = MeshDef { name: "mesh".into(), submeshes: vec![submesh.clone()] };
        let geometry = GeometryDef {
            name: "g".into(),
            vertex_count: 0,
            vertex_bytes: Vec::new(),
            index_bytes: Vec::new(),
            index_count: 0,
            mode: PrimitiveMode::Triangles,
            stride: 0,
            mask: 0,
        };
        let material = MaterialDef {
            name: "m".into(),
            shader: ShaderKind::Skinned,
            source_type: 4,
            resource: String::new(),
            source_resource: String::new(),
            rgba: [1.0; 4],
            extra: None,
            bone_names: Vec::new(),
            cloth: None,
            texture_name: None,
            effect: None,
            maps: Vec::new(),
        };
        let draw = PreparedDraw {
            queue_sequence: 1,
            blend_queue_id: Some(BlendQueueId::Scene(1)),
            material_sequence: 0,
            context_slot: 0,
            pass: QueuePass::Primary,
            bucket: 0,
            source_mesh_name: "mesh",
            source_transform_name: "root",
            asset_index: 0,
            mesh_index: 0,
            submesh_index: 0,
            geometry_index: 0,
            material_index: 0,
            mesh: &mesh,
            submesh: &submesh,
            geometry: &geometry,
            material: &material,
            primitive_type: 4,
            first_index: 0,
            index_count: 0,
            vertex_count: 0,
            primitive_count: 0,
            vertex_source: VertexSource::Model,
            cloth_index: None,
            shader_family: ShaderFamily::Static,
            depth_write: true,
            texture_resource_name: None,
            texture_frame: 0,
            texture_frame_id: 0,
            matrix_register_base: 0,
            matrix_rows: [[0.0; 4]; 4],
            perspective_projection: true,
            place: CanvasPlace::Canvas,
            world: math::IDENTITY,
            palette_rows: 0..0,
            material_rgba: [1.0; 4],
            material_extra: None,
            source_flags: [0; 3],
            ambient: [0.0; 4],
            uv_rows: [[0.0; 4]; 2],
            light_index: 0,
            object_light_position: [0.0; 4],
            generated: false,
            balloon_tip: None,
        };
        let mut second = draw.clone();
        second.queue_sequence = 2;
        second.blend_queue_id = Some(BlendQueueId::Scene(2));
        second.world[12] = 100.0;
        let from = frame(vec![draw.clone(), second.clone()]);
        let mut next_first = draw;
        let mut next_second = second;
        next_first.world[12] = 20.0;
        next_second.world[12] = 120.0;
        next_first.queue_sequence = 2;
        next_second.queue_sequence = 1;
        let to = frame(vec![next_second, next_first]);
        let mut plan = BlendPlan::default();
        assert!(plan.fit(&from, &to));
        let mut shown = to.clone();
        plan.apply(&from, &to, 0.5, &mut shown);
        assert_eq!(shown.draws[0].world[12], 110.0);
        assert_eq!(shown.draws[1].world[12], 10.0);
        let mut same_order = to.clone();
        same_order.draws.make_mut().swap(0, 1);
        assert!(plan.fit(&from, &same_order));
        plan.apply(&from, &same_order, 0.5, &mut shown);
        assert_eq!(shown.draws[0].world[12], 10.0);
        assert_eq!(shown.draws[1].world[12], 110.0);

        let mut legacy_from = from.clone();
        let mut legacy_to = same_order.clone();
        for draw in legacy_from.draws.make_mut().iter_mut().chain(legacy_to.draws.make_mut()) {
            draw.blend_queue_id = None;
        }
        assert!(plan.fit(&legacy_from, &legacy_to));
        plan.apply(&legacy_from, &legacy_to, 0.5, &mut shown);
        assert_eq!(shown.draws[0].world[12], 10.0);
        assert_eq!(shown.draws[1].world[12], 110.0);
        for (first, second) in
            [(BlendQueueId::Smoke(1), BlendQueueId::Smoke(2)), (BlendQueueId::ShopWheel(1), BlendQueueId::ShopWheel(2))]
        {
            let mut overlay_from = from.clone();
            let mut overlay_to = to.clone();
            overlay_from.draws.make_mut()[0].blend_queue_id = Some(first);
            overlay_from.draws.make_mut()[1].blend_queue_id = Some(second);
            overlay_to.draws.make_mut()[0].blend_queue_id = Some(second);
            overlay_to.draws.make_mut()[1].blend_queue_id = Some(first);
            assert!(plan.fit(&overlay_from, &overlay_to));
            plan.apply(&overlay_from, &overlay_to, 0.5, &mut shown);
            assert_eq!(shown.draws[0].world[12], 110.0);
            assert_eq!(shown.draws[1].world[12], 10.0);
        }
    }
}
