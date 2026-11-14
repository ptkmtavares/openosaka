//! Carried items: a prop picked up by the actor is presented under its sim parent and queued by the scene traversal order.

use super::*;

/// Reported run (seed 1791478514, no clicks, expanded fit): the first and only pickup of the
/// first 3600 updates is bodyBlade (`bodyBladeHandle01` retire hook u978: `bodyBladeInit` -> `osakaHandlingR`,
/// `bodyBladeRelease00` setter u3474 back to `bodyBladeInit`). Every update, the prepared palette entry of the
/// blade's first bone must be exactly the forward composition `B * (G * V)` (`PoseState::material_palette` f32
/// grouping) of the source bind, the sim's current local TRS chain from that bone up to `bodyBladeHandling`, the
/// current sim parent (`osakaHandlingR` while held, `bodyBladeInit` otherwise) and the presented camera. A prop
/// whose presented parent is not the sim parent (the reported bug) differs in these words.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn carried_item_is_presented_under_its_sim_parent_until_release() {
    use openosaka_core::math::{bind_matrix, local_matrix, multiply};
    let scratch = Scratch::new("carried-item");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world::<_, crate::WorldError>(spec, |input| {
        let assets = input.assets;
        let mut world = input.build()?;
        let child = world.sim.actor().pose.index_of("bodyBladeHandling").unwrap();
        let (mut first_held, mut last_held) = (None, None);
        for _ in 0..3600 {
            world.pass(1, false)?;
            let updates = world.sim.updates();
            let pose = &world.sim.actor().pose;
            let parent = pose.parent(child).unwrap();
            let parent_name = pose.transforms()[parent].name();
            if parent_name == "osakaHandlingR" {
                first_held.get_or_insert(updates);
                last_held = Some(updates);
            }
            let scene = world.presentation.as_ref().unwrap();
            let draw = scene.draws.iter().find(|d| assets.assets[d.asset_index].name == "BODYBLADE").unwrap();
            let bone = assets.assets[draw.asset_index].material_bones[draw.material_index][0];
            let source = &assets.assets[bone.asset].model.transforms[bone.transform];
            assert_eq!(source.name, "bodyBlade_b0");
            // Sim chain from the bone up to the carried node, then the independently resolved parent global.
            let mut chain = vec![pose.index_of(&source.name).unwrap()];
            while *chain.last().unwrap() != child {
                chain.push(pose.parent(*chain.last().unwrap()).unwrap());
            }
            let mut global = world.scene.node_global(parent_name).unwrap();
            for &node in chain.iter().rev() {
                global = multiply(&local_matrix(pose.transforms()[node].scalars()), &global);
            }
            let palette = multiply(&bind_matrix(&source.bind_tail.unwrap()), &multiply(&global, &scene.camera.view));
            let rows = scene.palette_rows[draw.palette_rows.start];
            let words: [u32; 12] = std::array::from_fn(|i| rows[i / 4][i % 4].to_bits());
            let expected: [u32; 12] = std::array::from_fn(|i| palette[(i % 4) * 4 + i / 4].to_bits());
            assert_eq!(
                words, expected,
                "u{updates}: prepared blade palette is not composed under sim parent {parent_name}"
            );
            // The blade's mesh transform `bodyBlade` is a sibling of the carried `bodyBladeHandling` (HGM node 17 under
            // the model root), so `AddChild` does not move its queue entry: it stays behind every OSAKA entry.
            let blade_first = scene
                .draws
                .iter()
                .filter(|d| assets.assets[d.asset_index].name == "BODYBLADE")
                .map(|d| d.queue_sequence)
                .min()
                .unwrap();
            assert!(
                scene
                    .draws
                    .iter()
                    .filter(|d| assets.assets[d.asset_index].name == "OSAKA")
                    .all(|d| d.queue_sequence < blade_first),
                "u{updates}: blade queue entries moved"
            );
        }
        assert_eq!((first_held, last_held), (Some(978), Some(3473)), "sim pickup/release window");
        Ok(())
    })
    .unwrap();
}

/// Static pre-order interval `(first, end)` of every scene node of a model, by name.
fn pre_order(model: &openosaka_content::ModelAsset) -> std::collections::HashMap<&str, (usize, usize)> {
    fn visit<'m>(
        model: &'m openosaka_content::ModelAsset,
        node: usize,
        next: &mut usize,
        out: &mut std::collections::HashMap<&'m str, (usize, usize)>,
    ) {
        let first = *next;
        *next += 1;
        for &child in &model.nodes[node].children {
            visit(model, child, next, out);
        }
        out.insert(model.nodes[node].name.as_str(), (first, *next));
    }
    let (mut out, mut next) = (std::collections::HashMap::new(), 0);
    for root in (0..model.nodes.len()).filter(|&node| model.nodes[node].parent.is_none()) {
        visit(model, root, &mut next, &mut out);
    }
    out
}

