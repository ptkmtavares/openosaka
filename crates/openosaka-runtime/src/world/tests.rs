use super::{
    autonomous::shop_overlay,
    canvas::{projection, window_size},
};
use openosaka_config::test_scratch::Scratch;
use openosaka_content::ContentStore;
use openosaka_sim::shop::{Shop, ShopInput, ShopRoots};
use std::path::PathBuf;
use std::sync::{
    LazyLock,
    atomic::{AtomicU32, Ordering},
};

/// Root of a local fixture tree (tier 2): the directory named by `var`.
fn fixture_root(var: &str) -> PathBuf {
    let dir = std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
    assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
    dir
}

/// The imported content (tier 2): the directory named by `OPENOSAKA_CONTENT`.
pub(super) fn content() -> &'static ContentStore {
    static STORE: LazyLock<ContentStore> = LazyLock::new(|| {
        let dir = std::env::var_os("OPENOSAKA_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
        ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    });
    &STORE
}

fn shop_source() -> &'static ContentStore {
    content()
}

/// A native profile image generated once from a local legacy save (tier 2): `ending-profile` from the ending capture,
/// `original-profile` from the original game's `tsu_han.dat`. Generate one with `openosaka import --save <tsu_han.dat>
/// --save-dir "$OPENOSAKA_RUNTIME/native-fixtures/<name>"`, which runs the conversion `openosaka import` does on first start.
fn fixture_image(name: &str) -> Vec<u8> {
    let path = fixture_root("OPENOSAKA_RUNTIME").join("native-fixtures").join(name).join("save.openosaka");
    std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{} is missing ({error}): generate it with `openosaka import --save <tsu_han.dat> --save-dir \"$OPENOSAKA_RUNTIME/native-fixtures/{name}\"`",
            path.display()
        )
    })
}

/// A profile under `dir` seeded with the native `image` the way `openosaka import` does it (`install_profile_image`):
/// the progression the run starts from.
fn seeded(dir: PathBuf, image: Vec<u8>) -> Option<openosaka_config::Persistence> {
    super::install_profile_image(&dir, &image).expect("install the profile image");
    Some(openosaka_config::Persistence { dir, recover: false })
}

/// The original game's native image with one extra record, `futureModDress` = 2: a mod item the game does not know.
fn original_with_mod_item() -> Vec<u8> {
    let image = fixture_image("original-profile");
    let save = openosaka_formats::native_save::parse_native_save(&image).unwrap();
    let mut items = save.items;
    items.push(openosaka_formats::save::SavedItem {
        key: openosaka_formats::save::ItemKey::Ansi(b"futureModDress"),
        status: 2,
    });
    let view =
        openosaka_formats::save::ProgressView { camera_words: save.camera_words, balance: save.balance, items: &items };
    openosaka_formats::native_save::encode_native_save(&view).unwrap()
}

/// The ending run's world: content, seed 1791478514, `WindowConfig` 0 (its `tsu_han.cfg`), no audio.
fn ending_spec<'a>(
    pointer: &'a super::input::CameraPointer,
    persistence: Option<openosaka_config::Persistence>,
) -> super::build::WorldSpec<'a> {
    super::build::WorldSpec {
        content: content(),
        seed: Some(1791478514),
        world_seconds: None,
        pacing: openosaka_config::Pacing::Modern,
        visual: openosaka_config::VisualOptions::original(),
        resolution: Some(0),
        camera_auto: None,
        hirahira: None,
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        quiet: false,
        journal: None,
        pointer,
        persistence,
    }
}

#[test]
fn window_size_matches_native_windowed_selector_values() {
    assert_eq!(window_size(0).unwrap(), (640, 480));
    assert_eq!(window_size(1).unwrap(), (800, 600));
    assert_eq!(window_size(2).unwrap(), (1280, 1024));
    // `Window&Clip` (`0045a550` true) is the square table; its masks are `clipper_<n>_<n>`.
    assert_eq!(
        [0, 1, 2].map(|config| super::canvas::window_size_for(config, true).unwrap()),
        [(640, 640), (800, 800), (1200, 1200)]
    );
    assert_eq!(super::canvas::window_size_for(1, false).unwrap(), (800, 600));
    assert!(super::canvas::window_size_for(3, true).is_err());
}

/// Original `P.vt[+0x2c]() / P.vt[+0x30]()` aspect per `WindowConfig`.
#[test]
fn projection_aspect_is_the_canvas_ratio_per_window_config() {
    for (config, bits) in [(0, 0x3faa_aaab), (1, 0x3faa_aaab), (2, 0x3fa0_0000)] {
        let steady = projection(window_size(config).unwrap());
        assert_eq!(steady.aspect.to_bits(), bits, "WindowConfig {config}");
        assert_eq!(
            (steady.fov_factor.to_bits(), steady.near.to_bits(), steady.far.to_bits()),
            (0x3989_421d, 0x42c8_0000, 0x461c_4000)
        );
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shop_update_conversion_uses_current_presentation() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    for _ in 0..8 {
        assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    }
    let view = shop.view();
    let overlay = shop_overlay(view, &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
    assert_eq!(overlay.tv_query, 7.0);
    assert_eq!(overlay.spin, 0.07999999);
    assert_eq!(overlay.dial_positions, view.dial_positions);
}

/// Autobuy can only buy while the offer is still waiting for a click (`state == 0`): the default windup
/// must end before the TV clip does, or the offer closes unbought.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn default_autobuy_windup_ends_before_the_normal_offer_clip_does() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    while shop.view().state == 0 {
        assert!(shop.update(openosaka_sim::scheduler::INTERVAL_MS, ShopInput::default(), &mut balance, &mut items));
    }
    let waited = shop.view().updates;
    let windup = (openosaka_config::Settings::default().autobuy_windup_ms as f32
        / openosaka_sim::scheduler::INTERVAL_MS)
        .ceil() as u32;
    println!("normal offer clip: {waited} updates, default windup {windup}");
    assert!(windup < waited);
}

