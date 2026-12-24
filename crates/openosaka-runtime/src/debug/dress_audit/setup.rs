//! The read-only setup the workers share: the facts of the dress and the body, the rows of colliders, the hop distances
//! from the pins and the groups of the body mesh.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use openosaka_content::ContentStore;
use openosaka_core::math::{add, dot, length, scale, sub};
use openosaka_scene::physics::BodyWitness;

use super::drivers::{MEDIUM, spec};
use super::geometry::{hit_ray, triangle_boxes, unit};
use super::sample::{cloth_state, observe_error, observed_witness};
use super::{COVER_RAY, DRESS_MODEL, Facts, GROUP_NONE, Mode, Role, Row, Setup, V};
use crate::debug::audit::{AuditError, with_world};
use crate::debug::transition_audit::FORCED_SEED;
use crate::world::Autonomous;
use crate::world::CameraPointer;

/// Hop distance of every point from the nearest pin over the links (`u32::MAX` for a point no pin reaches).
pub(super) fn hop_distances(count: usize, links: &[(u32, u32, f32)], loose: &[bool]) -> Vec<u32> {
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); count];
    for &(a, b, _) in links {
        near[a as usize].push(b as usize);
        near[b as usize].push(a as usize);
    }
    let mut hops = vec![u32::MAX; count];
    let mut queue: std::collections::VecDeque<usize> = (0..count).filter(|&i| !loose[i]).collect();
    for &i in &queue {
        hops[i] = 0;
    }
    while let Some(i) = queue.pop_front() {
        for &j in &near[i] {
            if hops[j] == u32::MAX {
                hops[j] = hops[i] + 1;
                queue.push_back(j);
            }
        }
    }
    hops
}

/// Facing share (the normal along the body's forward) above which a vertex of the hips faces front or back.
const FACING: f32 = 0.35;
/// Share of the normal pointing down above which a vertex of the hips is the underside (the crotch).
const UNDERSIDE: f32 = 0.5;
/// Rest length at or under which a link is a weld of two coincident points, not a real link (world units).
const WELD_LENGTH: f32 = 0.01;

/// The groups the skirt must hide from every side; the underside belongs to no view of the room.
const HIPS: [&str; 3] = ["hips: front", "hips: back", "hips: side"];

/// The group of a body-mesh vertex: its bone, the hips and the torso split by where the normal faces (`forward` is the direction
/// the body faces on the floor in the pose the groups are made in).
pub(super) fn group_label(bone: &str, normal: V, forward: V) -> String {
    let facing = dot(normal, forward);
    let side = |front: &str, back: &str, other: &str| {
        if facing >= FACING {
            front
        } else if facing <= -FACING {
            back
        } else {
            other
        }
        .to_string()
    };
    match bone {
        "koshi" if normal[1] < -UNDERSIDE => "hips: crotch (underside)".to_string(),
        "koshi" => side("hips: front", "hips: back", "hips: side"),
        "spine1" | "spine2" => side("belly/chest (front)", "back", "torso side"),
        "legL1" => "thigh L".to_string(),
        "legR1" => "thigh R".to_string(),
        "LegL2" | "ashiL1" => "shin L".to_string(),
        "LegR2" | "ashiR1" => "shin R".to_string(),
        other => other.to_string(),
    }
}

pub(super) fn build_setup(content: &ContentStore) -> Result<Setup, AuditError> {
    let pointer = CameraPointer::default();
    let original = with_world(spec(content, Mode::Original, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        Ok(setup_of(&mut world)?)
    })
    .map_err(|error| AuditError::World { context: "the setup world".to_string(), cause: error.to_string() })?;
    // The same instant of the modern dress: the coverage of the standing rest pose must not depend on the dress that is worn.
    let modern_covered = with_world(spec(content, Mode::Modern, &pointer, FORCED_SEED, MEDIUM), |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        Ok(covered_vertices(&mut world, original.cloth, &original.triangles)?)
    })
    .map_err(|error| AuditError::World { context: "the modern setup world".to_string(), cause: error.to_string() })?;
    let mut setup = original;
    let same = setup.mask.iter().filter(|v| modern_covered.contains(v)).count();
    let _ = writeln!(
        setup.facts.text,
        "- coverage of the standing rest pose (mask of M3): {} body vertices; the modern dress covers {} of them at the same instant ({} vertices it covers that the original does not)",
        setup.mask.len(),
        same,
        modern_covered.iter().filter(|v| !setup.mask.contains(v)).count()
    );
    Ok(setup)
}

