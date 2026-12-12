//! How the modern dress sits on the body against the original's draping: over the thighs when she sits, over the hips, at the
//! waist, and level at the hem.

use openosaka_core::math::{length, sub};

use super::skin::triangle_distance;
use super::{
    Command, SEED, Session, SessionConfig, SessionError, Vec3, clip, content, dress_vertices, natural_samples, options,
    run, walk,
};

/// The drawn dress of the natural run of `seed` at each of `ticks` (ascending).
fn natural_dress(seed: u32, on: bool, ticks: &[usize]) -> Vec<Vec<Vec3>> {
    natural_samples(seed, on, ticks, |_, session| {
        let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
        dress_vertices(session, points)
    })
}

/// Mean distance (units) of the modern dress from the original's over `ticks` of the natural run of `seed`.
fn drift_from_the_original(seed: u32, ticks: &[usize]) -> f32 {
    let (on, off) = (natural_dress(seed, true, ticks), natural_dress(seed, false, ticks));
    let distances: Vec<f32> =
        on.iter().zip(&off).flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| length(sub(*a, *b)))).collect();
    distances.iter().sum::<f32>() / distances.len() as f32
}

/// The dress must not go backward when she sits, on the bed before lying down and on the chair. The yardstick is the
/// original's dress, its draping: while she sits down and sits (seed 4 on the desk
/// chair from `chairDown00`, seed 7 on the bed from `sleepIn`) the modern skirt must stay where the original's is, on the thighs
/// and over the knees, not under the thighs and behind the knees. Mean distance of the dress vertices from the original's.
/// The skirt must not be kicked under the thighs and behind the knees by the swing that follows her sinking onto the seat, nor
/// caught at the lip of the mattress and thrown over its edge (see [`EXPOSED_LIMIT`]).
const SIT_DRIFT: [(&str, f32); 2] = [("chair", 8.0), ("bed", 8.0)];

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_stays_over_her_thighs_when_she_sits_on_the_chair_and_the_bed() {
    let chair: Vec<usize> = (6450..6950).step_by(50).collect();
    let bed: Vec<usize> = (14100..14420).step_by(40).collect();
    for ((name, limit), (seed, ticks)) in SIT_DRIFT.into_iter().zip([(4, chair), (7, bed)]) {
        let drift = drift_from_the_original(seed, &ticks);
        println!("{name}: the dress is {drift:.2} u from the original's on average while she sits");
        assert!(drift <= limit, "{name}: the skirt is {drift:.2} u from where the original's is (limit {limit})");
    }
}

/// The skirt must lie over her thighs when she kneels at the electric fan (`senpukiOn00`, then `senpuki00`) and when she
/// sits on the floor at the kotatsu (`kotatsuIn00`, then `kotatsu00`), as the original's does, not slip behind them as she
/// goes down and leave her lap bare. Per case: the item that is granted, the two clips, and the tick from which she kneels
/// or sits. The limit is the mean distance of the dress vertices from the original's from then to the end of the run, the
/// same yardstick as [`SIT_DRIFT`].
const FLOOR_SIT: [(&str, &str, [&str; 2], usize); 2] =
    [("fan", "senpuki", ["senpukiOn00", "senpuki00"], 540), ("kotatsu", "kotatsu", ["kotatsuIn00", "kotatsu00"], 540)];
const FLOOR_SIT_DRIFT: f32 = 8.0;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_stays_over_her_thighs_when_she_kneels_at_the_fan_and_sits_at_the_kotatsu() {
    let ticks = 2000;
    for (name, item, clips, from) in FLOOR_SIT {
        let setup = [Command::GrantItem(item.into())];
        let script = [clip(clips[0], 20_000), clip(clips[1], 15_000)];
        let (modern, original) = (run(true, &setup, &script, ticks, true), run(false, &setup, &script, ticks, true));
        let distances: Vec<f32> = modern[from..]
            .iter()
            .zip(&original[from..])
            .step_by(20)
            .flat_map(|(a, b)| a.dress.iter().zip(&b.dress).map(|(a, b)| length(sub(*a, *b))))
            .collect();
        let drift = distances.iter().sum::<f32>() / distances.len() as f32;
        println!("{name}: the dress is {drift:.2} u from the original's on average on the floor");
        assert!(
            drift <= FLOOR_SIT_DRIFT,
            "{name}: the skirt is {drift:.2} u from where the original's is (limit {FLOOR_SIT_DRIFT})"
        );
    }
}

/// The drawn dress and the body mesh vertices (model space) at one sampled update.
type DressAndBody = (Vec<Vec3>, Vec<Vec3>);

/// The body mesh vertices (model space) of the natural run of `seed` at each of `ticks` (ascending), with the drawn dress.
fn natural_dress_and_body(seed: u32, on: bool, ticks: &[usize]) -> Vec<DressAndBody> {
    natural_samples(seed, on, ticks, |_, session| {
        let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
        let dress = dress_vertices(session, points)?;
        Ok((dress, session.body_skin().vertices.iter().map(|vertex| vertex.0).collect()))
    })
}