/// Shop open -> live-root chronology at 800x600 (`root-x87` scan800-01, `shop-root-writer-01` brackets): the open
/// frame draws with the open writer's root `-4300.0`; the clip setter changes the root word to `0xc5865ffe`
/// inside the first shop call, after that call's balloon vertex stores (`00425b2d`), so the first update's
/// balloon still reads `-4300.0` while its draw root is live; every later call reads the live root.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shop_overlay_roots_follow_the_first_pass_chronology() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("greenCap", 5600, false, balance);
    let viewport = (800, 600);
    let bits = |root: [f32; 2]| root.map(f32::to_bits);
    let open_words = [(-4300.0f32).to_bits(), 2350.0f32.to_bits()];
    let live_words = [0xc586_5ffe, 2350.0f32.to_bits()];
    let roots = ShopRoots::new(viewport);
    let open_frame = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!(open_frame.updates, 0);
    assert_eq!((bits(open_frame.tv_root), bits(open_frame.balloon_root)), (open_words, open_words));
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let first = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!(first.updates, 1);
    assert_eq!((bits(first.tv_root), bits(first.balloon_root)), (live_words, open_words));
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let second = shop_overlay(shop.view(), &items, viewport, &roots).unwrap();
    assert_eq!((bits(second.tv_root), bits(second.balloon_root)), (live_words, live_words));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn ending_offer_variant_reaches_the_shop_overlay() {
    let source = shop_source();
    let mut shop = Shop::new(source).unwrap();
    let mut items = openosaka_sim::items::from_save(&[]);
    let mut balance = 7940;
    shop.open("ending", 0, true, balance);
    assert!(shop.update(16.666666, ShopInput::default(), &mut balance, &mut items));
    let overlay = shop_overlay(shop.view(), &items, (640, 480), &ShopRoots::new((640, 480))).unwrap();
    assert!(overlay.ending_offer);
    assert_eq!(overlay.updates, 1);
}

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
    super::build::with_world(spec, |input| {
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
    super::build::with_world(spec, |input| {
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

/// Runs a pass thread over a real world with a profile and ends it as a frontend does: the wake always
/// fails (an event loop that is already gone), then `end_passes` combines the loop outcome with the join.
/// Returns that result and the profile directory. Unix only: the sabotage removes write permission by mode bits.
#[cfg(unix)]
fn end_with(
    name: &str,
    frontend_fails: bool,
    sabotage: bool,
) -> (Result<(), String>, openosaka_config::test_scratch::Scratch) {
    use std::{thread, time::Instant};
    let scratch = Scratch::new(name);
    let profile = scratch.join("profile");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(profile.clone(), fixture_image("ending-profile")));
    let result = super::build::with_world(spec, |input| {
        let shared = super::shared::Shared::new(false);
        let wake = |_: super::shared::Wake| false;
        Ok(thread::scope(|scope| {
            let pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None));
            if sabotage {
                // The lock is already held; the directory can no longer take a stage file.
                std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
            }
            let frontend: Result<(), Box<dyn std::error::Error>> =
                if frontend_fails { Err("frontend failed".into()) } else { Ok(()) };
            super::shared::end_passes(&shared, pass, frontend).map_err(|error| error.to_string())
        }))
    })
    .unwrap();
    let _ = std::fs::set_permissions(&profile, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    (result, scratch)
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn normal_end_saves_after_the_join_even_when_every_wake_failed() {
    let (result, scratch) = end_with("end-normal", false, false);
    result.unwrap();
    let primary = std::fs::read(scratch.join("profile/save.openosaka")).expect("the shutdown save was published");
    assert!(primary.starts_with(b"OPENOSV\0"));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn failed_shutdown_save_reaches_the_caller_through_the_join() {
    let (result, scratch) = end_with("end-save-fails", false, true);
    let error = result.unwrap_err();
    assert!(error.contains("final save"), "{error}");
    assert_eq!(
        std::fs::read(scratch.join("profile/save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "the failed save left the seeded primary"
    );
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn fatal_frontend_end_skips_the_save_and_reports_its_own_error() {
    let (result, scratch) = end_with("end-fatal", true, false);
    assert_eq!(result.unwrap_err(), "frontend failed");
    assert_eq!(
        std::fs::read(scratch.join("profile/save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "a fatal end never saves: the seeded primary is untouched"
    );
}

/// The runtime's own save path (`Autonomous::finish` -> `write` -> `SavedProgress::all_items`) keeps an unknown (mod)
/// item: a save holding `futureModDress` = 2 (the original's native image plus that record) seeds the profile, the world runs and ends, and the published
/// native primary still carries the record, readable on the next load.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn runtime_save_keeps_unknown_mod_items() {
    let scratch = Scratch::new("mod-item-save");
    let profile = scratch.dir();
    let pointer = super::input::CameraPointer::default();
    let mut spec = ending_spec(&pointer, seeded(profile.clone(), original_with_mod_item()));
    spec.resolution = Some(1);
    super::build::with_world(spec, |input| {
        let mut world = input.build()?;
        world.pass(1, false)?;
        world.finish()
    })
    .unwrap();
    let image = std::fs::read(profile.join("save.openosaka")).expect("the shutdown save was published");
    let save = openosaka_formats::native_save::parse_native_save(&image).unwrap();
    let status = |key: &[u8]| save.items.iter().find(|item| item.key.matches_ansi_cstr(key)).map(|item| item.status);
    assert_eq!(status(b"futureModDress"), Some(2), "the mod item survives the runtime save");
    assert!(status(b"houchou").is_some(), "receivers are saved too");
    super::profile::validate_image(&image, &openosaka_scene::scene::SceneSetup::source().with_camera_aspect(4.0 / 3.0))
        .unwrap();
    let reloaded = openosaka_sim::items::from_save(&save.items);
    assert!(reloaded.unknown_saved.iter().any(|(key, status)| key == "futureModDress" && *status == 2));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn cold_frame_and_acknowledged_pause_do_not_advance_the_world() {
    let scratch = Scratch::new("cold-frame");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world(spec, |input| {
        let mut world = input.build()?;
        let before = super::diagnostics::state_line(&world.sim);
        let frame = world.initial_frame()?;
        assert_eq!(frame.updates, 0);
        assert!(!frame.scene.draws.is_empty());
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        let shared = super::shared::Shared::new(true);
        let seen = std::sync::Mutex::new(Vec::new());
        let wake = |event| {
            if let super::shared::Wake::PauseApplied { request, paused } = event {
                seen.lock().unwrap().push((request, paused));
                if paused {
                    shared.request_pause(false);
                }
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &wake)?, Some(true));
        assert_eq!(*seen.lock().unwrap(), vec![(0, true), (1, false)]);
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        assert_eq!(world.pass(1, false)?, 1);
        shared.request_pause(true);
        let finish = |event| {
            if matches!(event, super::shared::Wake::PauseApplied { paused: true, .. }) {
                shared.finish(true);
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &finish)?, Some(false));
        assert!(shared.fatal.load(std::sync::atomic::Ordering::Acquire));
        Ok(())
    })
    .unwrap();
}

/// A paused pass thread still applies queued menu commands, answers each with its own result (a headless world
/// has no audio engine, so Sound fails visibly), publishes the balance and completion, and advances nothing.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn paused_worker_applies_menu_commands_and_reports_values() {
    let scratch = Scratch::new("paused-worker");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(scratch.dir(), fixture_image("ending-profile")));
    super::build::with_world(spec, |input| {
        let mut world = input.build()?;
        let before = super::diagnostics::state_line(&world.sim);
        let shared = super::shared::Shared::new(true);
        let camera = shared.send_command(super::shared::MenuCommand::Camera(false)).unwrap();
        let sound = shared.send_command(super::shared::MenuCommand::Sound(true)).unwrap();
        let seen = std::sync::Mutex::new(Vec::new());
        let wake = |event| {
            match event {
                super::shared::Wake::CommandApplied { id, error } => seen.lock().unwrap().push((id, error.is_some())),
                super::shared::Wake::PauseApplied { paused: true, .. } => shared.finish(false),
                _ => {}
            }
            true
        };
        assert_eq!(shared.apply_pause(&mut world, &wake)?, Some(false));
        assert_eq!(*seen.lock().unwrap(), vec![(camera, false), (sound, true)]);
        let values = shared.menu_values().expect("values are published at the pause boundary");
        assert_eq!(values.balance, world.sim.balance());
        assert!((0.0..=100.0).contains(&values.progress), "{}", values.progress);
        assert_eq!(super::diagnostics::state_line(&world.sim), before);
        Ok(())
    })
    .unwrap();
}

#[test]
fn menu_focus_consumes_all_gameplay_input() {
    let pointer = super::input::CameraPointer::default();
    pointer.position(12.0, 34.0);
    pointer.button(true, |_| Some((12, 34)));
    pointer.shift(true);
    pointer.motion(20.0, 30.0);
    pointer.wheel(3);
    pointer.drain();
    assert!(pointer.take_shop_input((640, 480)).click.is_none());
    let camera = pointer.take();
    assert!(!camera.left_button && !camera.shift);
    assert_eq!((camera.mouse_dx, camera.mouse_dy, camera.wheel), (0, 0, 0));
}

/// The modern game clock runs `60 x simulation_speed` callbacks per real second, whatever the pass cadence.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn simulation_speed_scales_the_callback_rate() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let rate = |speed_milli: u32| {
        let pointer = super::input::CameraPointer::default();
        let assets = real_assets();
        let mut spec = real_spec(&assets, &pointer, false);
        spec.persistence = None;
        super::build::with_world(spec, |input| {
            let shared = super::shared::Shared::new(false);
            shared.set_speed_milli(speed_milli);
            let wake = |_: super::shared::Wake| true;
            thread::scope(|scope| {
                let _pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None));
                // The world builds on the pass thread (slow under load): measure from the first game update on.
                let latest = || loop {
                    if let Some(frame) = shared.take() {
                        break frame.updates;
                    }
                    thread::sleep(Duration::from_millis(5));
                };
                while latest() == 0 {}
                let (began, before) = (Instant::now(), latest());
                thread::sleep(Duration::from_secs(3));
                let (elapsed, after) = (began.elapsed(), latest());
                shared.stop.store(true, std::sync::atomic::Ordering::Release);
                shared.finish(false);
                let per_second = (after - before) as f64 / elapsed.as_secs_f64();
                println!("speed {speed_milli}: {per_second:.2} updates/s");
                Ok(per_second)
            })
        })
        .unwrap()
    };
    for (milli, want) in [(500, 30.0), (1000, 60.0), (2500, 150.0)] {
        let got = rate(milli);
        assert!((got / want - 1.0).abs() < 0.03, "speed {milli}: {got} updates/s, want {want}");
    }
}

/// Presentation interpolation: two consecutive frames of a real run blend to exactly the older one at 0, the
/// newer one at 1, and a point between at 0.5; frames of one steady stretch share their drawn structure.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn consecutive_frames_blend_between_their_endpoints() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        world.pass(1, false)?;
        let mut previous = super::passes::snapshot(&mut world)?;
        let (mut blendable, mut total, mut moved, mut recomposed) = (0, 0, 0, 0);
        for _ in 0..300 {
            world.pass(1, false)?;
            let next = super::passes::snapshot(&mut world)?;
            total += 1;
            fn blend_at<'a, 'b>(
                from: &openosaka_scene::scene::PreparedScene<'a, 'b>,
                to: &openosaka_scene::scene::PreparedScene<'a, 'b>,
                t: f32,
            ) -> Option<openosaka_scene::scene::PreparedScene<'a, 'b>> {
                let plan = openosaka_scene::scene::BlendPlan::new(from, to)?;
                let mut out = to.clone();
                plan.apply(from, to, t, &mut out);
                Some(out)
            }
            if let (Some(at0), Some(mid), Some(at1)) = (
                blend_at(&previous.scene, &next.scene, 0.0),
                blend_at(&previous.scene, &next.scene, 0.5),
                blend_at(&previous.scene, &next.scene, 1.0),
            ) {
                blendable += 1;
                for (((a, b), m), (z, o)) in previous
                    .scene
                    .draws
                    .iter()
                    .zip(&next.scene.draws)
                    .zip(&mid.draws)
                    .zip(at0.draws.iter().zip(&at1.draws))
                {
                    assert_eq!(z.matrix_rows, a.matrix_rows);
                    assert_eq!(o.matrix_rows, b.matrix_rows);
                    assert!(m.matrix_rows.iter().flatten().chain(&m.world).all(|v| v.is_finite()));
                    moved += usize::from(a.matrix_rows != b.matrix_rows);
                    if matches!(
                        m.shader_family,
                        openosaka_scene::scene::ShaderFamily::Room | openosaka_scene::scene::ShaderFamily::Static
                    ) {
                        // Room/static draws are rebuilt from the mixed world transform and camera.
                        let product = openosaka_core::math::multiply(
                            &openosaka_core::math::multiply(&m.world, &mid.camera.view),
                            &mid.camera.projection,
                        );
                        let rows: [[f32; 4]; 4] =
                            std::array::from_fn(|row| std::array::from_fn(|column| product[column * 4 + row]));
                        assert_eq!(m.matrix_rows, rows);
                        recomposed += 1;
                    }
                }
                // Bones keep their length: the halfway palette's basis lengths are the mix of the two ends'.
                let lengths = |rows: &[[f32; 4]; 3]| -> [f32; 3] {
                    std::array::from_fn(|j| (0..3).map(|i| rows[i][j] * rows[i][j]).sum::<f32>().sqrt())
                };
                assert_eq!(at0.palette_rows, previous.scene.palette_rows);
                assert_eq!(at1.palette_rows, next.scene.palette_rows);
                for ((a, b), m) in
                    previous.scene.palette_rows.iter().zip(&next.scene.palette_rows).zip(&mid.palette_rows)
                {
                    for ((la, lb), lm) in lengths(a).into_iter().zip(lengths(b)).zip(lengths(m)) {
                        let expected = (la + lb) / 2.0;
                        assert!((lm - expected).abs() <= 2e-3 * expected.max(1.0), "bone length {la} {lb} -> {lm}");
                    }
                }
                for ((a, b), m) in previous.scene.cloths.iter().zip(&next.scene.cloths).zip(&mid.cloths) {
                    assert_eq!(m.output_vertices().len(), a.output_vertices().len());
                    let _ = b;
                }
            }
            previous = next;
        }
        println!("blendable {blendable}/{total}, moved draws {moved}, recomposed {recomposed}");
        assert!(blendable * 10 >= total * 9 && moved > 0 && recomposed > 0);
        Ok(())
    })
    .unwrap();
}

