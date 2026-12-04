//! The helpers of the pictures: the screen box of the dress at chosen instants (`--spots`), the replay of forced pairs
//! (`--pairs`) and the per-instant dump of the natural group (`--dump`).

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use openosaka_content::ContentStore;
use openosaka_scene::physics::BodyWitness;
use openosaka_sim::registry::ENTRIES;

use super::drivers::{observed_pass, spec};
use super::setup::build_setup;
use super::stats::clip_label;
use super::{Cfg, DRESS_MODEL, FOOT_DROP, Group, Mode, Observer, RunOut, SPOT_PAD, V};
use crate::debug::audit::{AuditError, DressAuditOptions, with_world};
use crate::debug::transition_audit::{Cfg as TransitionCfg, Visit, drive};
use crate::world::Autonomous;
use crate::world::CameraPointer;

// ---------------------------------------------------------------- spots (the screen box of the dress for the pictures)

/// Screen box `[x0, y0, x1, y1]` in canvas pixels of `points` seen by the camera of `pv_rows` (`None` when a point is behind it).
fn screen_box(pv_rows: &[[f32; 4]; 4], viewport: (u32, u32), points: &[V]) -> Option<[f32; 4]> {
    let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in points {
        let clip: [f32; 4] = std::array::from_fn(|row| {
            pv_rows[row][0] * p[0] + pv_rows[row][1] * p[1] + pv_rows[row][2] * p[2] + pv_rows[row][3]
        });
        if clip[3] <= 0.0 {
            return None;
        }
        let (x, y) = (clip[0] / clip[3], clip[1] / clip[3]);
        let (px, py) = ((x * 0.5 + 0.5) * viewport.0 as f32, (0.5 - y * 0.5) * viewport.1 as f32);
        out = [out[0].min(px), out[1].min(py), out[2].max(px), out[3].max(py)];
    }
    Some(out)
}

pub(super) fn spots(content: &ContentStore, resolution: u8, list: &str) -> Result<String, AuditError> {
    let mut wanted: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for item in list.split(',').filter(|i| !i.trim().is_empty()) {
        let bad = || AuditError::BadItem { option: "spots", item: item.trim().to_string(), shape: "seed:update" };
        let (seed, update) = item.trim().split_once(':').ok_or_else(bad)?;
        wanted.entry(seed.parse().map_err(|_| bad())?).or_default().push(update.parse().map_err(|_| bad())?);
    }
    let mut out = String::from("{");
    let mut first = true;
    for (seed, updates) in wanted {
        let pointer = CameraPointer::default();
        let found = with_world(spec(content, Mode::Modern, &pointer, seed, resolution), |input| {
            let mut world = input.build()?;
            world.set_prepare_presentation(true);
            let mut found = Vec::new();
            let last = updates.iter().copied().max().unwrap_or(0);
            let mut witness = None;
            for update in 1..=last {
                world.pass(1, false)?;
                if !updates.contains(&update) {
                    continue;
                }
                let shapes = world.scene.cloth_shapes();
                let cloth = shapes.iter().position(|s| s.model == DRESS_MODEL).expect("the dress");
                let points: Vec<V> = world.scene.cloth_states().nth(cloth).map(|(p, _)| p.to_vec()).unwrap_or_default();
                if witness.is_none() {
                    witness = Some(world.scene.body_witness()?);
                }
                let witness = witness.as_mut().expect("witness");
                world.scene.observe_body(witness)?;
                let mut around = points;
                for capsule in witness
                    .capsules()
                    .iter()
                    .filter(|c| c.name.contains("ashiL1->ashiL2") || c.name.contains("ashiR1->ashiR2"))
                {
                    around.push(capsule.a);
                    around.push([capsule.b[0], capsule.b[1] - FOOT_DROP, capsule.b[2]]);
                }
                let _ = &world.presentation.frame;
                let Some(frame) = world.presentation.frame.as_ref() else { continue };
                let canvas_size = match resolution {
                    0 => (640, 480),
                    1 => (800, 600),
                    _ => (1280, 1024),
                };
                if let Some(b) = screen_box(&frame.pv_rows, canvas_size, &around) {
                    found.push((update, b));
                }
            }
            Ok(found)
        })
        .map_err(|error| AuditError::World { context: format!("spot world, seed {seed}"), cause: error.to_string() })?;
        for (update, b) in found {
            let _ = write!(out, "{}\"{seed}:{update}\":{}", if first { "" } else { "," }, spot_box(b));
            first = false;
        }
    }
    out.push('}');
    Ok(out)
}

