//! What the window draws, through the `Session`: a blend into a scene the presenter reuses equals a blend into a fresh
//! copy, and the frames of a seed (with their blends) repeat exactly within one build. Both compare runs of this build
//! with each other; nothing is recorded or compared with another build (`openosaka debug replay` does that). One run
//! per presentation checks both: it asserts the blends while it hashes, and its twin run is the repeat.
use openosaka_config::VisualOptions;
use openosaka_runtime::journal::PointerInput;
use openosaka_runtime::session::{Command, Session, SessionConfig, SessionError, Setting};
use openosaka_scene::animation::BlendPlan;
use openosaka_scene::scene::{BlendQueueId, PreparedScene};

use crate::support::content;

/// Seed of the run.
const SEED: u32 = 1;
/// Updates of the run: a stretch of the seed's own play, then the shop and its overlay.
const TICKS: u32 = 2500;
/// The update that offers an item, so the overlay draws are part of the run.
const OFFER_TICK: u32 = 1200;
/// The `t` of the blends of each pair of consecutive frames, taken in this order into one reused scene.
const BLEND_TS: [f32; 3] = [0.25, 0.5, 0.75];

/// FNV-1a over 32-bit words.
struct Fnv(u64);

impl Fnv {
    fn word(&mut self, word: u32) {
        for byte in word.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn floats(&mut self, values: impl IntoIterator<Item = f32>) {
        for value in values {
            self.word(value.to_bits());
        }
    }
}

/// Everything a presenter draws from `scene`, except its revision and producer.
fn scene_digest(scene: &PreparedScene<'_, '_>) -> u64 {
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    hash.floats(scene.camera.view.iter().chain(&scene.camera.projection).copied());
    hash.floats(scene.projection_rows.iter().chain(&scene.pv_rows).flatten().copied());
    hash.floats(scene.clear_rgba.iter().chain(&scene.ambient).copied().chain([scene.clear_depth]));
    for light in &scene.lights {
        hash.floats(light.rgba.iter().chain(&light.world_position).chain(&light.view_position).copied());
    }
    hash.floats(scene.palette_rows.iter().flatten().flatten().copied());
    for draw in &scene.draws {
        hash.word(draw.queue_sequence as u32);
        hash.word(draw.texture_frame_id as u32);
        hash.word(draw.light_index as u32);
        hash.word(draw.index_count);
        hash.word(draw.palette_rows.start as u32);
        hash.word(draw.palette_rows.end as u32);
        hash.floats(draw.matrix_rows.iter().flatten().chain(&draw.world).chain(&draw.material_rgba).copied());
        hash.floats(
            draw.object_light_position.iter().chain(&draw.ambient).chain(draw.uv_rows.iter().flatten()).copied(),
        );
        hash.floats(draw.balloon_tip.into_iter().flatten());
    }
    for cloth in &scene.cloths {
        for word in cloth.output_vertices().as_chunks::<4>().0 {
            hash.word(u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
        }
    }
    if let Some(overlay) = &scene.overlay {
        hash.floats(overlay.pv_rows.iter().chain(&overlay.projection_rows).flatten().copied());
    }
    hash.0
}

/// One word per tick: the digest of the frame and of its blends with the frame before (when they blend), the blends
/// into one reused scene by one refitted plan (as the window does) and into fresh copies by a fresh plan, which must
/// agree.
fn frame_words(visual: VisualOptions) -> Vec<u64> {
    let mut config = SessionConfig::new(SEED);
    config.visual = visual;
    Session::with(content(), &config, |session: &mut Session<'_>| -> Result<Vec<u64>, SessionError> {
        let mut words = Vec::new();
        let mut reused: Option<PreparedScene<'_, '_>> = None;
        let mut plan = BlendPlan::default();
        let mut overlay_drawn = false;
        for tick in 0..TICKS {
            if tick == OFFER_TICK {
                session.command(Command::ForceOffer("greenCap".into())).expect("the offer opens");
            }
            session.step(1)?;
            let frame = session.frame()?;
            overlay_drawn |= frame.scene.overlay.is_some();
            let mut hash = Fnv(scene_digest(&frame.scene));
            if let Some(previous) = frame.previous.as_ref()
                && plan.fit(&previous.scene, &frame.scene)
            {
                let mut fresh_plan = BlendPlan::default();
                assert!(fresh_plan.fit(&previous.scene, &frame.scene), "tick {tick}: a fresh plan refuses the pair");
                let mixed = reused.get_or_insert_with(|| frame.scene.clone());
                for t in BLEND_TS {
                    plan.apply(&previous.scene, &frame.scene, t, mixed);
                    let mut fresh = frame.scene.clone();
                    fresh_plan.apply(&previous.scene, &frame.scene, t, &mut fresh);
                    assert_eq!(
                        scene_digest(mixed),
                        scene_digest(&fresh),
                        "tick {tick}: blend at {t} into a reused scene by a refitted plan"
                    );
                    hash.word(scene_digest(mixed) as u32);
                    hash.word((scene_digest(mixed) >> 32) as u32);
                }
            }
            words.push(hash.0);
        }
        assert!(overlay_drawn, "the offer draws an overlay");
        Ok(words)
    })
    .expect("the session runs")
}

/// The frames of two runs of one presentation, run side by side. The three presentations a player can pick are the
/// modern defaults, everything original, and smoothed transitions over the original dress and hair.
fn twin_runs(visual: VisualOptions) -> (Vec<u64>, Vec<u64>) {
    std::thread::scope(|scope| {
        let second = scope.spawn(|| frame_words(visual));
        (frame_words(visual), second.join().expect("the twin run does not panic"))
    })
}

/// A blend into a reused scene equals the blend into a fresh copy at every tick of a run (`frame_words` asserts it), and
/// the same seed and options present the same frames and blends in two runs of this build.
fn presents_the_same_frames_twice(visual: VisualOptions) {
    let (first, second) = twin_runs(visual);
    assert_eq!(first.len(), TICKS as usize);
    let tick = first.iter().zip(&second).position(|(a, b)| a != b);
    assert!(tick.is_none(), "the frames first differ at update {tick:?}");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_frames_repeat_and_blend_the_same_with_the_default_options() {
    presents_the_same_frames_twice(VisualOptions::default());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_frames_repeat_and_blend_the_same_with_the_original_options() {
    presents_the_same_frames_twice(VisualOptions::original());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_frames_repeat_and_blend_the_same_over_the_original_dress_and_hair() {
    presents_the_same_frames_twice(VisualOptions { secondary_physics: false, ..VisualOptions::default() });
}

/// The projection each update draws around a wheel notch, with the smooth camera started as `at_start` and then set to
/// `live` by the option the settings file and the menu change.
fn projections_of_a_zoom(at_start: bool, live: bool) -> Vec<[f32; 16]> {
    let mut config = SessionConfig::new(SEED);
    config.visual = VisualOptions { smooth_camera: at_start, ..VisualOptions::original() };
    Session::with(content(), &config, |session: &mut Session<'_>| -> Result<Vec<[f32; 16]>, SessionError> {
        session.step(10)?;
        session.command(Command::SetOption(Setting::SmoothCamera(live))).expect("the option");
        assert_eq!(session.state().options.smooth_camera, live);
        let zoom = PointerInput { flag: true, wheel: 120, ..PointerInput::default() };
        session.command(Command::Pointer(zoom)).expect("the zoom");
        let mut projections = Vec::new();
        for _ in 0..60 {
            session.step(1)?;
            projections.push(session.frame()?.scene.camera.projection);
        }
        Ok(projections)
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_smooth_camera_glides_in_the_frames_and_switches_live() {
    let plain = projections_of_a_zoom(false, false);
    assert!(plain.iter().all(|projection| *projection == plain[0]), "the original zooms in one update");
    let smooth = projections_of_a_zoom(true, true);
    assert_ne!(smooth[0], plain[0]);
    assert_ne!(smooth[1], smooth[0]);
    assert_eq!(smooth.last(), plain.last());
    assert_eq!(projections_of_a_zoom(false, true), smooth, "turned on while it runs");
    assert_eq!(projections_of_a_zoom(true, false), plain, "turned off while it runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn reordered_smoke_and_shop_wheels_blend_from_their_own_positions() {
    let store = openosaka_content::ContentStore::open(&openosaka_testkit::content()).expect("open imported content");
    for (command, smoke) in [(Command::TriggerEnding, true), (Command::ForceOffer("greenCap".into()), false)] {
        Session::with(&store, &SessionConfig::new(SEED), |session| -> Result<(), SessionError> {
            session.command(command).expect("the overlay opens");
            for _ in 0..100 {
                session.step(1)?;
                let frame = session.frame()?;
                let draws = &frame.scene.draws;
                let matching: Vec<_> = draws
                    .iter()
                    .enumerate()
                    .filter(|(_, draw)| {
                        matches!(
                            (smoke, draw.blend_queue_id),
                            (true, Some(BlendQueueId::Smoke(_))) | (false, Some(BlendQueueId::ShopWheel(_)))
                        )
                    })
                    .map(|(index, _)| index)
                    .collect();
                let Some(&first) = matching.first() else { continue };
                let Some(&second) = matching.iter().find(|&&index| {
                    draws[index].blend_queue_id != draws[first].blend_queue_id
                        && draws[index].mesh_index == draws[first].mesh_index
                        && draws[index].submesh_index == draws[first].submesh_index
                }) else {
                    continue;
                };
                let mut from = frame.scene.clone();
                let draws = from.draws.make_mut();
                draws[first].world[12] = 0.0;
                draws[second].world[12] = 100.0;
                let mut to = from.clone();
                let draws = to.draws.make_mut();
                draws[first].world[12] = 20.0;
                draws[second].world[12] = 120.0;
                draws.swap(first, second);
                let mut plan = BlendPlan::default();
                assert!(plan.fit(&from, &to));
                let mut shown = to.clone();
                plan.apply(&from, &to, 0.5, &mut shown);
                assert_eq!(shown.draws[first].world[12], 110.0);
                assert_eq!(shown.draws[second].world[12], 10.0);
                return Ok(());
            }
            panic!("overlay did not present two instances");
        })
        .expect("the session runs");
    }
}
