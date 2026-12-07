//! What an observer can read of the presentation physics and the transition layer: how far each garment is from the
//! body that pins it, what the collider world did and what the secondary physics cost, where the hair is and whether
//! it (or the dress) is inside the body or the room, and how far the presented body is from the authoritative one.
//! Nothing here changes the simulation, and the simulation never depends on it.

use openosaka_core::math::{Mat4, Vec3, length, local_matrix, multiply, sub};
use openosaka_scene::physics::{GarmentCost, Penetration, SecondaryStats};

use super::autonomous::Autonomous;

/// Where the hair is: the nine free guides, which fix every drawn strand (a strand is drawn from guide directions only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HairView {
    /// The free guides (`1 2 4 5 7 9 11 13 15` of the 16 hair nodes) in the local space of the head, as of the last
    /// update; `None` when the head's matrix cannot be inverted.
    pub guides: Option<[[f32; 3]; 9]>,
    /// The seven anchored roots (`0 3 6 8 10 12 14`) in the same space and units: what the strands hang from.
    pub roots: Option<[[f32; 3]; 7]>,
    /// The guides and segment middles (with the strand's half-width) against the shoulders, arms, torso and the room;
    /// `None` while `secondary_physics` is off.
    pub penetration: Option<Penetration>,
}

/// One dynamic garment: the largest distance of a loose point from the centroid of its pinned points, in world units.
/// Ordinary play stays below about 55; a value in the hundreds is a garment stretched across the room.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClothPiece {
    /// The largest distance of a loose garment point from the centroid of its pinned points.
    pub reach: f32,
    /// Points the body pins (never moved by a contact).
    pub pinned: usize,
    /// Points the physics moves.
    pub loose: usize,
    /// Mean of the pinned points, world units (zero without any).
    pub pinned_centre: [f32; 3],
    /// Mean of the loose points, world units (zero without any): trailing the pinned centre is how far the garment
    /// lags the body.
    pub loose_centre: [f32; 3],
    /// The loose points against the body and the room; `None` while `secondary_physics` is off.
    pub penetration: Option<Penetration>,
    /// What this garment's modern stages cost so far; `None` while `secondary_physics` is off.
    pub cost: Option<GarmentCost>,
}

/// How far the presented body (what is drawn, after the transition layer) is from the authoritative one (what the
/// simulation poses), as the distance between corresponding joints in world space. Zero without smoothed transitions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyDeviation {
    /// Mean joint distance, world units.
    pub mean: f32,
    /// Largest joint distance, world units.
    pub max: f32,
}

/// The physics and transition summary of the world as it is now ([`super::session::Session::physics`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Physics {
    /// Every dynamic garment, in scene order.
    pub cloth: Vec<ClothPiece>,
    /// The state digest of the hair and of each garment (`AutonomousScene::secondary_digest`): two runs of one build
    /// agree on the secondary physics when they agree on every word.
    pub digest: Vec<u64>,
    /// The presented body against the authoritative one.
    pub body: BodyDeviation,
    /// Where the hair is and whether it is inside the body.
    pub hair: HairView,
    /// What the collider world did and cost so far (`None` while `secondary_physics` is off).
    pub secondary: Option<SecondaryStats>,
    /// The colliders a mod's models named and lacked when the collider world was last built, one `warning: <layer>/<model>:
    /// collider <what> skipped: <reason>` line each (empty when nothing was lost or `secondary_physics` is off).
    pub skipped: Vec<String>,
    /// How many room volumes the collider world holds (`None` while `secondary_physics` is off).
    pub volumes: Option<usize>,
}

impl Physics {
    /// The largest garment reach, `0` without a garment.
    pub fn cloth_reach(&self) -> f32 {
        self.cloth.iter().map(|piece| piece.reach).fold(0.0, f32::max)
    }
}

/// Reads the physics and transition summary of `world` (`&mut`: measuring the hair skins it).
pub(super) fn read(world: &mut Autonomous<'_>) -> Physics {
    let mut cloth = cloth_pieces(world);
    if let Some(found) = world.scene.cloth_penetrations() {
        for (piece, penetration) in cloth.iter_mut().zip(found) {
            piece.penetration = Some(penetration);
        }
    }
    if let Some(costs) = world.scene.cloth_costs() {
        for (piece, cost) in cloth.iter_mut().zip(costs) {
            piece.cost = Some(cost);
        }
    }
    Physics {
        cloth,
        digest: world.scene.secondary_digest(),
        body: body_deviation(world),
        hair: HairView {
            guides: world.scene.hair_guides_head_local().ok(),
            roots: world.scene.hair_roots_head_local().ok(),
            penetration: world.scene.hair_penetration(),
        },
        secondary: world.scene.secondary_stats(),
        skipped: world.skipped.clone(),
        volumes: world.scene.secondary_volumes(),
    }
}