/// Sat on the bed, no light-blue patch of hip may show under the hem of the modern dress where the original's covers it.
/// A vertex of the body mesh near the waist ring (within `HIP_REACH` units of the pinned points' centre) is
/// exposed when no modern dress vertex is within `COVER_MODERN` units of it while one of the original's is within `COVER_ORIGINAL`
/// (the original's draping is the yardstick of what the hem covers, and the body is the same with and without the setting).
const HIP_REACH: f32 = 45.0;
const COVER_MODERN: f32 = 9.0;
const COVER_ORIGINAL: f32 = 6.0;
/// Most exposed vertices on average over the sit. Measured on the bed: 62 with the bed's side face throwing the skirt caught at its lip
/// over the edge, 3 with the top as the support; the original's own draping leaves none by construction.
const EXPOSED_LIMIT: f32 = 12.0;

/// Mean number of exposed hip vertices (see [`HIP_REACH`]) over `ticks` of the natural run of `seed`.
fn exposed_hips(seed: u32, ticks: &[usize]) -> f32 {
    let (on, off) = (natural_dress_and_body(seed, true, ticks), natural_dress_and_body(seed, false, ticks));
    let counts: Vec<usize> = on
        .iter()
        .zip(&off)
        .map(|((modern, body), (original, _))| {
            // The pinned points are carried the same way with and without the setting.
            let pinned: Vec<Vec3> =
                modern.iter().zip(original).filter(|(a, b)| length(sub(**a, **b)) < 0.05).map(|(a, _)| *a).collect();
            let ring: Vec3 =
                core::array::from_fn(|axis| pinned.iter().map(|p| p[axis]).sum::<f32>() / pinned.len().max(1) as f32);
            let nearest =
                |dress: &[Vec3], vertex: Vec3| dress.iter().map(|p| length(sub(*p, vertex))).fold(f32::MAX, f32::min);
            body.iter()
                .filter(|vertex| length(sub(**vertex, ring)) < HIP_REACH)
                .filter(|vertex| {
                    nearest(modern, **vertex) > COVER_MODERN && nearest(original, **vertex) <= COVER_ORIGINAL
                })
                .count()
        })
        .collect();
    counts.iter().sum::<usize>() as f32 / counts.len() as f32
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hem_covers_her_hips_when_she_sits_on_the_bed_and_the_chair() {
    let chair: Vec<usize> = (6450..6950).step_by(50).collect();
    let bed: Vec<usize> = (14160..14400).step_by(40).collect();
    for (name, seed, ticks) in [("chair", 4, chair), ("bed", 7, bed)] {
        let exposed = exposed_hips(seed, &ticks);
        println!("{name}: {exposed:.1} hip vertices on average are bare where the original's skirt covers them");
        assert!(
            exposed <= EXPOSED_LIMIT,
            "{name}: {exposed:.1} hip vertices are bare under the hem (limit {EXPOSED_LIMIT})"
        );
    }
}

/// The rows of the skirt that [`waist_gaps`] looks at: from `WAIST_BAND.0` to `WAIST_BAND.1` units under the pinned top ring.
const WAIST_BAND: (f32, f32) = (6.0, 22.0);

/// The drawn dress, and the skinned body mesh (position and normal of each vertex, then its triangles), at one sampled update.
type Sampled = (Vec<Vec3>, Vec<(Vec3, Vec3)>, Vec<[u32; 3]>);

/// Per sampled update, the median distance to the skinned body mesh of the dress vertices in the [`WAIST_BAND`] rows, of the
/// modern dress and of the original's (the body is the same with and without the setting, so one mesh serves both).
fn waist_gaps(script: &[Command], ticks: u32) -> Vec<(f32, f32)> {
    let sample = |on: bool| {
        let mut config = SessionConfig::new(SEED);
        config.visual = options(on);
        Session::with(content(), &config, |session: &mut Session<'_>| -> Result<Vec<Sampled>, SessionError> {
            session.command(Command::SetAutonomy(false)).expect("autonomy");
            for command in script {
                session.command(command.clone()).expect("script command");
            }
            let mut seen = Vec::new();
            for t in 0..ticks as usize {
                session.step(1)?;
                if t % 10 != 0 {
                    continue;
                }
                let points = session.physics().cloth.first().map_or(0, |piece| piece.pinned + piece.loose);
                let mesh = session.body_skin();
                seen.push((dress_vertices(session, points)?, mesh.vertices, mesh.triangles));
            }
            Ok(seen)
        })
        .expect("the session runs")
    };
    let (modern, original) = (sample(true), sample(false));
    let median = |dress: &[Vec3], skin: &[(Vec3, Vec3)], triangles: &[[u32; 3]]| {
        let ring = dress.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        let band: Vec<Vec3> =
            dress.iter().copied().filter(|p| p[1] >= ring - WAIST_BAND.1 && p[1] < ring - WAIST_BAND.0).collect();
        let mut gaps: Vec<f32> = band
            .iter()
            .map(|&p| {
                let at = |i: u32| skin[i as usize].0;
                triangles
                    .iter()
                    .map(|t| triangle_distance(p, at(t[0]), at(t[1]), at(t[2])))
                    .fold(f32::INFINITY, f32::min)
            })
            .collect();
        gaps.sort_by(f32::total_cmp);
        gaps[gaps.len() / 2]
    };
    modern
        .iter()
        .zip(&original)
        .map(|((a, skin, triangles), (b, ..))| (median(a, skin, triangles), median(b, skin, triangles)))
        .collect()
}

