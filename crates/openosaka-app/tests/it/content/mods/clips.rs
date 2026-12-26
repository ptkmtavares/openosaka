//! Clip files a mod ships as `anims/<Clip>.json`: hands reach, feet stay, and the built clip plays with its mouth.
use super::{Env, Example, mod_toml, write_files};
use crate::support::sim::catalog;
use openosaka_content::{ContentStore, OSAKA_ROOT_SCALE};
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Session, SessionConfig, SessionError, Timing};
use openosaka_scene::animation::{CachedClip, PoseState};
use openosaka_scene::scene::SceneAssets;
use serde_json::{Value, json};

const IDENTITY: [f32; 9] = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
const PLACES: &str = "[tree]\nposition = [40, 0, 90]\nheading = 90\n";

/// Where her nodes `names` are at each of `frames` of the built clip `group`, by the scene's own forward kinematics.
fn places_of<const N: usize>(
    store: &ContentStore,
    group: &str,
    names: [&str; N],
    frames: &[u32],
) -> Vec<[[f32; 3]; N]> {
    let assets = SceneAssets::resolve(store, catalog(), catalog().autonomous_models()).expect("scene assets");
    let osaka = assets.assets.iter().position(|asset| asset.name == "OSAKA").expect("OSAKA asset");
    let mut pose = PoseState::from_scene_assets(&assets, IDENTITY, OSAKA_ROOT_SCALE).expect("actor pose");
    let clip = store.load_anim(group).expect("the built clip");
    let cached = CachedClip::new_supported(&clip, &pose, osaka).expect("a clip of hers");
    frames
        .iter()
        .map(|&frame| {
            cached.apply_supported_group(&mut pose, group, frame as f32).expect("the pose");
            names.map(|name| {
                let node = pose.find_node(osaka, name).expect(name);
                let world = pose.fresh_actor_fk(node).expect("a world transform");
                [world[12], world[13], world[14]]
            })
        })
        .collect()
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}

