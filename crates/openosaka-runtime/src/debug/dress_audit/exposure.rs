//! M5, what a camera in the room can see of the skin the skirt should hide, and the gate on it: a skirt that stays up, or on
//! the wrong side of her, for longer than a passing fold.

use openosaka_core::math::{add, dot, scale};

use super::geometry::{Box3, hit_ray, triangle_boxes};
use super::stats::clip_label;
use super::{Cfg, Mode, Moment, RunOut, Setup, V};

/// The directions the room's camera can look from: elevation (radians) and how many turns around her at that height.
const VIEWS: [(f32, u32); 3] = [(0.2, 8), (0.7, 8), (1.1, 4)];
/// Smallest cosine between the normal of the skin and a view: skin seen edge-on shows nothing.
const FACING_VIEW: f32 = 0.25;
/// How far off the skin a view starts (world units): over the triangles of the vertex itself.
const VIEW_START: f32 = 0.4;
/// Length of a view (world units): past the far side of the skirt and of her legs.
const VIEW_REACH: f32 = 70.0;
/// Free views that make a vertex seen: one alone is a slit between two folds.
const SEEN_VIEWS: usize = 2;
/// Share of the hips (percent of their vertices) in sight above which she is exposed.
const EXPOSED: f32 = 8.0;
/// Longest the hips may stay exposed (updates, 1.5 seconds): a skirt that flies up in a tumble falls again within it.
const LONGEST_EXPOSURE: u32 = 90;

/// The body of one instant, for the views it blocks.
pub(super) struct Body {
    points: Vec<V>,
    boxes: Vec<Box3>,
}

impl Body {
    pub(super) fn of(now: &Moment<'_>) -> Self {
        let points: Vec<V> = now.skin.iter().map(|(position, _)| *position).collect();
        let boxes = triangle_boxes(&points, now.body);
        Self { points, boxes }
    }
}

/// Whether a camera in the room can see the skin at `position`: a view from it is blocked by neither the dress nor the body.
pub(super) fn in_sight(
    setup: &Setup,
    now: &Moment<'_>,
    cloth: &[Box3],
    body: &Body,
    (position, normal): (V, V),
) -> bool {
    let from = add(position, scale(normal, VIEW_START));
    VIEWS
        .into_iter()
        .flat_map(|(tilt, turns)| {
            (0..turns).map(move |turn| {
                let (sin, cos) = (turn as f32 * std::f32::consts::TAU / turns as f32).sin_cos();
                [tilt.cos() * cos, tilt.sin(), tilt.cos() * sin]
            })
        })
        .filter(|&view| {
            dot(view, normal) > FACING_VIEW
                && !hit_ray(from, view, VIEW_REACH, now.points, &setup.triangles, cloth)
                && !hit_ray(from, view, VIEW_REACH, &body.points, now.body, &body.boxes)
        })
        .take(SEEN_VIEWS)
        .count()
        == SEEN_VIEWS
}

/// A stretch of consecutive samples of one run with the hips exposed, as indices into its samples.
#[derive(Debug, PartialEq)]
struct Episode {
    first: usize,
    last: usize,
    worst: usize,
}

/// The gate: one line for each time the modern dress left the hips exposed longer than [`LONGEST_EXPOSURE`], with what replays it.
pub(super) fn failures(cfg: &Cfg<'_>, runs: &[RunOut]) -> Vec<String> {
    let mut lines = Vec::new();
    for run in runs.iter().filter(|run| run.mode == Mode::Modern) {
        let seen: Vec<(u32, f32)> = run.samples.iter().map(|sample| (sample.update, sample.hips_seen)).collect();
        for episode in episodes(&seen, cfg.every) {
            let [first, last, worst] = [episode.first, episode.last, episode.worst].map(|index| &run.samples[index]);
            let lasted = last.update - first.update;
            if lasted <= LONGEST_EXPOSURE {
                continue;
            }
            lines.push(format!(
                "the skirt leaves the hips in sight for {lasted} updates (at most {LONGEST_EXPOSURE}): {} {}, updates {} to {}, \
                 {} to {}, worst {:.0}% at update {}",
                run.group.name(),
                run.id,
                first.update,
                last.update,
                clip_label(first.clip),
                clip_label(last.clip),
                worst.hips_seen,
                worst.update,
            ));
        }
    }
    lines
}

/// The exposed stretches of the samples of one run, `(update, percent of the hips in sight)` every `every` updates; one covered
/// sample between two of them, or one that was not drawn, does not part them.
fn episodes(seen: &[(u32, f32)], every: u32) -> Vec<Episode> {
    let mut found: Vec<Episode> = Vec::new();
    for (index, &(update, share)) in seen.iter().enumerate().filter(|(_, (_, share))| *share > EXPOSED) {
        match found.last_mut().filter(|episode| update - seen[episode.last].0 <= 2 * every) {
            Some(episode) => {
                episode.last = index;
                if share > seen[episode.worst].1 {
                    episode.worst = index;
                }
            }
            None => found.push(Episode { first: index, last: index, worst: index }),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exposure_runs_on_over_one_covered_sample() {
        let seen = [(4, 9.0), (8, 0.0), (12, 30.0), (16, 9.0), (20, EXPOSED), (24, 0.0), (28, 9.0)];
        let expected = [Episode { first: 0, last: 3, worst: 2 }, Episode { first: 6, last: 6, worst: 6 }];
        assert_eq!(episodes(&seen, 4), expected);
    }
}
