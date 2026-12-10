//! What the actor's animation groups and the registry need from the imported models.
use openosaka_sim::actor::{ChainPose, GroupTracks};

use crate::support::imported::{model, osaka, store};

/// Actor groups also animate transforms of other scene models by name: `osakaConga00` drives the CONGA model's `conga`
/// transform (the drum Osaka holds). Without the prop model the channel is unresolved and the drum never moves.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn actor_groups_drive_scene_prop_transforms() {
    let conga = model("CONGA");
    let clip = store().load_anim("osakaConga00").unwrap();
    let mut pose = ChainPose::rest(osaka()).unwrap().with_props(&[&conga]);
    let rest = pose.props().find(|(prop, ..)| prop.name() == "conga").unwrap().0.scalars().map(f32::to_bits);
    pose.clear_written();
    let tracks = GroupTracks::new(&clip, &pose).unwrap();
    pose.apply(&tracks, 30.0, false, 1.0).unwrap();
    let (drum, written, _) = pose.props().find(|(prop, ..)| prop.name() == "conga").unwrap();
    assert!(written);
    assert_ne!(drum.scalars().map(f32::to_bits), rest);
}

/// Every accessory receiver's `+3c` node exists in the OSAKA HGM, so wearing gates a real node.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn accessory_nodes_exist_in_osaka() {
    let mut pose = ChainPose::rest(osaka()).unwrap();
    for (key, node) in crate::support::tables().accessory_nodes() {
        assert!(pose.set_gate(node, 0.0), "{key}: {node}");
    }
}