/// A mod `id` with `places.toml`, the clip files and `more` files.
fn mod_of(id: &'static str, clips: &[(&str, Value)], more: Vec<(String, Vec<u8>)>) -> Example {
    let mut files = vec![("places.toml".to_owned(), PLACES.as_bytes().to_vec())];
    files.extend(clips.iter().map(|(name, clip)| (format!("anims/{name}.json"), clip.to_string().into_bytes())));
    files.extend(more);
    Example { id, files }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn hands_reach_their_targets_at_the_keyed_frames() {
    let env = Env::new("clip-hands");
    // From the middle of the room to the tree, one hand held before her and the other on a spot of the tree.
    let before_her = json!({ "her": [-28, 105, 26], "palm": [0, 0, 1] });
    let on_tree = json!({ "place": "tree", "offset": [24, 92, -18] });
    let clip = json!({ "period": 150, "base": "osakaStand01@0",
        "root": [[0, { "x": -60, "z": 60 }], [60, "tree", "smooth"]],
        "body": [[0, "stand"]],
        "hands": {
            "right": [[20, null], [40, before_her, "smooth"], [100, before_her], [130, null, "smooth"]],
            "left": [[60, null], [90, on_tree, "smooth"], [120, on_tree], [150, null]] } });
    env.install(&mod_of("reach", &[("reachTree", clip.clone())], Vec::new()));

    let hands = places_of(&env.store(), "reachTree", ["teR", "teL"], &[0, 40, 70, 90, 120]);
    // Heading 0 and 90 by hand: her `x` is room `x`, then room `-z`; her `z` is room `z`, then room `x`.
    let walked = 40.0_f32 / 60.0;
    let share = walked * walked * (3.0 - 2.0 * walked);
    let (x, z, heading) = (-60.0 + 100.0 * share, 60.0 + 30.0 * share, (90.0 * share).to_radians());
    let (sin, cos): (f32, f32) = heading.sin_cos();
    let at_40 = [x - 28.0 * cos + 26.0 * sin, 105.0, z + 28.0 * sin + 26.0 * cos];
    let at_tree = [40.0 + 26.0, 105.0, 90.0 + 28.0];
    for (case, got, want) in [
        ("right, on her way", hands[1][0], at_40),
        ("right, at the tree", hands[2][0], at_tree),
        ("left, on the tree", hands[3][1], [64.0, 92.0, 72.0]),
        ("left, held", hands[4][1], [64.0, 92.0, 72.0]),
    ] {
        assert!(distance(got, want) < 0.5, "{case}: the wrist is at {got:?}, not {want:?}");
    }
    assert!(distance(hands[0][1], hands[3][1]) > 10.0, "the left hand moved there");

    // `mod clip compile` of the same file, in a project with the same places, writes the same bytes as the build.
    let project = env.src("again");
    write_files(&project, &[("mod.toml", mod_toml("again").as_bytes()), ("places.toml", PLACES.as_bytes())]);
    write_files(&project, &[("reach.clip.json", clip.to_string().as_bytes())]);
    let out = project.join("anims/reachTree.glb");
    let compiled = modpack::compile_clip(&env.content(), &env.mods(), &project.join("reach.clip.json"), &out)
        .expect("the clip compiles");
    assert!(compiled.warnings.is_empty(), "{:?}", compiled.warnings);
    let built = env.mods().join(".built/reach/anims/reachTree.glb");
    assert_eq!(std::fs::read(out).expect("compiled"), std::fs::read(built).expect("built"));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn planted_feet_stay_while_the_hips_lower() {
    let env = Env::new("clip-feet");
    let clip = json!({ "period": 90, "base": "osakaStand01@0", "feet": "planted",
        "poses": { "crouch": { "koshi": { "ty": 3.6, "tz": -0.2 }, "spine1": { "rx": 30 } } },
        "body": [[0, "stand"], [45, "crouch", "smooth"], [90, "stand", "smooth"]] });
    env.install(&mod_of("crouch", &[("crouchDown", clip)], Vec::new()));

    let frames: Vec<u32> = (0..=90).collect();
    let places = places_of(&env.store(), "crouchDown", ["koshi", "ashiL1", "ashiR1"], &frames);
    assert!(places[0][0][1] - places[45][0][1] > 10.0, "the hips lower");
    for (frame, [_, left, right]) in places.iter().enumerate() {
        assert!(distance(*left, places[0][1]) < 0.3, "left ankle at frame {frame}: {left:?}");
        assert!(distance(*right, places[0][2]) < 0.3, "right ankle at frame {frame}: {right:?}");
    }
}

/// Half a second of a 200 Hz tone as a WAV.
fn tone() -> Vec<u8> {
    let rate = 48_000u32;
    let samples = (0..rate / 2).map(|i| if i / 120 % 2 == 0 { 8000i16 } else { -8000 });
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    for half in [1u16, 1] {
        wav.extend(half.to_le_bytes());
    }
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    for half in [2u16, 16] {
        wav.extend(half.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_mod_with_a_clip_file_builds_and_plays_with_its_mouth() {
    let env = Env::new("clip-play");
    let clip = json!({ "period": 90, "base": "osakaStand01@0",
        "mouth": [{ "sound": "hello", "frame": 30, "closed": 5, "half": 10, "open": 1 }] });
    let rules = br#"data:extend {
  { type = "action", name = "hello:say", kind = "clip", group = "helloSay", zero_root = false },
}
"#;
    let files = vec![("sounds/hello.wav".to_owned(), tone()), ("rules/hello.luau".to_owned(), rules.to_vec())];
    env.install(&mod_of("hello", &[("helloSay", clip)], files));

    Session::with(&env.store(), &SessionConfig::new(1), |session| -> Result<_, SessionError> {
        let say = Command::ForceAction { action: "hello:say".into(), params: Vec::new(), timing: Timing::Now };
        session.command(say).expect("the action is queued");
        let mut faces = Vec::new();
        for _ in 0..80 {
            session.step(1)?;
            let state = session.state();
            assert_eq!(state.action.as_deref(), Some("hello:say"));
            faces.push(state.face.map(|face| face.slot));
        }
        assert_eq!(faces[10], Some(5), "her mouth is closed before the sound");
        assert_eq!(faces[45], Some(1), "and open while it is heard");
        assert_eq!(faces[75], Some(5), "and closed after it");
        Ok(())
    })
    .expect("the clip plays");
}
