//! How the hair and the dress move: the trail while she walks and the settling on a stop, the drape, the bell of the skirt and
//! the hang of the back hair.

use openosaka_core::math::{dot, length, sub};

use super::{REFERENCE, REFERENCE_TICKS, Tick, Vec3, mean};

/// Mean of the free hair guides in the head frame.
fn hair_centre(tick: &Tick) -> Vec3 {
    mean(&tick.guides)
}

/// How far the loose centre of the first garment trails the pinned one, world frame.
fn dress_offset(tick: &Tick) -> Vec3 {
    let piece = &tick.cloth[0];
    sub(piece.loose_centre, piece.pinned_centre)
}

/// The response of one garment to the last walk of the reference run: the lag while she walks steadily, how far the
/// garment swings past its rest when she stops, and how many updates it needs to settle.
#[derive(Debug)]
struct Response {
    /// Units the garment lags behind its rest while walking steadily.
    trail: f32,
    /// Units it swings past its rest after the stop, as a share of the trail.
    overshoot: f32,
    /// Updates after the stop until it stays within a tenth of the trail of its rest.
    settled: usize,
    /// Sign changes of the offset along the lag direction after the stop larger than `CROSSING_FLOOR`: one short swing is
    /// one crossing, jelly ringing is two or more.
    crossings: usize,
}

/// `centre` gives the garment's position per tick. The last walk of the run ends at tick `stop`.
fn response(ticks: &[Tick], centre: impl Fn(&Tick) -> Vec3) -> Response {
    let stop = ticks.iter().rposition(|tick| tick.action.as_deref() == Some("walk")).expect("the run walks") + 1;
    let series: Vec<Vec3> = ticks.iter().map(&centre).collect();
    let steady = mean(&series[stop - 60..stop - 10]);
    let rest = mean(&series[stop + 250..stop + 300]);
    let lag = sub(steady, rest);
    let trail = length(lag);
    let along = |position: Vec3| dot(sub(position, rest), lag) / trail.max(f32::MIN_POSITIVE);
    let overshoot = -(stop..stop + 250).map(|t| along(series[t])).fold(f32::INFINITY, f32::min).min(0.0) / trail;
    let settled =
        (stop..stop + 250).rev().find(|&t| length(sub(series[t], rest)) > 0.1 * trail).map_or(0, |t| t + 1 - stop);
    let mut crossings = 0;
    let mut side = 1.0_f32;
    for &position in &series[stop..stop + 250] {
        let now = along(position);
        if now.abs() > CROSSING_FLOOR && now.signum() != side {
            crossings += 1;
            side = now.signum();
        }
    }
    Response { trail, overshoot, settled, crossings }
}

/// Offsets smaller than this (units) are the solver at rest, not a visible swing past it.
const CROSSING_FLOOR: f32 = 0.25;
/// While she walks the hair and the dress must sway
/// visibly, at least 3 u for the dress (3% of her height: a few pixels of the strip at the game's camera) and 8 u for the hair (it
/// trails ~11 u) - the dress trails ~5 u because the legs and the skin of the body (never crossed) shorten what a skirt can lag; on a stop, one short swing at
/// most (at most `OVERSHOOT_UNITS` past its rest: 1.5% of her height, at most one visible zero crossing) and settled within ~30 updates.
const HAIR_TRAIL_MIN: f32 = 8.0;
const DRESS_TRAIL_MIN: f32 = 3.0;
const OVERSHOOT_UNITS: f32 = 1.5;
/// ... and at most this share of the trail (measured: hair 1%, dress 12%).
const OVERSHOOT_SHARE: f32 = 0.25;
const SETTLE_UPDATES: usize = 32;
const MAX_CROSSINGS: usize = 1;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hair_and_the_dress_trail_a_little_and_settle_when_she_stops() {
    let (off, on) = &*REFERENCE;
    let seen = [
        ("hair", HAIR_TRAIL_MIN, response(off, hair_centre), response(on, hair_centre)),
        ("dress", DRESS_TRAIL_MIN, response(off, dress_offset), response(on, dress_offset)),
    ];
    for (name, _, original, modern) in &seen {
        println!("{name}: original {original:?}, modern {modern:?}");
    }
    for (name, floor, _, modern) in seen {
        assert!(modern.trail >= floor, "{name} trails {:.2} u, need at least {floor:.1} u", modern.trail);
        let swing = modern.overshoot * modern.trail;
        assert!(swing <= OVERSHOOT_UNITS, "{name} swings {swing:.2} u past its rest on a stop");
        assert!(
            modern.overshoot <= OVERSHOOT_SHARE,
            "{name} swings past its rest by {:.0}% of its trail",
            100.0 * modern.overshoot
        );
        assert!(modern.settled <= SETTLE_UPDATES, "{name} needs {} updates to settle", modern.settled);
        assert!(modern.crossings <= MAX_CROSSINGS, "{name} rings ({} zero crossings)", modern.crossings);
    }
}

