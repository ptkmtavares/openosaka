use super::blend;
use crate::camera::CameraMatrices;
use crate::scene::{PreparedDraw, PreparedScene, SceneAssets, shader_rows};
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

/// What makes a draw the same draw in two frames of one producer: the queue row, material, mesh and submesh it comes
/// from. The depth bucket is left out: it follows the camera, so a turn of the camera reorders draws without changing them.
type DrawIdentity = (u32, u64, u64, usize, usize, usize);

fn draw_identity(draw: &PreparedDraw<'_, '_>) -> DrawIdentity {
    (
        draw.context_slot,
        draw.queue_sequence,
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
    if from.iter().zip(to).all(|(a, b)| same_draw(a, b)) {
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

/// The three ways a draw's `matrix_rows` derive from the camera and the draw's world transform.
fn composed_rows(kind: u8, world: &Mat4, view: &Mat4, projection: &Mat4) -> [[f32; 4]; 4] {
    match kind {
        0 => shader_rows(&math::multiply(&math::multiply(world, view), projection)),
        1 => shader_rows(&math::multiply(view, projection)),
        _ => shader_rows(projection),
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
    kind: Option<u8>,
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
        if let (Some(a), Some(b)) = (&from.cloth, &to.cloth)
            && !a.blendable(b)
        {
            return false;
        }
        let holds = |kind: u8, from_rows: &[[f32; 4]; 4], to_rows: &[[f32; 4]; 4]| {
            let holds = |camera: &CameraMatrices, rows: &[[f32; 4]; 4]| {
                composed_rows(kind, &math::identity(), &camera.view, &camera.projection) == *rows
            };
            holds(&from.camera, from_rows) && holds(&to.camera, to_rows)
        };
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
                kind: (0..3).find(|&kind| {
                    composed_rows(kind, &a.world, &from.camera.view, &from.camera.projection) == a.matrix_rows
                        && composed_rows(kind, &b.world, &to.camera.view, &to.camera.projection) == b.matrix_rows
                }),
            }
        }));
        self.palette.extend(from.palette_rows.iter().zip(&to.palette_rows).map(|(a, b)| blend::AffineEnds::new(a, b)));
        self.view = TransformEnds::new(&from.camera.view, &to.camera.view);
        self.pv_holds = holds(1, &from.pv_rows, &to.pv_rows);
        self.projection_holds = holds(2, &from.projection_rows, &to.projection_rows);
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
        // A scene's `cloth` is the first of its `cloths`, one shared buffer: blend it once. Dropping `out.cloth` first
        // keeps that buffer unshared, so it is reused.
        let one_buffer = matches!(
            (&from.cloth, &to.cloth, from.cloths.first(), to.cloths.first()),
            (Some(a), Some(b), Some(first_a), Some(first_b)) if a.same_output(first_a) && b.same_output(first_b)
        );
        if one_buffer {
            out.cloth = None;
        } else {
            match (&from.cloth, &to.cloth) {
                (Some(a), Some(b)) => a.blend_into(b, t, out.cloth.get_or_insert_with(|| b.clone())),
                _ => out.cloth.clone_from(&to.cloth),
            }
        }
        let cloths = out.cloths.make_mut();
        cloths.truncate(to.cloths.len());
        let kept_cloths = cloths.len();
        cloths.extend_from_slice(&to.cloths[kept_cloths..]);
        for ((a, b), cloth) in from.cloths.iter().zip(&to.cloths).zip(cloths.iter_mut()) {
            a.blend_into(b, t, cloth);
        }
        if one_buffer {
            out.cloth = out.cloths.first().cloned();
        }
        out.revision = NEXT_BLEND_REVISION.fetch_add(1, Ordering::Relaxed);
        self.written.store(out.revision, Ordering::Relaxed);
        let (view, projection) = (
            mix_transform(&self.view, &from.camera.view, &to.camera.view, t),
            blend::mix_all(&from.camera.projection, &to.camera.projection, t),
        );
        out.pv_rows = if self.pv_holds {
            composed_rows(1, &math::identity(), &view, &projection)
        } else {
            blend::mix_rows(&from.pv_rows, &to.pv_rows, t)
        };
        out.projection_rows = if self.projection_holds {
            shader_rows(&projection)
        } else {
            blend::mix_rows(&from.projection_rows, &to.projection_rows, t)
        };
        out.camera = CameraMatrices { projection, view };
        out.clear_rgba = blend::mix_all(&from.clear_rgba, &to.clear_rgba, t);
        out.ambient = blend::mix_all(&from.ambient, &to.ambient, t);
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
                Some(kind) => composed_rows(kind, &world, &view, &projection),
                None => blend::mix_rows(&a.matrix_rows, &b.matrix_rows, t),
            };
            draw.world = world;
            draw.material_rgba = blend::mix_all(&a.material_rgba, &b.material_rgba, t);
        }
        if let (Some(overlay), Some(a), Some(b)) = (out.overlay.as_mut(), from.overlay.as_ref(), to.overlay.as_ref()) {
            overlay.pv_rows = blend::mix_rows(&a.pv_rows, &b.pv_rows, t);
            overlay.projection_rows = blend::mix_rows(&a.projection_rows, &b.projection_rows, t);
        }
    }
}