/// A camera drag reorders the draws by depth from one update to the next; every consecutive pair still blends, and
/// the blend starts each draw from that same draw of the older frame.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_camera_drag_keeps_consecutive_frames_blendable() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..300 {
            world.pass(1, false)?;
        }
        pointer.position(10.0, 10.0);
        pointer.button(true, |_| None);
        world.pass(1, false)?;
        let mut previous = super::passes::snapshot(&mut world)?;
        let identity = |draw: &openosaka_scene::scene::PreparedDraw<'_, '_>| {
            (draw.queue_sequence, draw.material_sequence, draw.mesh_index, draw.submesh_index)
        };
        let mut reordered = 0;
        // Back and forth, two seconds each way.
        for tick in 0..600 {
            pointer.motion(if (tick / 120) % 2 == 0 { 9.0 } else { -9.0 }, 0.0);
            world.pass(1, false)?;
            let next = super::passes::snapshot(&mut world)?;
            let (from, to) = (&previous.scene, &next.scene);
            let plan = openosaka_scene::scene::BlendPlan::new(from, to)
                .unwrap_or_else(|| panic!("drag tick {tick}: the pair does not blend"));
            if from.draws.iter().zip(&to.draws).any(|(a, b)| identity(a) != identity(b)) {
                reordered += 1;
            }
            let mut start = to.clone();
            plan.apply(from, to, 0.0, &mut start);
            for draw in &start.draws {
                let source = from.draws.iter().find(|a| identity(a) == identity(draw)).expect("the same draw");
                assert_eq!(draw.matrix_rows, source.matrix_rows, "drag tick {tick}: a draw starts from another draw");
            }
            previous = next;
        }
        assert!(reordered > 0, "the drag never reordered the draws");
        Ok(())
    })
    .unwrap();
}

/// Blending two skin palettes misses the arc the bones follow by about the square of the turn between them, so
/// the error against the real intermediate tick grows quickly with the gap: that is why a blend never spans more
/// than `MAX_BLEND_TICKS` updates.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn blending_a_wide_gap_deforms_much_more_than_a_two_tick_gap() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..2000 {
            world.pass(1, false)?;
        }
        let mut frames = Vec::new();
        for _ in 0..200 {
            world.pass(1, false)?;
            frames.push(super::passes::snapshot(&mut world)?);
        }
        let probes = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let apply = |m: &[[f32; 4]; 3], p: &[f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
        };
        let dist =
            |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let worst = |gap: usize| {
            let mut worst = 0.0f32;
            for k in 0..frames.len() - gap {
                for j in 1..gap {
                    let (from, to) = (&frames[k].scene, &frames[k + gap].scene);
                    let plan = openosaka_scene::scene::BlendPlan::new(from, to).unwrap();
                    let mut blend = to.clone();
                    plan.apply(from, to, j as f32 / gap as f32, &mut blend);
                    for (m, truth) in blend.palette_rows.iter().zip(&frames[k + j].scene.palette_rows) {
                        for p in &probes {
                            worst = worst.max(dist(apply(m, p), apply(truth, p)));
                        }
                    }
                }
            }
            worst
        };
        let (two, ten) = (worst(super::MAX_BLEND_TICKS as usize), worst(10));
        println!("worst palette error: gap 2 {two:.2}, gap 10 {ten:.2}");
        assert!(two * 2.5 < ten, "gap 2 {two} vs gap 10 {ten}");
        Ok(())
    })
    .unwrap();
}

/// With a publish span, a fast run publishes a real state every `MAX_BLEND_TICKS` updates or less, a slow
/// presenter (a poll every four publications) still finds the unseen frame before each one, and the update rate
/// stays `60 x speed`.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_fast_run_publishes_frames_at_most_two_updates_apart() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    let mut spec = real_spec(&assets, &pointer, false);
    spec.persistence = None;
    spec.visual.secondary_physics = false;
    super::build::with_world(spec, |input| {
        let shared = super::shared::Shared::new(false);
        shared.set_speed_milli(3000);
        shared.set_publish_span(super::MAX_BLEND_TICKS as u32);
        let wake = |_: super::shared::Wake| true;
        thread::scope(|scope| {
            let _pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None));
            let (mut pairs, mut widest, mut first) = (0u32, 0u64, None);
            let (mut last, began) = (0u64, Instant::now());
            while began.elapsed() < Duration::from_secs(4) {
                if let Some(frame) = shared.take() {
                    if first.is_none() && frame.updates > 0 {
                        first = Some((Instant::now(), frame.updates));
                    }
                    if let Some(previous) = frame.previous.as_ref() {
                        pairs += 1;
                        widest = widest.max(frame.updates - previous.updates);
                    }
                    last = frame.updates;
                }
                thread::sleep(Duration::from_millis(40));
            }
            shared.stop.store(true, std::sync::atomic::Ordering::Release);
            shared.finish(false);
            let (at, from) = first.expect("the run published frames");
            let rate = (last - from) as f64 / at.elapsed().as_secs_f64().max(1e-9);
            println!("pairs {pairs}, widest {widest}, rate {rate:.1}/s");
            assert!(pairs > 20 && widest <= super::MAX_BLEND_TICKS, "pairs {pairs} widest {widest}");
            Ok(())
        })
    })
    .unwrap();
}

