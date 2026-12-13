use crate::support::anim::parse_glb;
use openosaka_import::original::hga::parse_hga;
use openosaka_import::{ImportError, group_to_glb};

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn record(tag: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend_from_slice(&(payload.len() as u32 + 8).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn synthetic(
    curves: &[(&str, &[[f32; 3]])],
    controls: &[(&str, &str, &str, u32)],
    groups: &[(&str, &[&str])],
) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, segments) in curves {
        let mut p = Vec::new();
        string(&mut p, name);
        p.extend_from_slice(&0u32.to_le_bytes());
        p.extend_from_slice(&(segments.len() as u32).to_le_bytes());
        for s in *segments {
            for v in s {
                p.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend(record(8, &p));
    }
    for (name, curve, target, component) in controls {
        let mut p = Vec::new();
        string(&mut p, name);
        string(&mut p, curve);
        string(&mut p, target);
        p.extend_from_slice(&4u32.to_le_bytes());
        p.extend_from_slice(&component.to_le_bytes());
        out.extend(record(7, &p));
    }
    for (name, members) in groups {
        let mut p = Vec::new();
        string(&mut p, name);
        p.extend_from_slice(&(members.len() as u32).to_le_bytes());
        for m in *members {
            string(&mut p, m);
        }
        out.extend(record(9, &p));
    }
    out
}

#[cfg(feature = "mods")]
fn clip_with_periods(group: &str, first: f32, second: f32) -> Vec<u8> {
    let curves = [("cx", &[[2.0, 0.0, 0.0]][..]), ("cy", &[[2.0, 0.0, 0.0]][..])];
    let controls = [("x", "cx", "markerRoot", 0), ("y", "cy", "markerRoot", 1)];
    let bytes = synthetic(&curves, &controls, &[(group, &["x", "y"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let mut bytes = group_to_glb(&hga, group, &rest).unwrap();
    let glb = parse_glb(&bytes);
    let json_len = usize::try_from(u32::from_le_bytes(bytes[12..16].try_into().unwrap())).unwrap();
    let bin_start = 20 + json_len + 8;
    let tracks = glb.tracks();
    assert_eq!(tracks.len(), 2);
    let offsets: [usize; 2] = std::array::from_fn(|index| {
        let accessor = usize::try_from(tracks[index]["segments"].as_u64().unwrap()).unwrap();
        let view = usize::try_from(glb.json["accessors"][accessor]["bufferView"].as_u64().unwrap()).unwrap();
        usize::try_from(
            glb.json["bufferViews"][view]["byteOffset"].as_u64().unwrap_or(0)
                + glb.json["accessors"][accessor]["byteOffset"].as_u64().unwrap_or(0),
        )
        .unwrap()
    });
    assert_ne!(offsets[0], offsets[1]);
    for (offset, duration) in offsets.into_iter().zip([first, second]) {
        bytes[bin_start + offset..bin_start + offset + 4].copy_from_slice(&duration.to_le_bytes());
    }
    bytes
}

#[cfg(feature = "mods")]
#[test]
fn mod_build_rejects_unequal_periods_only_for_runtime_constrained_groups() {
    let scratch = crate::support::modpack::Scratch::synthetic("animation-period");
    for (index, group) in
        ["osakaWalk04", "OSAKAWALK04", "osakaKotatsu10", "tsu_hanTV", "tsu_hanTVEnding", "TVAnimateTexture", "endRoll"]
            .into_iter()
            .enumerate()
    {
        let clip = clip_with_periods(group, 1.0, 2.0);
        let path = format!("anims/{group}.glb");
        let message = scratch.refused(&format!("bad-{index}"), &[(path.as_str(), clip.as_slice())]);
        assert!(message.contains(group) && message.contains("inconsistent frame periods"), "{message}");
    }

    let valid = clip_with_periods("osakaWalk04", 2.0, 2.0);
    scratch.build_mod("valid", &[("anims/osakaWalk04.glb", &valid)]).unwrap();
    let short = clip_with_periods("osakaWalk04", 0.5, 0.5);
    scratch.build_mod("short", &[("anims/osakaWalk04.glb", &short)]).unwrap();
    let source =
        synthetic(&[("single", &[[2.0, 0.0, 0.0]])], &[("x", "single", "markerRoot", 0)], &[("osakaStand01", &["x"])]);
    let hga = parse_hga(&source).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let single = group_to_glb(&hga, "osakaStand01", &rest).unwrap();
    scratch.build_mod("single", &[("anims/osakaStand01.glb", &single)]).unwrap();
    let custom = clip_with_periods("customClip", 1.0, 2.0);
    scratch.build_mod("custom", &[("anims/customClip.glb", &custom)]).unwrap();
    let store = scratch.store();
    assert!(store.load_anim("osakaWalk04").unwrap().controller_period().is_none());
    assert_eq!(store.load_anim("osakaStand01").unwrap().controller_period(), Some(2.0));
    assert!(store.load_anim("customClip").unwrap().controller_period().is_none());
}

#[cfg(feature = "mods")]
#[test]
fn api4_actions_check_native_periods_before_installing() {
    let scratch = crate::support::modpack::Scratch::synthetic("registered-action-period");
    let manifest = b"api = 4\nid = \"dance\"\nname = \"Dance\"\nversion = \"1\"\n";
    let rules = br#"data:extend {
        { type = "action", name = "dance:clip", kind = "clip", group = "dance--clip", zero_root = false },
    }"#;
    let bad_clip = clip_with_periods("dance--clip", 1.0, 2.0);
    let message = scratch.refused(
        "dance",
        &[("mod.toml", manifest), ("rules/actions.luau", rules), ("anims/dance--clip.glb", &bad_clip)],
    );
    assert!(message.contains("dance:clip") && message.contains("period"), "{message}");
    let wrong_case = br#"data:extend {
        { type = "action", name = "dance:clip", kind = "clip", group = "Dance--Clip", zero_root = false },
    }"#;
    let clip = clip_with_periods("dance--clip", 2.0, 2.0);
    let message = scratch.refused(
        "dance",
        &[("mod.toml", manifest), ("rules/actions.luau", wrong_case), ("anims/dance--clip.glb", &clip)],
    );
    assert!(message.contains("exactly"), "{message}");
    scratch
        .build_mod("dance", &[("mod.toml", manifest), ("rules/actions.luau", rules), ("anims/dance--clip.glb", &clip)])
        .expect("a compatible clip registers without replacing a base asset");
}

#[cfg(feature = "mods")]
#[test]
fn inconsistent_game_clip_rebuild_preserves_the_previous_layer() {
    let scratch = crate::support::modpack::Scratch::synthetic("animation-rebuild");
    let valid = clip_with_periods("osakaWalk04", 2.0, 2.0);
    scratch.build_mod("walk", &[("anims/osakaWalk04.glb", &valid)]).unwrap();
    let built = scratch.mods().join(".built/walk/anims/osakaWalk04.glb");
    let previous = std::fs::read(&built).unwrap();
    let source = scratch.mods().join("walk/anims/osakaWalk04.glb");
    std::fs::write(&source, clip_with_periods("osakaWalk04", 1.0, 2.0)).unwrap();

    let error = openosaka_import::modpack::build(&scratch.content(), &scratch.mods(), Some("walk")).unwrap_err();
    assert!(error.to_string().contains("inconsistent frame periods"), "{error}");
    assert_eq!(std::fs::read(built).unwrap(), previous);
    std::fs::write(source, valid).unwrap();
    let store = scratch.store();
    assert_eq!(store.origin("anims/osakaWalk04"), Some(openosaka_content::Origin::Mod("walk")));
    assert_eq!(store.load_anim("osakaWalk04").unwrap().controller_period(), Some(2.0));
}

#[cfg(feature = "mods")]
#[test]
fn mod_build_keeps_unequal_periods_in_decoration_clips() {
    let scratch = crate::support::modpack::Scratch::synthetic("decor-period");
    let source = scratch.src("decor");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    openosaka_import::modpack::init_decor("decor", &source).unwrap();
    let group = "openosaka-mod/decor/decor/marker/bob";
    let clip = clip_with_periods(group, 1.0, 2.0);
    std::fs::write(source.join(format!("anims/{group}.glb")), clip).unwrap();
    scratch.add(&source).unwrap();
    let loaded = scratch.store().load_anim(group).unwrap();
    assert!(loaded.controller_period().is_none());
}

#[test]
fn discontinuous_curve_gets_split_key() {
    // x: 0 -> 1 over [0,1], then jumps to 5 and rises to 6 over [1,2].
    let bytes = synthetic(&[("cx", &[[1.0, 1.0, 0.0], [1.0, 1.0, 5.0]])], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let glb = parse_glb(&group_to_glb(&hga, "g", &rest).unwrap());
    let channels = glb.animation()["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0]["target"]["path"], "translation");
    let sampler = &glb.animation()["samplers"][0];
    let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
    let (values, width) = glb.floats(sampler["output"].as_u64().unwrap() as usize);
    let one_frame = 1.0_f32 / 60.0;
    assert_eq!(times, [0.0, one_frame, one_frame.next_up(), 2.0 / 60.0]);
    let x: Vec<f32> = values.chunks(width).map(|v| v[0]).collect();
    assert_eq!(x, [0.0, 1.0, 5.0, 6.0]);
    assert!(values.chunks(width).all(|v| v[1] == 2.0 && v[2] == 3.0));
    assert_eq!(glb.json["extensions"]["OPENOSAKA_scalar_tracks"]["period"], 2.0);
}

#[test]
fn discontinuous_rotation_exports_a_split_preview() {
    let bytes = synthetic(&[("rx", &[[1.0, 0.0, 0.0], [1.0, 0.0, 1.0]])], &[("c", "rx", "N", 3)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let glb = parse_glb(&group_to_glb(&hga, "g", &rest).unwrap());
    let sampler = &glb.animation()["samplers"][0];
    let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
    let (values, width) = glb.floats(sampler["output"].as_u64().unwrap() as usize);
    assert_eq!(width, 4);
    assert_eq!(times.len(), 4);
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
    assert_ne!(&values[4..8], &values[8..12]);
}

#[test]
fn animation_decoder_rejects_a_different_requested_group() {
    let bytes = synthetic(&[("cx", &[[1.0, 0.0, 0.0]])], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let glb = group_to_glb(&hga, "g", &rest).unwrap();
    assert!(matches!(
        openosaka_content::anim::decode_glb_anim("other", &glb),
        Err(openosaka_content::ContentError::Contract(message))
            if message.contains("\"g\"") && message.contains("\"other\"")
    ));
}

#[test]
fn preview_split_keys_remain_distinct_after_reimport() {
    let bytes =
        synthetic(&[("cx", &[[9014.275, 0.0, 0.0], [1.0, 0.0, 1.0]])], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let input = group_to_glb(&hga, "g", &rest).unwrap();
    let glb = parse_glb(&input);
    let sampler = &glb.animation()["samplers"][0];
    let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
    assert_eq!(times.len(), 4);
    assert!(times.windows(2).all(|pair| pair[0] * 60.0 < pair[1] * 60.0));
    #[cfg(feature = "mods")]
    {
        let rebuilt = openosaka_import::modpack::convert_animation("g", &input, &rest).unwrap();
        let clip = openosaka_content::anim::decode_glb_anim("g", &rebuilt).unwrap();
        assert!((clip.period - 9015.275).abs() < 0.01);
    }
}

#[test]
fn dense_preview_keys_cannot_accumulate_timing_drift() {
    let start = 1.9_f32;
    let spacing = start.next_up() - start;
    let mut segments = vec![[start, 0.0, 0.0]];
    segments.extend(std::iter::repeat_n([spacing, 0.0, 0.0], 1000));
    let bytes = synthetic(&[("cx", &segments)], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let rest = |_: &str| Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let glb = parse_glb(&group_to_glb(&hga, "g", &rest).unwrap());
    let sampler = &glb.animation()["samplers"][0];
    let (times, _) = glb.floats(sampler["input"].as_u64().unwrap() as usize);
    assert_eq!(times.len(), 2);
    assert_eq!(glb.tracks().len(), 1);

    for (index, segment) in segments[1..].iter_mut().enumerate() {
        *segment = if index.is_multiple_of(2) { [spacing, 1.0, 0.0] } else { [spacing, -1.0, 1.0] };
    }
    let bytes = synthetic(&[("cx", &segments)], &[("c", "cx", "N", 0)], &[("g", &["c"])]);
    let hga = parse_hga(&bytes).unwrap();
    let error = group_to_glb(&hga, "g", &rest).unwrap_err().to_string();
    assert!(error.contains("preview timing exceeds"), "{error}");
}

#[test]
fn unsupported_pair_and_inconsistent_period_are_contract_errors() {
    let bytes = synthetic(
        &[("a", &[[1.0, 1.0, 0.0]]), ("b", &[[2.0, 1.0, 0.0]])],
        &[("c1", "a", "N", 0), ("c2", "b", "N", 1), ("bad", "a", "N", 12)],
        &[("odd", &["c1", "c2"]), ("pair", &["bad"])],
    );
    let hga = parse_hga(&bytes).unwrap();
    for group in ["odd", "pair"] {
        let error = group_to_glb(&hga, group, &|_| None).unwrap_err();
        assert!(matches!(&error, ImportError::Contract(m) if m.contains(group)), "{error}");
    }
    let error = group_to_glb(&hga, "pair", &|_| None).unwrap_err().to_string();
    assert!(error.contains("component 12"), "{error}");
}

#[test]
fn half_driven_node_without_rest_gets_no_preview() {
    let bytes = synthetic(
        &[("cx", &[[1.0, 1.0, 0.0]]), ("cy", &[[1.0, 1.0, 0.0]])],
        &[("cx", "cx", "N", 0), ("cy", "cy", "N", 1)],
        &[("g", &["cx", "cy"])],
    );
    let hga = parse_hga(&bytes).unwrap();
    let glb = parse_glb(&group_to_glb(&hga, "g", &|_| None).unwrap());
    assert!(
        glb.json.get("animations").is_none() && glb.json.get("nodes").is_none() && glb.json.get("scenes").is_none()
    );
    assert_eq!(glb.tracks().len(), 2);
}
