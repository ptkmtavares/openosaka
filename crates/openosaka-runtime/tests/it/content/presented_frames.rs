//! What the window draws, through the `Session`: a blend into a scene the presenter reuses equals a blend into a fresh
//! copy, and the frames of a seed (with their blends) repeat exactly within one build. Both compare runs of this build
//! with each other; nothing is recorded or compared with another build (`openosaka debug replay` does that).
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use openosaka_runtime::session::{Command, Session, SessionConfig, SessionError};
use openosaka_scene::animation::BlendPlan;
use openosaka_scene::scene::{BlendQueueId, PreparedScene};

use crate::support::base_content;

/// Seed of the run: its shop opens at about update 6600, so the overlay draws are part of it.
const SEED: u32 = 1;
/// Updates of the run.
const TICKS: u32 = 7000;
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
    for cloth in scene.cloths.iter().chain(&scene.cloth) {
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
    let content = ContentStore::open(base_content()).expect("open the base content");
    let mut config = SessionConfig::new(SEED);
    config.visual = visual;
    Session::with(&content, &config, |session: &mut Session<'_>| -> Result<Vec<u64>, SessionError> {
        let mut words = Vec::new();
        let mut reused: Option<PreparedScene<'_, '_>> = None;
        let mut plan = BlendPlan::default();
        for tick in 0..TICKS {
            session.step(1)?;
            let frame = session.frame()?;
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
        Ok(words)
    })
    .expect("the session runs")
}

/// The presentation options a player can pick: everything modern (the defaults), everything original, and smoothed
/// transitions over the original dress and hair.
fn variants() -> [VisualOptions; 3] {
    [
        VisualOptions::default(),
        VisualOptions::original(),
        VisualOptions { secondary_physics: false, ..VisualOptions::default() },
    ]
}

/// A blend into a reused scene equals the blend into a fresh copy, at every tick of a run, for every presentation.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_reused_blend_scene_equals_a_fresh_one() {
    // `frame_words` asserts it at every blend.
    for visual in variants() {
        assert_eq!(frame_words(visual).len(), TICKS as usize);
    }
}

/// The same seed and options present the same frames and blends in two runs of this build, for every presentation.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_presented_frames_of_a_seed_repeat_exactly() {
    for visual in variants() {
        let (first, second) = (frame_words(visual), frame_words(visual));
        let tick = first.iter().zip(&second).position(|(a, b)| a != b);
        assert!(tick.is_none(), "the frames first differ at update {tick:?}");
    }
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
