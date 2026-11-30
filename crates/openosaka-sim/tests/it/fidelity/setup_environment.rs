use crate::support::imported::{model, osaka, store};
use openosaka_scene::scene::{AUTONOMOUS_GARMENT_MODELS, SELECTED_MODELS};
use openosaka_sim::registry;
use openosaka_testkit::runtime;

/// `SceneSetup` no longer carries the measured environment scalars: the 176 clip constructions' t=0 TRS (the
/// registry's construction pose) must reproduce every non-actor, non-root row of both captures, and its prop
/// TRS stays published while the gate component stays unwritten (`ChainPose::clear_prop_gate_written`).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn construction_pose_props_equal_every_captured_environment_row() {
    let prop_models: Vec<_> = SELECTED_MODELS
        .iter()
        .filter(|name| **name != "OSAKA" && !AUTONOMOUS_GARMENT_MODELS.contains(name))
        .map(|name| model(name))
        .collect();
    let props: Vec<_> = prop_models.iter().collect();
    let mut registry = registry::build(store(), osaka(), &props, false).unwrap();
    registry.construction_pose.clear_prop_gate_written();

    for profile in ["queue-v34", "queue-v35"] {
        let path = runtime().join("source-fixtures").join(profile).join("environment-scalar-inputs.tsv");
        let mut compared = 0;
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let row: Vec<&str> = line.split('\t').collect();
            // Garments attach to the actor and are not props; their rows are the HGM rest TRS.
            if row[0] == "OSAKA" || row[0] == "DYNAMICSCLOTHPINK" || row[1].ends_with("_root") {
                continue;
            }
            let expected: Vec<u32> = row[2].split(',').map(|word| word.parse().unwrap()).collect();
            let (transform, written, gate_written) = registry
                .construction_pose
                .props()
                .find(|(transform, _, _)| transform.name() == row[1])
                .unwrap_or_else(|| panic!("{profile}: prop {} is not in the construction pose", row[1]));
            assert_eq!(transform.scalars().map(f32::to_bits).to_vec(), expected, "{profile} {}", row[1]);
            assert!(written, "{profile} {} TRS is published", row[1]);
            assert!(!gate_written, "{profile} {} gate is not published", row[1]);
            compared += 1;
        }
        assert_eq!(compared, 40, "{profile}");
    }
}