/// The points the body pins (`loose` false).
fn pinned_points<'a>(points: &'a [Vec3], loose: &'a [bool]) -> impl Iterator<Item = Vec3> + 'a {
    points.iter().zip(loose).filter(|(_, loose)| !**loose).map(|(point, _)| *point)
}

/// The points the physics moves (`loose` true).
fn loose_points<'a>(points: &'a [Vec3], loose: &'a [bool]) -> impl Iterator<Item = Vec3> + 'a {
    points.iter().zip(loose).filter(|(_, loose)| **loose).map(|(point, _)| *point)
}

/// Mean of `points`, zero without any.
fn mean(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        [0.0; 3]
    } else {
        [0, 1, 2].map(|axis| points.iter().map(|point| point[axis]).sum::<f32>() / points.len() as f32)
    }
}

/// The largest distance of a loose point from the centroid of the pinned ones; `0` without a pinned point. Walks the
/// points without allocating.
fn piece_reach(points: &[Vec3], loose: &[bool]) -> f32 {
    let pinned = pinned_points(points, loose).count();
    if pinned == 0 {
        return 0.0;
    }
    let centre =
        [0, 1, 2].map(|axis| pinned_points(points, loose).map(|point| point[axis]).sum::<f32>() / pinned as f32);
    loose_points(points, loose).map(|point| length(sub(point, centre))).fold(0.0, f32::max)
}

/// The largest reach of any garment of the scene, `0` without a garment.
pub(crate) fn cloth_reach(world: &Autonomous<'_>) -> f32 {
    world.scene.cloth_states().map(|(points, loose)| piece_reach(points, loose)).fold(0.0, f32::max)
}

/// The reach of every garment of the scene.
pub(crate) fn cloth_pieces(world: &Autonomous<'_>) -> Vec<ClothPiece> {
    world
        .scene
        .cloth_states()
        .map(|(points, loose)| {
            let pinned: Vec<_> = pinned_points(points, loose).collect();
            let loose_points: Vec<_> = loose_points(points, loose).collect();
            ClothPiece {
                reach: piece_reach(points, loose),
                pinned: pinned.len(),
                loose: loose_points.len(),
                pinned_centre: mean(&pinned),
                loose_centre: mean(&loose_points),
                penetration: None,
                cost: None,
            }
        })
        .collect()
}

/// The translation of a world matrix.
fn translation(matrix: &Mat4) -> Vec3 {
    [matrix[12], matrix[13], matrix[14]]
}

/// Joint distances between the presented and the authoritative body (the instance placement included).
pub(crate) fn body_deviation(world: &Autonomous<'_>) -> BodyDeviation {
    let actor = world.sim.actor();
    let pose = &actor.pose;
    let bones = pose.osaka();
    if !world.visual.smooth_transitions
        || !world.transition.evaluable()
        || world.transition.samples().len() != bones.len()
    {
        return BodyDeviation::default();
    }
    let place = |instance: &[f32; 9], local: &dyn Fn(usize) -> [f32; 9]| -> Vec<Mat4> {
        let mut world_matrices: Vec<Mat4> = Vec::with_capacity(bones.len());
        for bone in 0..bones.len() {
            let matrix = local_matrix(&local(bone));
            let parent = pose.parent(bone).map_or_else(|| local_matrix(instance), |parent| world_matrices[parent]);
            world_matrices.push(multiply(&matrix, &parent));
        }
        world_matrices
    };
    let presented = place(&world.transition.presented_instance(), &|bone| world.transition.samples()[bone].scalars);
    let authoritative = place(&actor.instance, &|bone| *bones[bone].scalars());
    let distances = presented.iter().zip(&authoritative).map(|(a, b)| length(sub(translation(a), translation(b))));
    let (sum, max) = distances.fold((0.0_f32, 0.0_f32), |(sum, max), distance| (sum + distance, max.max(distance)));
    BodyDeviation { mean: if bones.is_empty() { 0.0 } else { sum / bones.len() as f32 }, max }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_is_the_farthest_loose_point_from_the_pinned_centroid() {
        let points = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 3.0, 0.0], [1.0, -4.0, 0.0]];
        let loose = [false, false, true, true];
        // The pinned centroid is (1, 0, 0); the loose points are 3 and 4 away from it.
        assert_eq!(piece_reach(&points, &loose), 4.0);
        assert_eq!(mean(&pinned_points(&points, &loose).collect::<Vec<_>>()), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_garment_without_pins_or_without_loose_points_has_no_reach() {
        let points = [[5.0, 5.0, 5.0], [9.0, 9.0, 9.0]];
        assert_eq!(piece_reach(&points, &[true, true]), 0.0);
        assert_eq!(piece_reach(&points, &[false, false]), 0.0);
        assert_eq!(mean(&[]), [0.0; 3]);
    }

    #[test]
    fn the_translation_of_a_matrix_is_its_last_row() {
        let mut matrix = [0.0; 16];
        matrix[12..15].copy_from_slice(&[1.0, 2.0, 3.0]);
        assert_eq!(translation(&matrix), [1.0, 2.0, 3.0]);
    }
}