/// `AddChild` appends (`00462fe0`) and the mesh enqueue is the scene traversal in insertion
/// order (`00470f50`): the lightSaber's two mesh nodes sit under the carried
/// `lightSaberHandling` (unlike bodyBlade's), so picking it up to `osakaHandlingL` moves their queue entries to the
/// hand's place in OSAKA's traversal (after every OSAKA mesh visited before the end of the hand's HGM subtree, before
/// every later one) and the release to `lightSaberInit` restores the original queue order exactly.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[expect(clippy::type_complexity, reason = "one-off tuple shape; an alias would only hide it")]
fn carried_subtree_queue_entries_follow_addchild_order() {
    let scratch = Scratch::new("addchild-order");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world::<_, Box<dyn std::error::Error>>(spec, |input| {
        let assets = input.assets;
        let mut world = input.build()?;
        world.pass(1, false)?;
        let model = |name: &str| &assets.assets.iter().find(|a| a.name == name).unwrap().model;
        let (osaka, saber) = (pre_order(model("OSAKA")), pre_order(model("LIGHTSABER")));
        let hand_end = osaka["osakaHandlingL"].1;
        let (handling_first, handling_end) = saber["lightSaberHandling"];
        // `(asset, transform, mesh sequence)` of the prepared draws in queue order.
        let order = |world: &mut super::autonomous::Autonomous<'_>| -> Result<Vec<(String, String, u64)>, Box<dyn std::error::Error>> {
            world.capture_presentation(false)?;
            let scene = world.presentation.as_ref().unwrap();
            Ok(scene.draws.iter().map(|d| (assets.assets[d.asset_index].name.to_owned(), d.source_transform_name.to_owned(), d.queue_sequence)).collect())
        };
        let rest = order(&mut world)?;
        let sequences = |draws: &[(String, String, u64)], asset: &str| draws.iter().filter(|d| d.0 == asset).map(|d| d.2).collect::<Vec<_>>();
        let under_handling = |name: &str| { let (first, _) = saber[name]; (handling_first..handling_end).contains(&first) };
        let moved: Vec<_> = rest.iter().filter(|d| d.0 == "LIGHTSABER" && under_handling(&d.1)).collect();
        assert_eq!(moved.len(), sequences(&rest, "LIGHTSABER").len(), "both lightSaber mesh nodes sit under the carried subtree");
        assert!(sequences(&rest, "OSAKA").iter().max() < sequences(&rest, "LIGHTSABER").iter().min(), "rest: items are queued after OSAKA");

        world.scene.set_prop_parent("lightSaberHandling", "osakaHandlingL")?;
        let held = order(&mut world)?;
        let moved_seq: Vec<u64> = held.iter().filter(|d| d.0 == "LIGHTSABER" && under_handling(&d.1)).map(|d| d.2).collect();
        let (first, last) = (*moved_seq.iter().min().unwrap(), *moved_seq.iter().max().unwrap());
        for d in held.iter().filter(|d| d.0 == "OSAKA") {
            let after_hand = osaka[d.1.as_str()].0 >= hand_end;
            assert!(if after_hand { d.2 > last } else { d.2 < first }, "held: OSAKA {} (seq {}) vs saber {first}..{last}", d.1, d.2);
        }
        assert!(held.iter().filter(|d| d.0 == "LIGHTSABER" && !under_handling(&d.1)).all(|d| d.2 > last),
            "held: the saber's other meshes keep their place behind the moved subtree");
        // A second prop appended to the same hand follows the first one (AddChild appends behind existing children).
        world.scene.set_prop_parent("otamaHandling", "osakaHandlingL")?;
        let both = order(&mut world)?;
        let saber_last = both.iter().filter(|d| d.0 == "LIGHTSABER").map(|d| d.2).max().unwrap();
        let otama: Vec<u64> = both.iter().filter(|d| d.0 == "OTAMA").map(|d| d.2).collect();
        assert!(!otama.is_empty() && otama.iter().all(|&s| s > saber_last), "otama is queued behind the saber already under the hand");
        assert!(both.iter().filter(|d| d.0 == "OSAKA" && osaka[d.1.as_str()].0 >= hand_end).all(|d| d.2 > *otama.iter().max().unwrap()),
            "both props precede the OSAKA meshes after the hand");
        // Same-parent AddChild unlinks and appends again: the saber now follows the otama.
        world.scene.set_prop_parent("lightSaberHandling", "osakaHandlingL")?;
        let again = order(&mut world)?;
        let otama_last = again.iter().filter(|d| d.0 == "OTAMA").map(|d| d.2).max().unwrap();
        assert!(again.iter().filter(|d| d.0 == "LIGHTSABER").all(|d| d.2 > otama_last), "re-attached saber is appended behind the otama");

        // Releasing the first prop while the second is still held puts it back at its own place, not before the held one.
        world.scene.set_prop_parent("lightSaberHandling", "lightSaberInit")?;
        let strip = |draws: &[(String, String, u64)]| draws.iter().filter(|d| d.0 != "OTAMA").map(|d| (d.0.clone(), d.1.clone())).collect::<Vec<_>>();
        assert_eq!(strip(&order(&mut world)?), strip(&rest), "saber released while otama is held");
        world.scene.set_prop_parent("otamaHandling", "otamaInit")?;
        assert_eq!(order(&mut world)?, rest, "release restores the original queue order");
        Ok(())
    }).unwrap();
}