/// A panicking frontend loop must not leave the pass thread waiting for `finish` (the scope join would
/// hang): the unwind guard marks the end fatal, so no save is written either.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
#[cfg(unix)]
fn frontend_panic_unwinds_without_hanging_or_saving() {
    use std::{thread, time::Instant};
    let scratch = Scratch::new("unwind");
    let profile = scratch.join("profile");
    let pointer = super::input::CameraPointer::default();
    let spec = ending_spec(&pointer, seeded(profile.clone(), fixture_image("ending-profile")));
    super::build::with_world(spec, |input| {
        let shared = super::shared::Shared::new(false);
        let wake = |_: super::shared::Wake| true;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            thread::scope(|scope| {
                let _unwind = super::FinishOnUnwind(&shared);
                let _pass = scope.spawn(|| super::passes::modern_passes(input, &shared, &wake, Instant::now(), None));
                panic!("frontend loop panicked");
            })
        }));
        assert!(outcome.is_err());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        std::fs::read(profile.join("save.openosaka")).unwrap(),
        fixture_image("ending-profile"),
        "the seeded primary is untouched"
    );
}

/// Qualified Runtime progression (the original's distributed `tsu_han.dat`, `WindowConfig` 1 = the default) and the seed
/// that diverged the committed camera from update 241 before the camera candidate consumed the authoritative pose.
/// Every world built from it gets its own profile, seeded from that save.
struct RealAssets {
    scratch: Scratch,
}

fn real_assets() -> RealAssets {
    RealAssets { scratch: Scratch::new("real") }
}

fn real_spec<'a>(
    assets: &'a RealAssets,
    pointer: &'a super::input::CameraPointer,
    smooth: bool,
) -> super::build::WorldSpec<'a> {
    static WORLDS: AtomicU32 = AtomicU32::new(0);
    let profile = assets.scratch.join(format!("profile-{}", WORLDS.fetch_add(1, Ordering::Relaxed)));
    let mut visual = openosaka_config::VisualOptions::original();
    visual.smooth_transitions = smooth;
    super::build::WorldSpec {
        content: content(),
        seed: Some(1791895437),
        world_seconds: None,
        pacing: openosaka_config::Pacing::Modern,
        visual,
        resolution: Some(1),
        camera_auto: None,
        hirahira: None,
        menu: false,
        initialize: false,
        clip: false,
        audio: Some(false),
        volume: 0,
        headless: true,
        clicks: vec![],
        autobuy_ms: None,
        quiet: false,
        journal: None,
        pointer,
        persistence: seeded(profile, fixture_image("original-profile")),
    }
}

/// Skipping the frame build of some passes (wallpaper on-demand preparation) must not touch the simulation or
/// the frames of the passes that do prepare.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn skipped_presentations_do_not_change_simulation_or_later_frames() {
    use super::diagnostics::{frame_digest, state_line};
    let assets = real_assets();
    let run = |skip: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut digests = Vec::new();
            for pass in 0..900_u64 {
                world.set_prepare_presentation(!skip || pass % 3 == 0);
                world.pass(1, false)?;
                if pass % 3 == 0 {
                    digests.push((pass, frame_digest(world.presentation.as_ref().unwrap())));
                }
            }
            Ok((state_line(&world.sim), digests))
        })
        .unwrap()
    };
    let (state_a, frames_a) = run(false);
    let (state_b, frames_b) = run(true);
    assert_eq!(state_a, state_b);
    assert_eq!(frames_a, frames_b);
}

/// Real autonomous chain (walk arrivals, door handoffs, actions) at one pass per update: the committed camera
/// words (what the profile save writes) and the whole sim state line are the same with smooth transitions on and
/// off, and an off/off control is identical too. Presentation may differ; authoritative state may not.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_leave_committed_camera_and_sim_state_authoritative() {
    let assets = real_assets();
    let run = |smooth: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let mut states = Vec::new();
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
            }
            Ok((world.scene.committed_camera_words(), states))
        })
        .unwrap()
    };
    let off = run(false);
    assert_eq!(off, run(false), "off/off control is deterministic");
    assert_eq!(off, run(true), "smooth transitions changed authoritative camera/sim state");
}

/// `smooth_transitions=off` is the Original path: every published bone is the authoritative scalar set, bit for bit,
/// the smoother's world-frame state is never touched, and the simulation (sim state line, committed camera) is
/// identical to the on-mode run, so the layer cannot change gameplay.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_off_publishes_the_authoritative_pose_bit_for_bit() {
    let assets = real_assets();
    let run = |smooth: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let (mut states, mut compared, mut differing) = (Vec::new(), 0, 0);
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                let pose = world.sim.actor().pose.osaka();
                assert_eq!(world.transition.samples().len(), pose.len());
                for (sample, transform) in world.transition.samples().iter().zip(pose) {
                    compared += 1;
                    differing += usize::from(sample.scalars.map(f32::to_bits) != transform.scalars().map(f32::to_bits));
                }
                if !smooth {
                    assert!(
                        world.transition.frames_untouched(),
                        "off mode touched the smoother's frames at update {update}"
                    );
                }
            }
            Ok((world.scene.committed_camera_words(), states, compared, differing))
        })
        .unwrap()
    };
    let off = run(false);
    assert!(off.2 > 0);
    assert_eq!(off.3, 0, "off mode published {} bones that differ from the authoritative pose", off.3);
    let on = run(true);
    assert!(on.3 > 0, "the control (on) must actually present something different, else the check proves nothing");
    assert_eq!((&off.0, &off.1), (&on.0, &on.1), "the layer changed authoritative camera/sim state");
}

/// A repeated clip (`A, A` with or without a blend marker) is a visible source discontinuity: the controller
/// retires the first run (current -> none) and `set` restarts the object, so `PoseBoundary` changes at the restart
/// and the layer sees a Boundary. Read-only observation of the controller: nothing in the simulation is altered.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_repeated_clip_is_seen_as_a_boundary_with_and_without_a_blend_marker() {
    use openosaka_sim::{
        action::Command,
        registry::{ENTRIES, Kind},
    };
    let assets = real_assets();
    let entry = ENTRIES.iter().position(|e| matches!(e.kind, Kind::Clip { .. })).expect("a clip entry");
    for blend in [false, true] {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            world.sim.set_scripted_only(true);
            let name = ENTRIES[entry].action;
            let play = vec!["300t".to_string()];
            assert!(world.sim.push_command(&Command { name, params: play.clone() }));
            if blend {
                assert!(world.sim.push_command(&Command { name: "blend", params: vec!["0".into(), "30".into()] }));
            }
            assert!(world.sim.push_command(&Command { name, params: play }));
            let (mut starts, mut restart_boundary, mut gap) = (0, false, false);
            for _ in 0..600 {
                let before = super::transition::PoseBoundary::read(&world.sim);
                world.pass(1, false)?;
                let c = world.sim.controller();
                if c.state() == 0 {
                    gap = true;
                }
                if c.state() != 0 && c.current() == Some(entry) && (starts == 0 || gap) {
                    starts += 1;
                    if starts == 2 {
                        restart_boundary = before != super::transition::PoseBoundary::read(&world.sim);
                        break;
                    }
                    gap = false;
                }
            }
            assert_eq!(starts, 2, "blend {blend}: the clip must start twice");
            assert!(restart_boundary, "blend {blend}: the restart of the same clip must change PoseBoundary");
            Ok(())
        })
        .unwrap();
    }
}