/// While she stands at the end of the run the modern dress hangs where the original one does: its loose centre (against
/// the pinned one) within 6 units, and its reach (the farthest loose point from the pinned centre) within 6 units.
const DRAPE: f32 = 6.0;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_modern_dress_keeps_the_drape_of_the_original() {
    let (off, on) = &*REFERENCE;
    let rest = REFERENCE_TICKS as usize - 300..REFERENCE_TICKS as usize - 1;
    let centre = |ticks: &[Tick]| mean(&ticks[rest.clone()].iter().map(dress_offset).collect::<Vec<_>>());
    let reach = |ticks: &[Tick]| ticks[rest.clone()].iter().map(|tick| tick.cloth[0].reach).fold(0.0, f32::max);
    let shift = length(sub(centre(on), centre(off)));
    let (reach_off, reach_on) = (reach(off), reach(on));
    println!("drape: centre {shift:.2} u apart, reach original {reach_off:.1} modern {reach_on:.1}");
    assert!(shift <= DRAPE, "the standing dress hangs {shift:.1} u from the original's");
    assert!((reach_on - reach_off).abs() <= DRAPE, "reach {reach_on:.1}, the original's {reach_off:.1}");
}

/// The back hair hangs along gravity at rest (the tips of the back hair must not be raised). At
/// rest every back guide's root-to-tip direction is within `HAIR_REST_ANGLE` of the vertical in the head frame (the head is
/// upright then: the strands hang by their weight; what the shoulders and the back push aside is a few degrees), and at no
/// time does a tip rise above its root. Measured: 0 degrees at rest; 40-45 degrees while she walks (the strands stream behind
/// her), 19-22 eight updates after a stop.
const HAIR_REST_ANGLE: f32 = 10.0;
/// A back tip may be this far above its root (units) before it counts as raised: the pose of the strand, not noise.
const HAIR_RAISE_SLACK: f32 = 1.0;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_back_hair_hangs_down_at_rest_and_never_rises_above_its_roots() {
    let (_, on) = &*REFERENCE;
    // Back guides are the free guides 4..9 (7 9 11 13 15); their roots are the anchors 2..7 (6 8 10 12 14).
    let rise = |tick: &Tick, guide: usize| tick.guides[guide][1] - tick.roots[guide - 2][1];
    let angle = |tick: &Tick, guide: usize| {
        let along = sub(tick.guides[guide], tick.roots[guide - 2]);
        (-along[1] / length(along)).clamp(-1.0, 1.0).acos().to_degrees()
    };
    let rest = &on[on.len() - 50..];
    let worst_rest = rest.iter().flat_map(|tick| (4..9).map(|guide| angle(tick, guide))).fold(0.0_f32, f32::max);
    let highest = on.iter().flat_map(|tick| (4..9).map(|guide| rise(tick, guide))).fold(f32::MIN, f32::max);
    println!(
        "back hair: worst angle from the vertical at rest {worst_rest:.1} deg, highest tip above its root {highest:.2} u"
    );
    assert!(worst_rest <= HAIR_REST_ANGLE, "the back hair stands {worst_rest:.1} deg off the vertical at rest");
    assert!(highest <= HAIR_RAISE_SLACK, "a back tip rises {highest:.2} u above its root");
}

/// On a stop the skirt keeps its bell, it does not flatten into a swung-back plate. The hem (the lowest
/// third of the vertices at rest) is a ring; its narrowest horizontal spread (the smaller principal axis of the ring's
/// vertices) must stay at least `BELL_SHARE` of what it is standing before she walks, from the stop on for 40 updates. A flap
/// swung against her legs measured 0.3-0.4 of it with a dress that had no skin pass.
const BELL_SHARE: f32 = 0.6;

fn narrowest_spread(points: &[Vec3]) -> f32 {
    let n = points.len() as f32;
    let centre = mean(points);
    let (mut xx, mut xz, mut zz) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, z) = (p[0] - centre[0], p[2] - centre[2]);
        (xx, xz, zz) = (xx + x * x, xz + x * z, zz + z * z);
    }
    let (xx, xz, zz) = (xx / n, xz / n, zz / n);
    let middle = 0.5 * (xx + zz);
    let radius = (0.25 * (xx - zz) * (xx - zz) + xz * xz).sqrt();
    (middle - radius).max(0.0).sqrt()
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_skirt_keeps_its_bell_on_a_stop() {
    let (_, on) = &*REFERENCE;
    let standing = &on[20];
    let mut order: Vec<usize> = (0..standing.dress.len()).collect();
    order.sort_by(|&a, &b| standing.dress[a][1].total_cmp(&standing.dress[b][1]));
    let hem = &order[..order.len() / 3];
    let spread = |tick: &Tick| narrowest_spread(&hem.iter().map(|&vertex| tick.dress[vertex]).collect::<Vec<_>>());
    let rest = spread(standing);
    let stop = on.iter().rposition(|tick| tick.action.as_deref() == Some("walk")).expect("she walks") + 1;
    let worst = on[stop..stop + 40].iter().map(spread).fold(f32::INFINITY, f32::min);
    println!(
        "bell: standing {rest:.2} u, narrowest in the 40 updates after the stop {worst:.2} u ({:.2})",
        worst / rest
    );
    assert!(worst >= BELL_SHARE * rest, "the skirt flattens to {worst:.2} u of {rest:.2} u on a stop");
}