/// One tick of a replayed pair, as a JSON object: the clip, the garment reach, L2 and the screen box of the dress and the lower legs.
fn pair_tick(
    world: &mut Autonomous<'_>,
    observer: &mut Observer<'_>,
    witness: &mut BodyWitness,
    resolution: u8,
    tick: u32,
) -> Result<Option<String>, AuditError> {
    let before = observer.samples.len();
    observed_pass(world, observer)?;
    let Some(sample) = (observer.samples.len() > before).then(|| observer.samples.last().cloned()).flatten() else {
        return Ok(None);
    };
    let cloth = observer.setup.cloth;
    let points: Vec<V> = world.scene.cloth_states().nth(cloth).map(|(p, _)| p.to_vec()).unwrap_or_default();
    world.scene.observe_body(witness).map_err(|error| AuditError::Observe { cause: error.to_string() })?;
    let mut around = points;
    for capsule in
        witness.capsules().iter().filter(|c| c.name.contains("ashiL1->ashiL2") || c.name.contains("ashiR1->ashiR2"))
    {
        around.push(capsule.a);
        around.push([capsule.b[0], capsule.b[1] - FOOT_DROP, capsule.b[2]]);
    }
    let canvas_size = match resolution {
        0 => (640, 480),
        1 => (800, 600),
        _ => (1280, 1024),
    };
    let found = world.presentation.frame.as_ref().and_then(|frame| screen_box(&frame.pv_rows, canvas_size, &around));
    let boxed = found.map_or_else(
        || "null".to_string(),
        |b| {
            format!("[{:.1},{:.1},{:.1},{:.1}]", JsonNumber(b[0]), JsonNumber(b[1]), JsonNumber(b[2]), JsonNumber(b[3]))
        },
    );
    Ok(Some(format!(
        "{{\"tick\":{tick},\"action\":{},\"reach\":{:.3},\"l2\":{},\"l2_depth\":{:.3},\"l1_push\":{},\"bare\":{:.3},\"pierced\":{:.3},\"box\":{boxed}}}",
        serde_json::json!(clip_label(sample.clip)),
        JsonNumber(sample.reach),
        sample.l2_tris,
        JsonNumber(sample.l2_depth),
        sample.l1_push,
        JsonNumber(sample.bare_pct),
        JsonNumber(sample.pierced_pct),
    )))
}

/// Replays forced pairs the way the MCP server does (a fresh world of seed 1, autonomy off, `from` played for the audit's play time
/// with `to` queued behind it, then stepped on) for `PAIR_TICKS` ticks, measuring every tick (`--pairs from>to,...`).
pub(super) fn pairs(content: &ContentStore, options: &DressAuditOptions, list: &str) -> Result<String, AuditError> {
    const PAIR_TICKS: u32 = 220;
    let resolution = canvas_of(&options.canvas)?;
    let cfg = Cfg { every: 1, ..Cfg::new(content, options)? };
    let mode = cfg.modes.first().copied().unwrap_or(Mode::Modern);
    let transition = TransitionCfg::new(content, &options.transition)?;
    let setup = build_setup(content)?;
    let find = |name: &str| {
        ENTRIES.iter().position(|entry| entry.action == name).ok_or_else(|| AuditError::UnknownClip {
            option: "pairs",
            pose_bearing: false,
            name: name.to_string(),
        })
    };
    let mut out = String::from("{");
    for (index, item) in list.split(',').filter(|i| !i.trim().is_empty()).enumerate() {
        let (from, to) = item.trim().split_once('>').ok_or_else(|| AuditError::BadItem {
            option: "pairs",
            item: item.trim().to_string(),
            shape: "from>to",
        })?;
        let visits = [Visit { entry: find(from)?, blend: false }, Visit { entry: find(to)?, blend: false }];
        let pointer = CameraPointer::default();
        let ticks = with_world(spec(content, mode, &pointer, 1, resolution), |input| {
            let mut world = input.build()?;
            world.set_prepare_presentation(true);
            world.sim.set_scripted_only(true);
            let mut witness = world.scene.body_witness()?;
            let mut observer = Observer::new(&setup, &cfg, mode, Group::Forced, 0);
            let mut estimate = openosaka_sim::predicate::actor_position(world.sim.actor());
            let (mut tick, mut rows) = (0_u32, Vec::new());
            drive(
                &mut world,
                &mut |world| {
                    tick += 1;
                    if tick <= PAIR_TICKS {
                        rows.extend(pair_tick(world, &mut observer, &mut witness, resolution, tick)?);
                    } else {
                        world.pass(1, false).map_err(|error| AuditError::Pass { cause: error.to_string() })?;
                    }
                    Ok(())
                },
                &visits,
                &transition,
                &mut estimate,
            )?;
            while tick < PAIR_TICKS {
                tick += 1;
                rows.extend(pair_tick(&mut world, &mut observer, &mut witness, resolution, tick)?);
            }
            Ok(rows)
        })
        .map_err(|error| AuditError::World { context: format!("pair world {from}>{to}"), cause: error.to_string() })?;
        let _ = write!(
            out,
            "{}{}:{{\"mode\":{},\"ticks\":[{}]}}",
            if index == 0 { "" } else { "," },
            serde_json::json!(format!("{from}>{to}")),
            serde_json::json!(mode.name()),
            ticks.join(","),
        );
    }
    out.push('}');
    Ok(out)
}