/// F5: a handoff (or teleport) step is one-shot; the next boundary must not read its negative as a second
/// counter-move.
#[cfg(feature = "modern-visuals")]
#[test]
fn koshi_shift_does_not_remember_a_one_shot_step_as_steady_motion() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset[0], 50.0, "the handoff is followed");
    shift.advance(&[-50.0, 0.0, 0.0], &[50.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset[0], 50.0, "a following boundary without motion must not undo it");
    // Reset (teleport): koshi +100 and the instance -100 in one update, then a still boundary.
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Reset);
    shift.advance(&[100.0, 0.0, 0.0], &[-100.0, 0.0, 0.0], VisualEvent::Boundary);
    assert_eq!(shift.offset, [0.0; 3], "the reset step was counted as a handoff by the next boundary");
}

/// The instance stopping while koshi's counter-move stops with it, inside a running blend, is an exchange between the
/// two, not a velocity change of the blended channel.
#[cfg(feature = "modern-visuals")]
#[test]
fn koshi_shift_follows_an_exchange_with_the_instance_inside_a_blend() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    for k in 1..=3 {
        shift.advance(&[-2.25 * k as f32, 0.0, 0.0], &[2.25 * k as f32, 0.0, 0.0], VisualEvent::Continue);
    }
    // The start of the counter-move is the first exchange; the steady motion after it adds nothing.
    assert!((shift.offset[0] - 2.25).abs() < 1e-5, "{:?}", shift.offset);
    shift.advance(&[-6.75, 0.0, 0.0], &[6.75, 0.0, 0.0], VisualEvent::Continue);
    assert!(shift.offset[0].abs() < 1e-5, "the stop was read as koshi's own velocity change: {:?}", shift.offset);
}

/// A relocation of room size (the instance steps by hundreds of units, with koshi's pop cancelling it as at a door or adding to
/// it as into the bed) is recognised so that every bone is cut; a walk arrival's instance step (3 to 125 units in natural
/// play) and a koshi pop with the instance in place are not. A smaller relocation (a koshi pop with an instance move of 60
/// units that does not cancel it) is still followed by koshi's channel alone, as before.
#[cfg(feature = "modern-visuals")]
#[test]
fn a_relocation_is_told_from_a_pose_pop_and_a_handoff() {
    use super::{transition::KoshiShift, visual::VisualEvent};
    let shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    assert!(shift.instance_leaps(&[-210.0, 0.0, 313.0]), "into the bed or through a door");
    assert!(!shift.instance_leaps(&[0.0; 3]), "a pose pop with the instance in place stays a blend");
    assert!(!shift.instance_leaps(&[3.0, 0.0, 0.0]), "a walk arrival's handoff stays a blend");
    assert!(!shift.instance_leaps(&[96.0, 0.0, 0.0]), "the largest natural handoff (a TV chair) stays a blend");
    let mut steady = KoshiShift::new([0.0; 3], [0.0; 3]);
    steady.advance(&[0.0; 3], &[1.6, 0.0, 0.0], VisualEvent::Continue);
    steady.advance(&[0.0; 3], &[3.2, 0.0, 0.0], VisualEvent::Continue);
    assert!(!steady.instance_leaps(&[4.8, 0.0, 0.0]), "a steady walking step is not an instance leap");
    let mut moved = KoshiShift::new([0.0; 3], [0.0; 3]);
    moved.advance(&[80.0, 0.0, -20.0], &[0.0, 0.0, 60.0], VisualEvent::Boundary);
    assert_eq!(moved.offset, [-80.0, 0.0, 20.0]);
}

/// The gameplay instance translation passes through unblended and is kept out of koshi's blended frame: a stop of
/// the instance leaves nothing in the residual (blending in a frame that includes it carried its velocity on for
/// ~20 units), while a handoff (instance +D, koshi world -D) stays continuous in the composite.
#[cfg(feature = "modern-visuals")]
#[test]
fn koshi_blend_frame_ignores_instance_stop_and_follows_handoff() {
    use super::{
        transition::KoshiShift,
        visual::{VisualEvent, VisualNode},
    };
    let pose = |x: f32| [x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    // `include_instance`: the control that blends the composite (koshi + instance) as one channel.
    let run = |include_instance: bool, handoff: bool| {
        let mut instance = 0.0_f32;
        let mut shift = KoshiShift::new([0.0; 3], [0.0; 3]);
        let mut node = VisualNode::new(pose(0.0));
        let (mut worst_stop, mut worst_step, mut previous) = (0.0_f32, 0.0_f32, 0.0_f32);
        for update in 1..=120 {
            // The instance runs at 5 units/update, stops at update 40 (a boundary), and hands off at update 80.
            let mut event = VisualEvent::Continue;
            let mut koshi = 0.0_f32;
            if update < 40 {
                instance += 5.0;
            }
            if update == 40 {
                event = VisualEvent::Boundary;
            }
            if update >= 80 && handoff {
                koshi = -50.0;
            }
            if update == 80 && handoff {
                event = VisualEvent::Boundary;
                instance += 50.0;
            }
            shift.advance(&[koshi, 0.0, 0.0], &[instance, 0.0, 0.0], event);
            let channel = if include_instance { koshi + instance } else { koshi + shift.offset[0] };
            let presented = node.update(&pose(channel), true, event, 16.667).scalars[0];
            // World position the renderer builds: the blended channel, plus the instance when it is not in it.
            let composite = if include_instance { presented } else { presented - shift.offset[0] + instance };
            if (40..70).contains(&update) {
                worst_stop = worst_stop.max((composite - instance).abs());
            }
            if update >= 80 {
                worst_step = worst_step.max((composite - previous).abs());
            }
            previous = composite;
        }
        (worst_stop, worst_step)
    };
    let (glide, _) = run(true, false);
    assert!(glide > 5.0, "the control (instance in the blended frame) must glide, got {glide}");
    let (stop, _) = run(false, false);
    assert!(stop < 0.01, "composite strayed {stop} units from the instance after its stop");
    let (_, step) = run(false, true);
    assert!(step < 0.01, "handoff moved the composite by {step} units");
}

/// Hair-tip flicker: the smoother's Boundary window must not clear the seven hair-anchor override roots. Real
/// world through the stand->none->walk boundary near update 1047 (seed 1791895437): every update after the
/// first consumes all seven roots with their solver override still installed.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smooth_transitions_keep_hair_anchor_overrides_through_a_boundary() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        let mut boundaries = 0;
        let mut last = None;
        for update in 1..=1100_u64 {
            world.pass(1, false)?;
            let c = world.sim.controller();
            let now = (c.current(), c.pending(), c.state(), c.blending());
            if update > 1 && last != Some(now) {
                boundaries += 1;
            }
            last = Some(now);
            if update > 1 {
                assert_eq!(
                    world.scene.hair_override_at_consume(),
                    [true; 7],
                    "update {update}: a hair root lost its override"
                );
            }
        }
        assert!(boundaries > 0, "the window must contain a natural animation boundary");
        Ok(())
    })
    .unwrap();
}

/// A body that pops is re-seeded under, and a body that the presentation glides is carried through, the 3-unit baseline step.
/// Smooth off: loose cloth is re-seeded at the snap ticks (max loose step >= 3, Original). Smooth on: the dress is carried (no
/// cloth-only pop): at each authoritative snap tick the loose cloth moves no more than the presented pins glide plus 1 unit
/// (tick 5410 is a body relocation too, but not a real teleport: it blends as before).
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn smoothed_cloth_is_carried_through_a_baseline_step_not_reseeded() {
    let assets = real_assets();
    const SNAPS: [u64; 7] = [749, 1048, 2248, 3176, 3757, 5410, 5968];
    for smooth in [false, true] {
        let pointer = super::input::CameraPointer::default();
        let mut spec = real_spec(&assets, &pointer, smooth);
        spec.world_seconds = Some(43200.0);
        let steps = super::build::with_world(spec, |input| {
            let mut world = input.build()?;
            let states = |world: &super::autonomous::Autonomous<'_>| -> Vec<([f32; 3], bool)> {
                world
                    .scene
                    .cloth_states()
                    .flat_map(|(points, mask)| points.iter().zip(mask).map(|(p, l)| (*p, *l)).collect::<Vec<_>>())
                    .collect()
            };
            let mut before = states(&world);
            let mut steps = Vec::new();
            for update in 1..=5968_u64 {
                world.pass(1, false)?;
                let after = states(&world);
                if SNAPS.contains(&update) {
                    let max_step = |loose: bool| {
                        before
                            .iter()
                            .zip(&after)
                            .filter(|(a, _)| a.1 == loose)
                            .map(|(a, b)| {
                                ((a.0[0] - b.0[0]).powi(2) + (a.0[1] - b.0[1]).powi(2) + (a.0[2] - b.0[2]).powi(2))
                                    .sqrt()
                            })
                            .fold(0.0_f32, f32::max)
                    };
                    steps.push((update, max_step(true), max_step(false)));
                }
                before = after;
            }
            Ok(steps)
        })
        .unwrap();
        for (update, loose, pins) in steps {
            if !smooth {
                if [749, 3757, 5968].contains(&update) {
                    assert!(loose >= 3.0, "off: loose step at {update} is {loose}");
                }
            } else if [1048, 2248, 3176, 5410].contains(&update) {
                assert!(loose <= pins + 1.0, "on: loose step {loose} at {update} exceeds pin glide {pins} + 1");
            }
        }
    }
}

