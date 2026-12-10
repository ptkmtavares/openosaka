//! HGA `Sound` property cues through the production `Simulation`. Expected values are NOT produced by this crate: they
//! are cue-handle Fire calls (`458290`) counted per update callback in the copied original under WineDbg (seed, clock and
//! click controlled, everything else natural game code), kept as receipts under `OPENOSAKA_REVERSE`.
use crate::support::sim::tables;
use crate::support::sound::{run, with_world};

/// The parsed reverse-evidence receipt `$OPENOSAKA_REVERSE/verification/<name>.json`.
fn reverse_json(name: &str) -> serde_json::Value {
    let path = openosaka_testkit::reverse().join("verification").join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn receipt() -> serde_json::Value {
    reverse_json("audio-gaps")
}

fn expected(receipt: &serde_json::Value, name: &str) -> (u32, Option<f32>, bool, usize, Vec<(usize, String)>) {
    let trace = &receipt["original_traces"][name];
    let events = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row[0].as_u64().unwrap() as usize, row[1].as_str().unwrap().to_owned()))
        .collect();
    (
        trace["seed"].as_u64().unwrap() as u32,
        trace["clock"].as_f64().map(|c| c as f32),
        trace["click_ending"].as_bool().unwrap(),
        trace["compared_updates"].as_u64().unwrap() as usize,
        events,
    )
}

/// Every original trace: same ordered (update, cue) list, e.g. conga0 on two consecutive callbacks for the
/// three-unit first pulse, tvBroken once per pulse, conga/chair/door/furo/teleporter/lightSaber/bodyBlade.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn every_original_cue_trace_is_reproduced_exactly() {
    let receipt = receipt();
    let names: Vec<_> = receipt["original_traces"].as_object().unwrap().keys().cloned().collect();
    assert!(names.len() >= 8, "receipt carries the controlled original traces");
    for name in names {
        let (seed, clock, click, updates, want) = expected(&receipt, &name);
        let (got, _) = run(seed, clock, click, updates, 1);
        assert_eq!(got, want, "{name}");
    }
}

/// The binding table and the constructed pose are the live original's startup records (`wrapper_lifecycle` in the
/// receipt): every `00403e90` call's action, parent/child nodes and argument 7, and the rest-state ancestor chain
/// (names and gate floats) of each child that exists in the loaded scene.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_REVERSE)"]
fn bindings_and_rest_tree_match_the_live_startup_records() {
    let receipt = receipt();
    let records = receipt["wrapper_lifecycle"]["ctor_records"].as_array().unwrap();
    assert_eq!(records.len(), tables().wrappers().len());
    with_world(|w| {
        for record in records {
            let action = record["action"].as_str().unwrap();
            let binding = tables().wrappers().iter().find(|binding| binding.action == action).unwrap();
            assert_eq!(binding.parent, record["parent_node"].as_str().unwrap(), "{action} parent");
            assert_eq!(binding.child, record["child_node"].as_str().unwrap(), "{action} child");
            assert_eq!(binding.at_set, record["arg7_flag"].as_u64().unwrap() == 0, "{action} arg7");
            let Some(mut node) = w.actor.pose.index_of(binding.child) else { continue };
            // Native ancestors (models only; the instance elements and render roots are not transforms) must be
            // the leading part of the live chain, with equal gate floats.
            let live = record["child_rest_chain"].as_array().unwrap();
            let mut native = vec![node];
            while let Some(parent) = w.actor.pose.parent(node) {
                native.push(parent);
                node = parent;
            }
            assert!(native.len() <= live.len(), "{action}");
            for (index, &pose_index) in native.iter().enumerate() {
                let transform = &w.actor.pose.transforms()[pose_index];
                assert_eq!(transform.name(), live[index][0].as_str().unwrap(), "{action} ancestor {index}");
                let gate = u32::from_str_radix(live[index][1].as_str().unwrap(), 16).unwrap();
                assert_eq!(transform.render_gate().to_bits(), gate, "{action} {} gate", transform.name());
            }
        }
    });
}