/// The body-mesh vertices that the dress triangles cover seen from `witness` (the rest-pose mask rule).
fn covered_mask(witness: &BodyWitness, points: &[V], triangles: &[[u32; 3]]) -> Vec<u32> {
    let boxes = triangle_boxes(points, triangles);
    let skin = witness.skin();
    let ignored = witness.vertex_bones();
    (0..skin.len())
        .filter(|&v| !ignored[v].1)
        .filter(|&v| hit_ray(skin[v].0, unit(skin[v].1), COVER_RAY, points, triangles, &boxes))
        .map(|v| v as u32)
        .collect()
}

/// The body-mesh vertices covered by the dress triangles right now, for any world.
fn covered_vertices(world: &mut Autonomous<'_>, cloth: usize, triangles: &[[u32; 3]]) -> Result<Vec<u32>, AuditError> {
    let witness = observed_witness(world, None)?;
    let (points, _) = cloth_state(world, cloth)?;
    Ok(covered_mask(&witness, &points, triangles))
}

fn setup_of(world: &mut Autonomous<'_>) -> Result<Setup, AuditError> {
    let shapes = world.scene.cloth_shapes();
    let cloth = shapes
        .iter()
        .position(|shape| shape.model == DRESS_MODEL)
        .ok_or_else(|| observe_error(format!("the world has no cloth of the model {DRESS_MODEL}")))?;
    let shape = &shapes[cloth];
    let view = world.scene.cloth_views().map_err(observe_error)?.swap_remove(cloth);
    let witness = observed_witness(world, None)?;
    let (points, loose) = cloth_state(world, cloth)?;
    let held = witness.held_by_pins(&points, &loose).map_err(observe_error)?;
    let capsules = witness.capsules();
    let mut rows: Vec<Row> = capsules
        .iter()
        .enumerate()
        .map(|(slot, capsule)| {
            let excluded = held >> slot & 1 == 1 && capsule.derivable;
            let role = match (capsule.dress, excluded) {
                (true, false) => Role::Collider,
                (true, true) => Role::Excluded,
                (false, _) => Role::Other,
            };
            Row { name: capsule.name.clone(), role, leg: is_leg_capsule(&capsule.name) }
        })
        .collect();
    let helpers = view.helpers.ok_or_else(|| observe_error("the dress has no helper colliders"))?;
    rows.extend((0..helpers.len()).map(|i| Row { name: format!("helper {i}"), role: Role::Helper, leg: i < 2 }));

    let triangles = shape.triangles.clone();
    let hops = hop_distances(points.len(), &shape.links, &loose);
    let farthest = hops.iter().zip(&loose).filter(|(h, l)| **l && **h != u32::MAX).map(|(h, _)| *h).max().unwrap_or(0);
    let hem: Vec<usize> = (0..points.len()).filter(|&i| loose[i] && hops[i] == farthest).collect();

    // The facts.
    let mut text = String::new();
    let link_lengths: Vec<f32> = shape.links.iter().map(|l| l.2).filter(|&rest| rest > WELD_LENGTH).collect();
    let welds = shape.links.len() - link_lengths.len();
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let edges: Vec<f32> = triangles
        .iter()
        .flat_map(|t| {
            let p = t.map(|i| points[i as usize]);
            [length(sub(p[0], p[1])), length(sub(p[1], p[2])), length(sub(p[2], p[0]))]
        })
        .collect();
    let _ = writeln!(text, "- model `{}`, geometry `{}`", shape.model, shape.geometry);
    let _ = writeln!(
        text,
        "- points {} (pinned {}, loose {}), links {} ({} welds at zero rest length, {} real links), triangles {}",
        points.len(),
        loose.iter().filter(|l| !**l).count(),
        loose.iter().filter(|l| **l).count(),
        shape.links.len(),
        welds,
        link_lengths.len(),
        triangles.len()
    );
    let (lmin, lmax) = link_lengths.iter().fold((f32::INFINITY, 0.0_f32), |(lo, hi), &l| (lo.min(l), hi.max(l)));
    let _ = writeln!(
        text,
        "- link rest length (real links): mean {:.3}, min {:.3}, max {:.3}; mean triangle edge at the cold seed {:.3}",
        mean(&link_lengths),
        lmin,
        lmax,
        mean(&edges)
    );
    let _ = writeln!(
        text,
        "- hop distance from the pins: farthest {} links; the last row (the hem) holds {} loose points",
        farthest,
        hem.len()
    );
    let _ = writeln!(text, "- effective profile of the material: `{:?}`", shape.profile);
    let holders: Vec<&str> =
        capsules.iter().enumerate().filter(|(slot, _)| held >> slot & 1 == 1).map(|(_, c)| c.name.as_str()).collect();
    let _ = writeln!(
        text,
        "- body capsules that hold a pinned point at the cold seed: {} (the dress leaves out those of them whose descriptor left `meets` to the default: {})",
        if holders.is_empty() { "none".to_string() } else { holders.join(", ") },
        capsules.iter().filter(|c| c.derivable).count()
    );
    let _ = writeln!(text, "\n|row|role|radius|axis at the cold seed (a -> b)|\n|---|---|---|---|");
    let helper_shapes: Vec<(V, V, f32)> = helpers.to_vec();
    for (index, row) in rows.iter().enumerate() {
        let (a, b, radius) = if index < capsules.len() {
            (capsules[index].a, capsules[index].b, capsules[index].radius)
        } else {
            helper_shapes[index - capsules.len()]
        };
        let _ = writeln!(
            text,
            "|{}|{}|{:.3}|({:.1}, {:.1}, {:.1}) -> ({:.1}, {:.1}, {:.1})|",
            row.name,
            row.role.name(),
            radius,
            a[0],
            a[1],
            a[2],
            b[0],
            b[1],
            b[2]
        );
    }
    let json = serde_json::json!({
        "points": points.len(),
        "loose": loose.iter().filter(|l| **l).count(),
        "links": shape.links.len(),
        "welds": welds,
        "triangles": triangles.len(),
        "link_mean": mean(&link_lengths),
        "link_min": lmin,
        "link_max": lmax,
        "triangle_edge_mean": mean(&edges),
        "hem_points": hem.len(),
        "hem_hops": farthest,
        "rows": rows.iter().enumerate().map(|(index, row)| {
            let radius =
                if index < capsules.len() { capsules[index].radius } else { helper_shapes[index - capsules.len()].2 };
            serde_json::json!({"name": row.name, "role": row.role.name(), "radius": radius})
        }).collect::<Vec<_>>(),
    })
    .to_string();

    // The body groups.
    let skin = witness.skin();
    let bone_names = witness.bone_names();
    let vertex_bones = witness.vertex_bones();
    let forward = forward_of(&witness)?;
    let mask = covered_mask(&witness, &points, &triangles);
    let mut groups: Vec<String> = Vec::new();
    let mut group_of = vec![GROUP_NONE; skin.len()];
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for &v in &mask {
        let label =
            group_label(&bone_names[usize::from(vertex_bones[v as usize].0)], unit(skin[v as usize].1), forward);
        *counts.entry(label.clone()).or_default() += 1;
        let slot = groups.iter().position(|g| *g == label).unwrap_or_else(|| {
            groups.push(label);
            groups.len() - 1
        });
        group_of[v as usize] = u8::try_from(slot).unwrap_or(GROUP_NONE - 1);
    }
    let _ = writeln!(
        text,
        "\n- body mesh: {} vertices, {} triangles, {} bones; the dress covers {} vertices at rest, per group:",
        skin.len(),
        witness.triangles().len(),
        bone_names.len(),
        mask.len()
    );
    for (label, n) in &counts {
        let _ = writeln!(text, "  - {label}: {n}");
    }
    let _ = writeln!(
        text,
        "- forward of the body (from the feet): ({:.2}, {:.2}, {:.2})",
        forward[0], forward[1], forward[2]
    );
    let (low, high) =
        points.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
    let _ = writeln!(text, "- height of the dress points at the cold seed: {low:.1} (lowest) .. {high:.1} (highest)");
    let _ = writeln!(
        text,
        "\n|bone of the body mesh|vertices it carries the most|covered at rest|height of the covered ones (min .. max)|\n|---|---|---|---|"
    );
    for (slot, name) in bone_names.iter().enumerate() {
        let carried: Vec<usize> = (0..skin.len()).filter(|&v| usize::from(vertex_bones[v].0) == slot).collect();
        let covered: Vec<f32> = mask
            .iter()
            .filter(|&&v| usize::from(vertex_bones[v as usize].0) == slot)
            .map(|&v| skin[v as usize].0[1])
            .collect();
        let (lo, hi) = covered.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &y| (lo.min(y), hi.max(y)));
        let _ = writeln!(
            text,
            "|{name}|{}{}|{}|{}|",
            carried.len(),
            if carried.iter().any(|&v| vertex_bones[v].1) { " (ignored by the dress: arm)" } else { "" },
            covered.len(),
            if covered.is_empty() { "-".to_string() } else { format!("{lo:.1} .. {hi:.1}") }
        );
    }
    let links: Vec<(u32, u32, f32)> = shape.links.iter().copied().filter(|l| l.2 > WELD_LENGTH).collect();
    let free_tri: Vec<bool> = triangles.iter().map(|t| t.iter().all(|&v| loose[v as usize])).collect();
    let eligible: Vec<bool> = (0..points.len()).map(|i| loose[i] && hops[i] >= 2).collect();
    Ok(Setup {
        cloth,
        triangles,
        max_push: shape.profile.max_push,
        rows,
        links,
        free_tri,
        eligible,
        hops,
        hem,
        mask,
        group_of,
        hips: groups.iter().map(|group| HIPS.contains(&group.as_str())).collect(),
        groups,
        facts: Facts { text, json },
    })
}