/// Catch-up callbacks (several updates in one pass) then a paused Resolution change: the shown frame keeps its
/// camera view, palettes and metadata and only its projection (and revision) change; no simulation time passes.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn catch_up_then_resolution_reprojects_the_shown_frame_only() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        for _ in 0..40 {
            world.pass(1, false)?;
        }
        // 55 ms of backlog: three callbacks; the shown frame is the last one.
        assert!(world.pass(3, false)? > 1);
        let mut shown = super::passes::snapshot(&mut world)?;
        let (updates_now, rng_now) = (world.sim.updates(), world.sim.rng_state());
        let (view, palette, old_projection, old_revision) = (
            shown.scene.camera.view,
            shown.scene.palette_rows.clone(),
            shown.scene.camera.projection,
            shown.scene.revision,
        );
        let shown_updates = shown.updates;
        world.apply_menu(super::shared::MenuCommand::Resolution(2))?;
        let to = world.reprojection()?;
        shown.scene.reproject(&to);
        assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates_now, rng_now));
        assert_eq!(shown.updates, shown_updates);
        assert_eq!(shown.scene.camera.view, view);
        assert_eq!(shown.scene.palette_rows, palette);
        assert_ne!(shown.scene.camera.projection, old_projection);
        // Only the aspect moved: the shown frame keeps its own FOV, whatever the live zoom did after it.
        assert_eq!(shown.scene.camera.projection[5].to_bits(), old_projection[5].to_bits());
        assert_eq!(shown.scene.camera.projection[0].to_bits(), (old_projection[5] / 1.25).to_bits());
        assert!(shown.scene.revision > old_revision);
        let skin =
            shown.scene.draws.iter().find(|d| d.shader_family == openosaka_scene::scene::ShaderFamily::Skin3).unwrap();
        assert_eq!(skin.matrix_rows, shown.scene.projection_rows);
        Ok(())
    })
    .unwrap();
}

#[cfg(feature = "modern-physics")]
fn secondary_spec<'a>(
    assets: &'a RealAssets,
    pointer: &'a super::input::CameraPointer,
    secondary: bool,
) -> super::build::WorldSpec<'a> {
    let mut spec = real_spec(assets, pointer, true);
    spec.visual.secondary_physics = secondary;
    spec
}

/// Secondary physics: the collider world builds from the real scene (every bone and room mesh exists), never moves a
/// pin (pin positions are bit-identical to the off run), never touches authoritative state, and loose cloth over
/// the floor footprint never ends a tick below it.
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_keeps_pins_exact_and_authoritative_state_untouched() {
    let assets = real_assets();
    let run = |secondary: bool| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(secondary_spec(&assets, &pointer, secondary), |input| {
            let mut world = input.build()?;
            let mut states = Vec::new();
            let mut pins = Vec::new();
            let mut lowest = f32::INFINITY;
            for update in 1..=700_u64 {
                world.pass(1, update % 100 == 0)?;
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                for (points, loose) in world.scene.cloth_states() {
                    for (point, _) in points.iter().zip(loose).filter(|(_, loose)| !**loose) {
                        pins.extend(point.map(f32::to_bits));
                    }
                    for (point, _) in points.iter().zip(loose).filter(|(_, loose)| **loose) {
                        if point[0].abs() < 4.0 && point[2].abs() < 4.0 {
                            lowest = lowest.min(point[1]);
                        }
                    }
                }
            }
            Ok((states, pins, lowest, world.scene.secondary_stats()))
        })
        .unwrap()
    };
    let (off_states, off_pins, _, off_stats) = run(false);
    let (on_states, on_pins, on_lowest, on_stats) = run(true);
    assert_eq!(off_stats, None);
    assert!(on_stats.is_some(), "secondary physics on must build the world");
    assert_eq!(on_states, off_states, "secondary physics changed authoritative simulation state");
    assert!(on_pins == off_pins, "a contact moved a pin");
    assert!(on_lowest >= -1e-4, "a loose point over the floor footprint ended a tick below it: y {on_lowest}");
    assert!(on_stats.unwrap().pushed > 0, "the window must exercise a push-out");
}

/// Secondary physics on the real assets: `on` leaves the authoritative state and every cloth pin identical (nothing
/// reads the hair or the dress back) and changes the hair and the dress themselves.
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_changes_only_the_hair_and_the_dress() {
    let assets = real_assets();
    let run = |secondary: bool| {
        let pointer = super::input::CameraPointer::default();
        let mut spec = real_spec(&assets, &pointer, true);
        spec.world_seconds = Some(43200.0);
        spec.visual.secondary_physics = secondary;
        super::build::with_world(spec, |input| {
            let mut world = input.build()?;
            let (mut trace, mut pins, mut states) = (Vec::new(), Vec::new(), Vec::new());
            for update in 1..=1500_u64 {
                world.pass(1, update % 100 == 0)?;
                trace.push(world.scene.secondary_digest());
                if update % 100 == 0 {
                    states.push(world.presentation_state.clone().unwrap());
                }
                for (points, loose) in world.scene.cloth_states() {
                    pins.extend(
                        points
                            .iter()
                            .zip(loose)
                            .filter(|(_, loose)| !**loose)
                            .flat_map(|(point, _)| point.map(f32::to_bits)),
                    );
                }
            }
            Ok((trace, pins, states, world.scene.secondary_stats()))
        })
        .unwrap()
    };
    let (off, off_pins, off_states, off_stats) = run(false);
    let (on, on_pins, on_states, on_stats) = run(true);
    assert_eq!(off_stats, None, "the original solvers must never count a modern contact");
    assert!(on_stats.is_some());
    assert_eq!(on_states, off_states, "the modern physics changed authoritative state");
    assert!(on_pins == off_pins, "the modern physics moved a cloth pin");
    assert!(on.iter().zip(&off).any(|(a, b)| a[0] != b[0]), "the modern hair never differed from the original");
    assert!(on.iter().zip(&off).any(|(a, b)| a[1..] != b[1..]), "the modern dress never differed from the original");
}

/// With secondary physics on, a pass of several callbacks presents its last callback: the shown cloth bytes equal those of
/// the same number of single-callback passes, and stay the solver's own allocation.
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn secondary_physics_catch_up_keeps_the_shown_cloth_frame_and_allocation() {
    let assets = real_assets();
    let shown_after = |schedule: &[f32]| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(secondary_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut callbacks = 0;
            let mut engine = openosaka_sim::scheduler::EnginePass::default();
            for &elapsed in schedule {
                callbacks = world.pass(engine.run(elapsed, openosaka_sim::scheduler::INTERVAL_MS), false)?;
            }
            let presentation = world.presentation.as_ref().unwrap();
            let shown: Vec<Vec<u8>> =
                presentation.cloths.iter().map(|cloth| cloth.output_vertices().to_vec()).collect();
            let same_allocation = presentation
                .cloths
                .iter()
                .zip(world.scene.cloth_outputs())
                .all(|(shown, solver)| shown.output_vertices().as_ptr() == solver.as_ptr());
            Ok((callbacks, shown, same_allocation))
        })
        .unwrap()
    };
    let (_, canonical, _) = shown_after(&[openosaka_sim::scheduler::INTERVAL_MS; 43]);
    let mut grouped = vec![openosaka_sim::scheduler::INTERVAL_MS; 40];
    grouped.push(55.0);
    let (callbacks, shown, same_allocation) = shown_after(&grouped);
    assert!(callbacks > 1);
    assert_eq!(shown, canonical, "the grouped pass did not present its last callback");
    assert!(same_allocation, "catch-up callbacks reallocated the shown cloth");
}