/// The dress must not make a gap between the body and the waist, which would make her look to have a big waist.
/// The dress vertices 6 to 22 units under the waist ring (the first rows of the skirt) must hug the skinned body mesh
/// at least as close as the original's do, standing and walking (an unsigned distance: a vertex inside the body counts as a small
/// gap, which the skin gate above rules out).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_hugs_the_waist_standing_and_walking() {
    let script = [clip("stand", 400), walk(300.0, 200.0), walk(150.0, 350.0), clip("stand", 400)];
    let gaps = waist_gaps(&script, 1600);
    let (modern, original) = (
        gaps.iter().map(|g| g.0).sum::<f32>() / gaps.len() as f32,
        gaps.iter().map(|g| g.1).sum::<f32>() / gaps.len() as f32,
    );
    println!("waist: the modern skirt stands {modern:.2} u off the skin on average, the original's {original:.2} u");
    assert!(modern <= original, "the skirt stands {modern:.2} u off the waist, the original's {original:.2} u");
}

/// Per vertex of the dress at rest (the first update: she stands facing +x, so the skirt is symmetric about a plane of constant
/// z), the vertex that mirrors it: the one nearest to its reflection (a seam vertex that is its own twin mirrors itself).
fn mirror_partners(rest: &[Vec3]) -> Vec<usize> {
    let axis = rest.iter().map(|p| p[2]).sum::<f32>() / rest.len() as f32;
    rest.iter()
        .map(|p| {
            let reflected = [p[0], p[1], 2.0 * axis - p[2]];
            (0..rest.len())
                .min_by(|&a, &b| length(sub(rest[a], reflected)).total_cmp(&length(sub(rest[b], reflected))))
                .unwrap_or(0)
        })
        .collect()
}

/// How lopsided the hem is: the vertices of the hem ring (the lowest ones at rest) against their mirror partners, the mean and
/// the largest difference in height (units).
fn hem_lopsidedness(dress: &[Vec3], hem: &[usize], partners: &[usize]) -> (f32, f32) {
    let gaps: Vec<f32> = hem.iter().map(|&i| (dress[i][1] - dress[partners[i]][1]).abs()).collect();
    (gaps.iter().sum::<f32>() / gaps.len() as f32, gaps.iter().copied().fold(0.0, f32::max))
}

/// Most the modern hem may be more lopsided, on average over the ring, than the original's in the same update (units). The
/// original's own hem tilts with some poses (up to 4 u sitting down); a hand at the hip or at her side must add none of its own.
/// The skin pass keeps the fingers off the skin: a hand at the hip or standing up beside the desk adds no lopsidedness.
const HEM_EXCESS_MEAN: f32 = 1.0;
/// Most that one hem vertex may be more lopsided than the original's worst in the same update (units).
const HEM_EXCESS_VERTEX: f32 = 3.0;

/// A hand beside the skirt must not lift it. The skin
/// pass held the dress outside the vertices of the hand's fingers and thumb (their bones were not among the arm bones the dress
/// ignores), which pushed the hem up on the side of the hand. The natural runs of seed 42 (`hiji00`, a hand at the hip, updates
/// 640-700) and seed 4 (`chairUp00`, standing beside the desk, updates 9300-9480), sampled every few updates.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_hand_at_her_side_does_not_lift_the_hem_on_that_side() {
    let mut failures = Vec::new();
    for (name, seed, window) in
        [("hand at the hip", 42, (640..=700).step_by(4)), ("standing up", 4, (9300..=9480).step_by(6))]
    {
        let ticks: Vec<usize> = std::iter::once(0).chain(window).collect();
        let (original, modern) = (natural_dress(seed, false, &ticks), natural_dress(seed, true, &ticks));
        let partners = mirror_partners(&original[0]);
        let floor = original[0].iter().map(|p| p[1]).fold(f32::MAX, f32::min);
        let hem: Vec<usize> = (0..original[0].len()).filter(|&i| original[0][i][1] < floor + 0.2).collect();
        let (mut mean, mut vertex) = (f32::MIN, f32::MIN);
        for (off, on) in original.iter().zip(&modern).skip(1) {
            let (original, modern) = (hem_lopsidedness(off, &hem, &partners), hem_lopsidedness(on, &hem, &partners));
            mean = mean.max(modern.0 - original.0);
            vertex = vertex.max(modern.1 - original.1);
        }
        println!(
            "{name}: the modern hem is at most {mean:.2} u (mean) and {vertex:.2} u (worst vertex) more lopsided than the original's"
        );
        if mean > HEM_EXCESS_MEAN || vertex > HEM_EXCESS_VERTEX {
            failures.push(format!("{name}: {mean:.2} u mean, {vertex:.2} u vertex"));
        }
    }
    assert!(failures.is_empty(), "a hand lifts the hem on its side: {failures:?}");
}