/// The natural-group samples of every mode as tab-separated files (`--dump prefix`: `<prefix>.<mode>.tsv`), the
/// per-instant data that two audits are compared on (the sheets of an experiment).
pub(super) fn dump(runs: &[RunOut], prefix: &str) -> Vec<(String, String)> {
    let mut files = vec![];
    for mode in Mode::ALL {
        let mut text = String::from(
            "id\tupdate\tclip\tfrom\tl1_push\tl2_tris\tl2_depth\treach\tbare\tpierced\tm1_push\tm2_tris\tstretch_125\trise\tstill\tjit_mean\n",
        );
        for sample in runs.iter().filter(|r| r.mode == mode && r.group == Group::Natural).flat_map(|r| r.samples.iter())
        {
            let _ = writeln!(
                text,
                "{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{:.3}\t{:.3}\t{}\t{:.5}",
                sample.id,
                sample.update,
                clip_label(sample.clip),
                clip_label(sample.from),
                sample.l1_push,
                sample.l2_tris,
                sample.l2_depth,
                sample.reach,
                sample.bare_pct,
                sample.pierced_pct,
                sample.pts_push,
                sample.tris,
                sample.stretch_125,
                sample.hem_rise,
                u8::from(sample.still),
                sample.jit_mean
            );
        }
        if runs.iter().any(|r| r.mode == mode && r.group == Group::Natural) {
            files.push((format!("{prefix}.{}.tsv", mode.name()), text));
        }
    }
    files
}

/// The canvas of `name` (`small`, `medium` or `big`), as the resolution index of a world.
pub(super) fn canvas_of(name: &str) -> Result<u8, AuditError> {
    match name {
        "small" => Ok(0),
        "medium" => Ok(1),
        "big" => Ok(2),
        other => Err(AuditError::BadOption {
            option: "canvas",
            expected: "be small, medium or big",
            found: other.to_string(),
        }),
    }
}

/// Writes finite values with the requested precision and non-finite values as JSON null.
struct JsonNumber(f32);

impl fmt::Display for JsonNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_finite() { fmt::Display::fmt(&self.0, f) } else { f.write_str("null") }
    }
}

/// The screen box and padded square as a JSON object.
fn spot_box(b: [f32; 4]) -> String {
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let side = w.max(h) * (1.0 + 2.0 * SPOT_PAD);
    let (cx, cy) = ((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5);
    format!(
        "{{\"box\":[{:.1},{:.1},{:.1},{:.1}],\"square\":[{:.1},{:.1},{:.1}]}}",
        JsonNumber(b[0]),
        JsonNumber(b[1]),
        JsonNumber(b[2]),
        JsonNumber(b[3]),
        JsonNumber(cx),
        JsonNumber(cy),
        JsonNumber(side)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spot_box_serializes_non_finite_coordinates_as_null() {
        let value = spot_box([0.0, 2.0, f32::INFINITY, 4.0]);
        let parsed: serde_json::Value = serde_json::from_str(&value).unwrap();
        assert_eq!(parsed["box"], serde_json::json!([0.0, 2.0, null, 4.0]));
        assert!(parsed["square"][0].is_null());
        assert!(parsed["square"][2].is_null());
    }

    #[test]
    fn rounded_values_match_previous_decimal_output() {
        let fixed = [0.0, -0.0, 1.2345, -1.2345, 0.0005, -0.0005, 1234.5, f32::MAX];
        let spread = (0..10_000_u32).map(|n| f32::from_bits(n.wrapping_mul(2_654_435_761))).filter(|v| v.is_finite());
        for value in fixed.into_iter().chain(spread) {
            for precision in [1, 3] {
                assert_eq!(
                    format!("{:.precision$}", JsonNumber(value)),
                    format!("{value:.precision$}"),
                    "{value} at precision {precision}"
                );
            }
        }
    }
}
