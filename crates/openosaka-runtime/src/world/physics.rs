//! What an observer can read of the presentation physics and the transition layer: how far each garment is from the
//! body that pins it, what the collider world did and what the secondary physics cost, where the hair is and whether
//! it (or the dress) is inside the body or the room, and how far the presented body is from the authoritative one.
//! Nothing here changes the simulation, and the simulation never depends on it.

#[cfg(feature = "modern-physics")]
use openosaka_scene::scene::{GarmentCost, Penetration, SecondaryStats};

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
    #[cfg(feature = "modern-physics")]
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
    #[cfg(feature = "modern-physics")]
    pub penetration: Option<Penetration>,
    /// What this garment's modern stages cost so far; `None` while `secondary_physics` is off.
    #[cfg(feature = "modern-physics")]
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
    #[cfg(feature = "modern-physics")]
    pub secondary: Option<SecondaryStats>,
    /// The colliders a mod's models named and lacked when the collider world was last built, one `warning: <layer>/<model>:
    /// collider <what> skipped: <reason>` line each (empty when nothing was lost or `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
    pub skipped: Vec<String>,
    /// How many room volumes the collider world holds (`None` while `secondary_physics` is off).
    #[cfg(feature = "modern-physics")]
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
    #[cfg_attr(
        not(feature = "modern-physics"),
        expect(unused_mut, reason = "only the modern-physics build writes the penetration")
    )]
    let mut cloth = cloth_pieces(world);
    #[cfg(feature = "modern-physics")]
    if let Some(found) = world.scene.cloth_penetrations() {
        for (piece, penetration) in cloth.iter_mut().zip(found) {
            piece.penetration = Some(penetration);
        }
    }
    #[cfg(feature = "modern-physics")]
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
            #[cfg(feature = "modern-physics")]
            penetration: world.scene.hair_penetration(),
        },
        #[cfg(feature = "modern-physics")]
        secondary: world.scene.secondary_stats(),
        #[cfg(feature = "modern-physics")]
        skipped: world.skipped.clone(),
        #[cfg(feature = "modern-physics")]
        volumes: world.scene.secondary_volumes(),
    }
}

/// The reach of every garment of the scene.
pub(super) fn cloth_pieces(world: &Autonomous<'_>) -> Vec<ClothPiece> {
    world
        .scene
        .cloth_states()
        .map(|(points, loose)| {
            let pinned: Vec<_> =
                points.iter().zip(loose).filter(|(_, loose)| !**loose).map(|(point, _)| *point).collect();
            let mean = |points: &[[f32; 3]]| {
                if points.is_empty() {
                    [0.0; 3]
                } else {
                    [0, 1, 2].map(|axis| points.iter().map(|point| point[axis]).sum::<f32>() / points.len() as f32)
                }
            };
            let loose_points: Vec<_> =
                points.iter().zip(loose).filter(|(_, loose)| **loose).map(|(point, _)| *point).collect();
            let pinned_centre = mean(&pinned);
            let reach = if pinned.is_empty() {
                0.0
            } else {
                loose_points
                    .iter()
                    .map(|point| {
                        ((point[0] - pinned_centre[0]).powi(2)
                            + (point[1] - pinned_centre[1]).powi(2)
                            + (point[2] - pinned_centre[2]).powi(2))
                        .sqrt()
                    })
                    .fold(0.0, f32::max)
            };
            ClothPiece {
                reach,
                pinned: pinned.len(),
                loose: loose_points.len(),
                pinned_centre,
                loose_centre: mean(&loose_points),
                #[cfg(feature = "modern-physics")]
                penetration: None,
                #[cfg(feature = "modern-physics")]
                cost: None,
            }
        })
        .collect()
}

/// Joint distances between the presented and the authoritative body (the instance placement included).
#[cfg(feature = "modern-visuals")]
pub(super) fn body_deviation(world: &Autonomous<'_>) -> BodyDeviation {
    use openosaka_core::math::{Mat4, local_matrix, multiply};

    let actor = world.sim.actor();
    let pose = &actor.pose;
    let bones = pose.osaka();
    if !world.visual.smooth_transitions || world.transition.samples().len() != bones.len() {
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
    let distances = presented
        .iter()
        .zip(&authoritative)
        .map(|(a, b)| ((a[12] - b[12]).powi(2) + (a[13] - b[13]).powi(2) + (a[14] - b[14]).powi(2)).sqrt());
    let (sum, max) = distances.fold((0.0_f32, 0.0_f32), |(sum, max), distance| (sum + distance, max.max(distance)));
    BodyDeviation { mean: if bones.is_empty() { 0.0 } else { sum / bones.len() as f32 }, max }
}

/// Without `modern-visuals` the presented body is the authoritative one.
#[cfg(not(feature = "modern-visuals"))]
pub(super) fn body_deviation(_world: &Autonomous<'_>) -> BodyDeviation {
    BodyDeviation::default()
}
