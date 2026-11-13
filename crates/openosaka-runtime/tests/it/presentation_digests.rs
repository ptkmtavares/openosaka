//! Digests of the presented frames of a natural run and of their blends, so a change that must keep the presentation
//! bit for bit (an optimization of the scene preparation, the transition smoothing or the blend) can prove it: record the
//! digests at the commit before, compare them after. The files live next to the physics digests
//! (`$OPENOSAKA_PHYSICS_DIGESTS/<variant>-<label>.txt`, one `u64` in hex per tick per line; the variants are `frames` (every
//! modern option on), `frames-original` (every option off) and `frames-smoothed-original` (smoothed transitions, the original
//! dress and hair)). A change of the modern motion re-records them under a new label; a change that must leave the original
//! dress alone proves it with `frames-original` against the old label.
use openosaka_config::VisualOptions;
use openosaka_content::ContentStore;
use openosaka_runtime::session::{Session, SessionConfig, SessionError};
use openosaka_scene::scene::{BlendPlan, PreparedScene};

use crate::common::base_content;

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
/// into one reused scene (as the window does) and into fresh copies, which must agree.
fn digests(visual: VisualOptions) -> Vec<u64> {
    let content = ContentStore::open(base_content()).expect("open the base content");
    let mut config = SessionConfig::new(SEED);
    config.visual = visual;
    Session::with(&content, &config, |session: &mut Session<'_>| -> Result<Vec<u64>, SessionError> {
        let mut words = Vec::new();
        let mut reused: Option<PreparedScene<'_, '_>> = None;
        for tick in 0..TICKS {
            session.step(1)?;
            let frame = session.frame()?;
            let mut hash = Fnv(scene_digest(&frame.scene));
            if let Some(previous) = frame.previous.as_ref()
                && let Some(plan) = BlendPlan::new(&previous.scene, &frame.scene)
            {
                let mixed = reused.get_or_insert_with(|| frame.scene.clone());
                for t in BLEND_TS {
                    plan.apply(&previous.scene, &frame.scene, t, mixed);
                    let mut fresh = frame.scene.clone();
                    plan.apply(&previous.scene, &frame.scene, t, &mut fresh);
                    assert_eq!(
                        scene_digest(mixed),
                        scene_digest(&fresh),
                        "tick {tick}: blend at {t} into a reused scene"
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

/// The files of the digested runs, by variant: everything modern (the default options), the original presentation (every option
/// off: the original dress and hair, nothing smoothed) and smoothed transitions over the original dress and hair
/// (`secondary_physics` off).
const MODERN: &str = "frames";
const ORIGINAL: &str = "frames-original";
const SMOOTHED_ORIGINAL: &str = "frames-smoothed-original";

fn smoothed_original() -> VisualOptions {
    VisualOptions { secondary_physics: false, ..VisualOptions::default() }
}

fn variants() -> [(&'static str, VisualOptions); 3] {
    [
        (MODERN, VisualOptions::default()),
        (ORIGINAL, VisualOptions::original()),
        (SMOOTHED_ORIGINAL, smoothed_original()),
    ]
}

fn digest_file(variable: &str, name: &str) -> std::path::PathBuf {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    std::path::Path::new(&var("OPENOSAKA_PHYSICS_DIGESTS")).join(format!("{name}-{}.txt", var(variable)))
}

/// Records the digests of this build as `$OPENOSAKA_PHYSICS_DIGESTS/<variant>-$OPENOSAKA_PHYSICS_DIGESTS_COMMIT.txt`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and a digest directory (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_COMMIT)"]
fn record_presentation_digests() {
    for (name, visual) in variants() {
        let path = digest_file("OPENOSAKA_PHYSICS_DIGESTS_COMMIT", name);
        let text: String = digests(visual).iter().map(|word| format!("{word:016x}\n")).collect();
        std::fs::create_dir_all(path.parent().expect("a file has a directory")).expect("create the digest directory");
        std::fs::write(&path, text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    }
}

/// The presented frames and their blends of `visual` equal the file `name` recorded at `$OPENOSAKA_PHYSICS_DIGESTS_BASE`.
fn matches_recorded(name: &str, visual: VisualOptions) {
    let path = digest_file("OPENOSAKA_PHYSICS_DIGESTS_BASE", name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let recorded: Vec<u64> = text
        .lines()
        .map(|line| u64::from_str_radix(line, 16).unwrap_or_else(|error| panic!("{}: {line}: {error}", path.display())))
        .collect();
    let now = digests(visual);
    assert_eq!(recorded.len(), now.len(), "{name}: the recorded run has another length");
    let first = recorded.iter().zip(&now).position(|(then, now)| then != now);
    assert!(first.is_none(), "{name}: the presentation first differs from {} at update {first:?}", path.display());
}

/// The modern presentation (the defaults) of this build equals the file recorded at `$OPENOSAKA_PHYSICS_DIGESTS_BASE`.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and recorded digests (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_BASE)"]
fn the_presentation_matches_the_recorded_digests() {
    matches_recorded(MODERN, VisualOptions::default());
}

/// The original presentation (every option off: the original dress and hair) is bit for bit what was recorded.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and recorded digests (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_BASE)"]
fn the_original_presentation_matches_the_recorded_digests() {
    matches_recorded(ORIGINAL, VisualOptions::original());
}

/// Smoothed transitions over the original dress and hair equal what was recorded.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT) and recorded digests (OPENOSAKA_PHYSICS_DIGESTS, OPENOSAKA_PHYSICS_DIGESTS_BASE)"]
fn the_smoothed_original_presentation_matches_the_recorded_digests() {
    matches_recorded(SMOOTHED_ORIGINAL, smoothed_original());
}

/// A blend into a reused scene equals the blend into a fresh copy, at every tick of a run.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_reused_blend_scene_equals_a_fresh_one() {
    // `digests` asserts it at every blend.
    for (_, visual) in variants() {
        assert_eq!(digests(visual).len(), TICKS as usize);
    }
}