/// Secondary digests (Hair/force, then each cloth) keyed by `sim.updates()` after every pass of `schedule`.
fn secondary_trace(
    pacing: openosaka_config::Pacing,
    ticks: u64,
    schedule: &[f32],
) -> std::collections::BTreeMap<u64, Vec<u64>> {
    secondary_trace_with(pacing, ticks, schedule, false)
}

/// `secondary` turns on `secondary_physics` (a natural run, world seconds 43200).
fn secondary_trace_with(
    pacing: openosaka_config::Pacing,
    ticks: u64,
    schedule: &[f32],
    secondary: bool,
) -> std::collections::BTreeMap<u64, Vec<u64>> {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    let mut spec = real_spec(&assets, &pointer, true);
    spec.pacing = pacing;
    if secondary {
        spec.world_seconds = Some(43200.0);
        spec.visual.secondary_physics = true;
    }
    super::build::with_world(spec, |input| {
        let mut world = input.build()?;
        let mut trace = std::collections::BTreeMap::new();
        let mut pass = 0;
        let mut engine = openosaka_sim::scheduler::EnginePass::default();
        while world.sim.updates() < ticks {
            world.pass(engine.run(schedule[pass % schedule.len()], openosaka_sim::scheduler::INTERVAL_MS), false)?;
            pass += 1;
            trace.insert(world.sim.updates(), world.scene.secondary_digest());
        }
        Ok(trace)
    })
    .unwrap()
}

const GROUPINGS: [&[f32]; 3] = [&[33.4], &[50.1], &[16.0, 17.0, 17.0]];

/// Modern pacing: Hair, force and every cloth are bit-identical at each logical tick to the exact-interval
/// single-callback run, whatever the grouping or millisecond rounding.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_secondary_state_is_independent_of_pass_grouping() {
    let canonical = secondary_trace(openosaka_config::Pacing::Modern, 610, &[openosaka_sim::scheduler::INTERVAL_MS]);
    for schedule in GROUPINGS {
        let grouped = secondary_trace(openosaka_config::Pacing::Modern, 600, schedule);
        assert!(
            schedule[0] < 20.0 || grouped.len() < canonical.len() * 3 / 4,
            "{schedule:?} must actually group callbacks"
        );
        for (updates, digest) in &grouped {
            assert_eq!(digest, &canonical[updates], "{schedule:?} at update {updates}");
        }
    }
}

/// The same Modern grouping contract with the secondary physics on, through the first walk and the hands-up
/// window: the modern solver must not make the secondary state depend on callback grouping.
#[cfg(feature = "modern-physics")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_secondary_state_with_secondary_physics_is_independent_of_pass_grouping() {
    let canonical =
        secondary_trace_with(openosaka_config::Pacing::Modern, 1410, &[openosaka_sim::scheduler::INTERVAL_MS], true);
    for schedule in GROUPINGS {
        let grouped = secondary_trace_with(openosaka_config::Pacing::Modern, 1400, schedule, true);
        for (updates, digest) in &grouped {
            assert_eq!(digest, &canonical[updates], "{schedule:?} at update {updates}");
        }
    }
}

/// Original pacing keeps today's per-pass contract: exact-interval passes match the canonical run, while a
/// catch-up pass (cloth once per pass with the pass's elapsed time, force shared with catch-up Hair) does not.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn original_pacing_keeps_the_per_pass_secondary_contract() {
    let canonical = secondary_trace(openosaka_config::Pacing::Modern, 600, &[openosaka_sim::scheduler::INTERVAL_MS]);
    assert_eq!(
        secondary_trace(openosaka_config::Pacing::Original, 600, &[openosaka_sim::scheduler::INTERVAL_MS]),
        canonical
    );
    let grouped = secondary_trace(openosaka_config::Pacing::Original, 600, &[50.1]);
    assert!(grouped.iter().any(|(updates, digest)| digest != &canonical[updates]));
}

/// Callbacks before the last of a Modern pass advance state only: the shown frame's cloth bytes are the last
/// callback's canonical bytes and stay the solver's own allocation (no copy-on-write).
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn modern_catch_up_keeps_the_shown_cloth_frame_and_allocation() {
    let assets = real_assets();
    let shown_after = |schedule: &[f32]| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, true), |input| {
            let mut world = input.build()?;
            let mut callbacks = 0;
            let mut engine = openosaka_sim::scheduler::EnginePass::default();
            for &elapsed in schedule {
                callbacks = world.pass(engine.run(elapsed, openosaka_sim::scheduler::INTERVAL_MS), false)?;
            }
            let presentation = world.presentation.as_ref().unwrap();
            assert!(!presentation.cloths.is_empty());
            let shown: Vec<Vec<u8>> =
                presentation.cloths.iter().map(|cloth| cloth.output_vertices().to_vec()).collect();
            let same_allocation = presentation
                .cloths
                .iter()
                .zip(world.scene.cloth_outputs())
                .all(|(shown, solver)| shown.output_vertices().as_ptr() == solver.as_ptr());
            Ok((callbacks, shown, same_allocation))
        })
        .unwrap()
    };
    let (_, canonical, _) = shown_after(&[openosaka_sim::scheduler::INTERVAL_MS; 43]);
    let mut grouped = vec![openosaka_sim::scheduler::INTERVAL_MS; 40];
    grouped.push(55.0);
    let (callbacks, shown, same_allocation) = shown_after(&grouped);
    assert!(callbacks > 1);
    assert_eq!(shown, canonical, "the grouped pass did not present its last callback");
    assert!(same_allocation, "catch-up callbacks reallocated the shown cloth");
}

/// Startup paused, small -> big -> small (and a different aspect) without a simulation callback. The renderer
/// requires dynamic c4 rows to equal generated PV exactly, not the near-equal clip-X rescale of the old PV.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn successive_paused_resolution_changes_keep_dynamic_c4_exactly_generated_pv() {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        world.apply_menu(super::shared::MenuCommand::Resolution(0))?;
        let mut shown = world.initial_frame()?;
        let (updates, rng, view, fov) =
            (world.sim.updates(), world.sim.rng_state(), shown.scene.camera.view, shown.scene.camera.projection[5]);
        for resolution in [1, 0, 2, 0, 1, 0] {
            world.apply_menu(super::shared::MenuCommand::Resolution(resolution))?;
            shown.scene.reproject(&world.reprojection()?);
            assert_eq!((world.sim.updates(), world.sim.rng_state()), (updates, rng));
            assert_eq!(shown.scene.camera.view, view);
            assert_eq!(shown.scene.camera.projection[5].to_bits(), fov.to_bits());
            let dynamic: Vec<_> = shown
                .scene
                .draws
                .iter()
                .filter(|draw| draw.shader_family == openosaka_scene::scene::ShaderFamily::Dynamic)
                .collect();
            assert!(!dynamic.is_empty(), "startup fixture must exercise the renderer's dynamic c4 contract");
            for draw in dynamic {
                assert_eq!(
                    draw.matrix_rows, shown.scene.pv_rows,
                    "resolution {resolution}: dynamic c4 must equal generated PV"
                );
            }
        }
        Ok(())
    })
    .unwrap();
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn first_walk_does_not_extrapolate_constructor_placement_as_motion() {
    use openosaka_core::math::{bind_matrix, inverse, multiply};
    let assets = real_assets();
    let run = |smooth| {
        let pointer = super::input::CameraPointer::default();
        super::build::with_world(real_spec(&assets, &pointer, smooth), |input| {
            let source = input.assets;
            let mut world = input.build()?;
            let mut positions = Vec::new();
            for _ in 0..11 {
                world.pass(1, false)?;
                let shown = super::passes::snapshot(&mut world)?;
                let scene = &shown.scene;
                let (draw, slot, bone) = scene
                    .draws
                    .iter()
                    .find_map(|draw| {
                        (source.assets[draw.asset_index].name == "OSAKA")
                            .then(|| {
                                source.assets[draw.asset_index].material_bones[draw.material_index]
                                    .iter()
                                    .enumerate()
                                    .find_map(|(slot, bone)| {
                                        let node = &source.assets[bone.asset].model.transforms[bone.transform];
                                        (node.name == "koshi").then_some((draw, slot, node))
                                    })
                            })
                            .flatten()
                    })
                    .expect("the visible actor must contain koshi");
                let rows = scene.palette_rows[draw.palette_rows.start + slot];
                let mut palette = [0.0; 16];
                for column in 0..4 {
                    for row in 0..3 {
                        palette[column * 4 + row] = rows[row][column];
                    }
                }
                palette[15] = 1.0;
                let global = multiply(
                    &inverse(&bind_matrix(bone.bind_tail.as_ref().unwrap()))?,
                    &multiply(&palette, &inverse(&scene.camera.view)?),
                );
                positions.push([global[12], global[13], global[14]]);
            }
            Ok(positions)
        })
        .unwrap()
    };
    let distance = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
    let source = run(false);
    let presented = run(true);
    let travel: f32 = source.windows(2).map(|pair| distance(pair[0], pair[1])).sum();
    let deviation =
        source.iter().zip(&presented).map(|(&source, &presented)| distance(source, presented)).fold(0.0, f32::max);
    assert!(
        deviation <= travel,
        "initial blend launched koshi: deviation {deviation}, whole-window source travel {travel}"
    );
}