/// The body capsules of the leg metric L: the shins and the feet (the thighs are helpers 0 and 1).
fn is_leg_capsule(name: &str) -> bool {
    matches!(name, "LegL2->ashiL1" | "LegR2->ashiR1" | "ashiL1->ashiL2" | "ashiR1->ashiR2")
}

/// The direction the body faces on the floor: from the ankle to the mean of the vertices the foot bone carries.
fn forward_of(witness: &BodyWitness) -> Result<V, AuditError> {
    let (skin, bones, names) = (witness.skin(), witness.vertex_bones(), witness.bone_names());
    let mut sum = [0.0_f32; 3];
    for foot in ["ashiL2", "ashiR2"] {
        let Some(slot) = names.iter().position(|n| n == foot) else { continue };
        let ankle = witness
            .capsules()
            .iter()
            .find(|c| c.name.ends_with(&format!("->{foot}")))
            .map(|c| c.b)
            .ok_or_else(|| observe_error(format!("the body has no capsule that ends at {foot}")))?;
        let carried: Vec<V> = (0..skin.len()).filter(|&v| usize::from(bones[v].0) == slot).map(|v| skin[v].0).collect();
        if carried.is_empty() {
            continue;
        }
        let mean = scale(carried.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / carried.len() as f32);
        sum = add(sum, sub(mean, ankle));
    }
    sum[1] = 0.0;
    if sum == [0.0; 3] {
        return Err(observe_error("no foot of the body carries a vertex: it has no facing"));
    }
    Ok(unit(sum))
}