/// A koshi pop larger than any place in the room, with the instance in place, is the clip putting the body somewhere else (the
/// teleporter clip leaves for the sky and `doorIn00` brings it back: 2993 units). Only a real teleport is tested for it (the
/// layer cuts there, see `a_teleporter_use_is_cut_for_every_bone`); a pop inside the room (770 units in the forced matrix)
/// is not it and stays a blend.
#[cfg(feature = "modern-visuals")]
#[test]
fn a_koshi_pop_that_leaves_the_room_is_told_from_one_inside_it() {
    use super::transition::KoshiShift;
    let shift = KoshiShift::new([2003.0, 2072.0, 69.0], [0.0; 3]);
    assert!(shift.leaves_the_room(&[-210.0, 72.0, 316.0]));
    let shift = KoshiShift::new([0.0; 3], [0.0; 3]);
    assert!(!shift.leaves_the_room(&[770.0, 0.0, 0.0]));
}

/// The body event of [`super::transition::Transition::present`] is `Glide` exactly while the layer carries the body: smoothing
/// on, no reset of the layer, and a presented instance or bone that is not the authoritative one bit for bit. After every update
/// of a scripted-only run (real content) `present` is called again with no boundary and no time (a continuation), and with a
/// reset: the first must agree with the words it presented, the second must present the authoritative pose, `Authoritative`.
/// With smoothing off the event is always `Authoritative`; the run must contain updates the layer glided in.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn the_body_event_is_a_glide_exactly_while_the_layer_carries_the_body() {
    use openosaka_scene::secondary::BodyEvent;
    const UPDATES: u32 = 2400;
    let assets = real_assets();
    for smooth in [false, true] {
        let pointer = super::input::CameraPointer::default();
        let glides = super::build::with_world(real_spec(&assets, &pointer, smooth), |input| {
            let mut world = input.build()?;
            let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
            let mut glides = 0_u32;
            for _ in 0..UPDATES {
                world.pass(1, false)?;
                for reset_pose in [false, true] {
                    let step = super::transition::Step {
                        boundary: false,
                        reset_pose,
                        gate_changed: false,
                        teleport: false,
                        dt: 0.0,
                        smooth,
                    };
                    let presented = world.transition.present(world.sim.actor(), &step)?;
                    let actor = world.sim.actor();
                    let differing = bits(&presented.instance) != bits(&actor.instance)
                        || world
                            .transition
                            .samples()
                            .iter()
                            .zip(actor.pose.osaka())
                            .any(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()));
                    let expected =
                        if smooth && !reset_pose && differing { BodyEvent::Glide } else { BodyEvent::Authoritative };
                    assert_eq!(presented.body, expected, "smooth {smooth}, reset {reset_pose}, differing {differing}");
                    assert!(!(reset_pose && differing), "a reset presents the authoritative pose");
                    glides += u32::from(presented.body == BodyEvent::Glide);
                }
            }
            Ok(glides)
        })
        .unwrap();
        assert_eq!(glides > 0, smooth, "smooth {smooth}: {glides} glides");
    }
}

/// Plays `commands` (scripted only, real content, smoothing on) and returns, for every update in which the gameplay instance
/// moves by more than room size, how many presented bones differ from the authoritative pose (and whether the presented
/// instance does): `(update, moved, differing)`; a cut update has `differing == 0`.
#[cfg(feature = "modern-visuals")]
fn relocation_updates(
    commands: Vec<openosaka_sim::action::Command>,
    watch: &[&str],
    updates: u32,
) -> Vec<(u32, f32, usize)> {
    let assets = real_assets();
    let pointer = super::input::CameraPointer::default();
    super::build::with_world(real_spec(&assets, &pointer, true), |input| {
        let mut world = input.build()?;
        world.sim.set_scripted_only(true);
        for command in &commands {
            assert!(world.sim.push_command(command));
        }
        let mut instance = world.sim.actor().instance;
        let mut current = world.sim.controller().current();
        let mut found = Vec::new();
        for update in 0..updates {
            world.pass(1, false)?;
            let now = world.sim.actor().instance;
            let moved = (0..3).map(|axis| (now[axis] - instance[axis]).powi(2)).sum::<f32>().sqrt();
            instance = now;
            let started = world.sim.controller().current();
            let watched = started != current
                && started.is_some_and(|index| watch.contains(&openosaka_sim::registry::ENTRIES[index].action));
            current = started;
            if moved <= super::transition::RELOCATION_MIN && !watched {
                continue;
            }
            let bits = |scalars: &[f32; 9]| scalars.map(f32::to_bits);
            let differing = world
                .transition
                .samples()
                .iter()
                .zip(world.sim.actor().pose.osaka())
                .filter(|(sample, transform)| bits(&sample.scalars) != bits(transform.scalars()))
                .count();
            let differing = differing + usize::from(bits(&world.transition.presented_instance()) != bits(&now));
            found.push((update, moved, differing));
        }
        Ok(found)
    })
    .unwrap()
}

#[cfg(feature = "modern-visuals")]
fn command(name: &'static str, params: &[&str]) -> openosaka_sim::action::Command {
    openosaka_sim::action::Command { name, params: params.iter().map(|p| (*p).to_string()).collect() }
}

/// A real teleport, Osaka leaving through the door or coming back in, is a cut for every bone, prop and the instance:
/// nothing is glided or lagged across it, so at that update the presented pose is the authoritative one.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_door_exit_and_entry_are_cut_for_every_bone() {
    let found = relocation_updates(
        vec![
            command("stand", &["300t"]),
            command("doorOut00", &[]),
            command("roomOut", &["out"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ],
        &[],
        900,
    );
    assert!(!found.is_empty(), "the door sequence must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert_eq!(*differing, 0, "update {update}: instance moved {moved}, {differing} presented bones differ");
    }
}

/// The teleporter item: the clips that take her away and bring her back are cut the same way.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_teleporter_use_is_cut_for_every_bone() {
    let found = relocation_updates(
        vec![
            command("stand", &["300t"]),
            command("teleporter00", &[]),
            command("teleporter02", &[]),
            command("wait", &["300t"]),
            command("doorIn00", &[]),
            command("stand", &["300t"]),
        ],
        // `doorIn00` after the wait puts koshi 2993 units away with the instance in place: no instance leap.
        &["doorIn00"],
        1500,
    );
    assert!(!found.is_empty(), "the teleporter must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert_eq!(*differing, 0, "update {update}: instance moved {moved}, {differing} presented bones differ");
    }
}

/// Going into the bed relocates the body too, but it is no teleport: the presentation keeps blending it as before the cut
/// existed (`317286c`; its bed digests are matched by the `secondary_physics` gate), so
/// at the update of the relocation the presented pose is not the authoritative one.
#[cfg(feature = "modern-visuals")]
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and local fixtures (OPENOSAKA_RUNTIME)"]
fn a_bed_entry_is_not_cut() {
    let found = relocation_updates(
        vec![command("stand", &["600t"]), command("sleepIn", &["4000t"]), command("sleep", &["12000t"])],
        &[],
        400,
    );
    assert!(!found.is_empty(), "the bed entry must relocate the body, else the test proves nothing");
    for (update, moved, differing) in &found {
        assert!(*differing > 0, "update {update}: instance moved {moved} into the bed and the presentation was cut");
    }
}
