//! Event sounds through the real, headless session, using original-free authored assets.
use std::{fs, path::Path};

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, EventKind, Session, SessionConfig, Timing};
use openosaka_testkit::Scratch;

fn declaration(root: &Path, name: &str, body: &str) {
    fs::write(root.join("rules").join(format!("{name}.luau")), format!("data:extend {{ {{ type = 'audio_event', name = 'effects:{name}', sound = 'openosaka-mod/effects/tap', {body} }} }}\n"))
        .expect("write sound event");
}

fn install_fixture(content: &Path, root: &Path, mods: &Path) {
    let decor = root.join("decor-source");
    let sound = root.join("sound-source");
    modpack::init_decor("effects", &decor).expect("decor starter");
    modpack::init_sound_event("effects", &sound).expect("sound starter");
    fs::write(
        decor.join("decor/marker.toml"),
        "position = [0.0, 25.0, 0.0]\ncycle_ticks = 120\n\n[[animations]]\nclip = \"bob\"\nweight = 1\n",
    )
    .expect("single animated variant");
    fs::remove_file(decor.join("anims/openosaka-mod/effects/decor/marker/still.glb")).expect("remove unused clip");
    fs::rename(sound.join("rules"), decor.join("rules")).expect("move event declarations");
    fs::rename(sound.join("sounds"), decor.join("sounds")).expect("move generated sound");
    fs::write(
        decor.join("rules/marker.luau"),
        "data:extend {
           { type = 'animation_marker', name = 'effects:stand', clip = 'osakaStand01', frame = 1 },
           { type = 'marker_script', name = 'effects:stand-tap', marker = 'effects:stand', script = 'effects:tap' },
           { type = 'script', name = 'effects:tap', run = function(a) a.sound('effects:frame') end },
         }\n",
    )
    .expect("stand marker");
    for (name, body) in [
        ("frame", "trigger = 'manual'"),
        ("offer", "trigger = 'shop-offer', item = 'greenCap'"),
        ("purchase", "trigger = 'shop-purchase', item = 'greenCap'"),
        ("worn", "trigger = 'item-worn', item = 'greenCap'"),
        ("shown", "trigger = 'item-shown', item = 'furin'"),
        ("cycle", "trigger = 'decor-cycle', decor = 'effects:marker', clip = 'bob'"),
    ] {
        declaration(&decor, name, body);
    }
    modpack::add(content, mods, &decor).expect("install event and decor pack");
    let bonus = root.join("bonus-source");
    modpack::init_sound_event("bonus", &bonus).expect("second sound starter");
    modpack::add(content, mods, &bonus).expect("install a second listener after effects");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn an_event_can_use_an_overridden_sound() {
    let scratch = crate::support::Scratch::exclusive("sound-event-warning").unwrap();
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let owner = scratch.join("owner-source");
    modpack::init_sound_event("owner", &owner).unwrap();
    modpack::add(&content, &mods, &owner).unwrap();

    let shadow = scratch.join("shadow-source");
    let sounds = shadow.join("sounds/openosaka-mod/owner");
    fs::create_dir_all(&sounds).unwrap();
    fs::write(shadow.join("mod.toml"), "api = 5\nid = \"shadow\"\nname = \"shadow\"\nversion = \"1.0.0\"\n").unwrap();
    fs::copy(owner.join("sounds/openosaka-mod/owner/tap.wav"), sounds.join("tap.wav")).unwrap();
    modpack::add(&content, &mods, &shadow).unwrap();

    let output = scratch
        .command()
        .arg("play")
        .arg("--content")
        .arg(&content)
        .args(["--set", &format!("paths.mods={}", mods.display()), "--persistence", "off", "--headless", "1"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let store = ContentStore::open_with_mods(&content, &mods).unwrap();
    assert_eq!(store.origin("sounds/openosaka-mod/owner/tap"), Some(openosaka_content::Origin::Mod("shadow")));
}

/// A supplementary sound request of one update.
struct ModSound {
    update: u64,
    binding: String,
    member: String,
}

/// What the test reads of the session between two phases, owned so that it outlives the session.
struct Observation {
    updates: u64,
    rng: u32,
    pose_digest: u64,
    money: u32,
    items: Vec<String>,
    mod_sounds: Vec<ModSound>,
    /// The stock cues, by their debug text.
    cues: Vec<String>,
}

fn observe(session: &mut Session<'_>) -> Observation {
    let state = session.state();
    let mut observation = Observation {
        updates: state.updates,
        rng: state.rng,
        pose_digest: state.pose_digest,
        money: state.money,
        items: state.items.iter().map(|&item| item.to_owned()).collect(),
        mod_sounds: Vec::new(),
        cues: Vec::new(),
    };
    for event in session.drain_events() {
        match event.kind {
            EventKind::ModSound { binding, member } => {
                observation.mod_sounds.push(ModSound { update: event.update, binding, member });
            }
            EventKind::Audio(cue) => observation.cues.push(format!("{cue:?}")),
            _ => {}
        }
    }
    observation
}

fn run(store: &ContentStore) -> Vec<Observation> {
    Session::with(store, &SessionConfig::new(7), |session| {
        let mut observations = Vec::new();
        session.command(Command::SetAutonomy(false)).expect("disable autonomy");
        session.command(Command::RevokeItem("nenekoCap".into())).expect("remove competing hat");
        session.command(Command::RevokeItem("furin".into())).expect("clear room gate");
        session.step(2)?;
        observations.push(observe(session));

        for _ in 0..2 {
            session
                .command(Command::PlayClip { clip: "stand".into(), duration_ms: 3000, timing: Timing::Now })
                .expect("stand");
            session.step(100)?;
            observations.push(observe(session));
        }
        session.command(Command::ForceOffer("greenCap".into())).expect("offer");
        session.step(2)?;
        observations.push(observe(session));
        session.command(Command::BuyOffer).expect("buy offer");
        session.step(2)?;
        assert!(session.state().items.contains(&"greenCap"), "the offer was actually charged");
        assert!(session.state().money < 50_000, "the purchase deducted money");
        observations.push(observe(session));
        session
            .command(Command::ForceAction {
                action: "changeAcce".into(),
                params: vec!["select".into()],
                timing: Timing::Now,
            })
            .expect("select accessory");
        session.step(10)?;
        assert!(session.state().worn.contains(&"greenCap"), "the purchased hat is worn");
        observations.push(observe(session));
        session.command(Command::GrantItem("furin".into())).expect("show room item");
        session.step(1)?;
        observations.push(observe(session));

        session.frame()?;
        session.frame()?;
        session.command(Command::SetPaused(true)).expect("pause");
        session.step(240)?;
        session.frame()?;
        observations.push(observe(session));
        Ok(observations)
    })
    .expect("headless session")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn mod_platform_world_sound_events_follow_real_dispatches() {
    let scratch = Scratch::new("mod-platform-sounds");
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    install_fixture(&content, &scratch, &mods);
    let enabled = ContentStore::open_with_mods(&content, &mods).expect("open enabled content");
    assert_eq!(openosaka_rules::Ruleset::with_mods(enabled.mod_rules()).expect("rules").tables().audio_events.len(), 8);
    let observations = run(&enabled);
    let expected: &[&[&str]] = &[
        &["bonus:tap", "effects:tap"],
        &["bonus:tap", "effects:tap", "effects:frame"],
        &["bonus:tap", "effects:tap", "effects:frame"],
        &["effects:offer"],
        &["effects:purchase"],
        &["effects:worn"],
        &["effects:shown"],
        &[],
    ];
    let mut previous_update = 0;
    for (phase, (observation, expected)) in observations.iter().zip(expected).enumerate() {
        let mut actual = Vec::new();
        let mut cycles = Vec::new();
        for ModSound { update, binding, member } in &observation.mod_sounds {
            let owner = binding.split(':').next().expect("qualified binding");
            assert_eq!(member, &format!("openosaka-mod/{owner}/tap"), "compiled member in phase {phase}");
            if binding == "effects:cycle" {
                cycles.push(*update);
            } else {
                actual.push(binding.as_str());
            }
        }
        assert_eq!(actual.as_slice(), *expected, "sound requests at transition {phase}");
        let expected_cycles: Vec<_> =
            (previous_update + 1..=observation.updates).filter(|update| (update - 1) % 120 == 0).collect();
        assert_eq!(cycles, expected_cycles, "exact animation boundaries in phase {phase}");
        previous_update = observation.updates;
    }

    modpack::set_enabled(&mods, "effects", false).expect("disable effects");
    modpack::set_enabled(&mods, "bonus", false).expect("disable second listener");
    let disabled = ContentStore::open_with_mods(&content, &mods).expect("reopen without packs");
    let stock = run(&disabled);
    assert_eq!(observations.len(), stock.len());
    for (phase, (modified, base)) in observations.iter().zip(&stock).enumerate() {
        assert!(base.mod_sounds.is_empty(), "disabled packs dispatch nothing in phase {phase}");
        assert_eq!(
            (modified.rng, modified.pose_digest, modified.money, &modified.items),
            (base.rng, base.pose_digest, base.money, &base.items),
            "presentation packs do not change stock state in phase {phase}"
        );
        assert_eq!(modified.cues, base.cues, "supplementary events leave stock cues unchanged in phase {phase}");
    }
}

fn install_marker_fixture(content: &Path, root: &Path, mods: &Path, frame: u32) {
    let source = root.join(format!("marker-{frame}"));
    modpack::init_sound_event("marker", &source).expect("sound starter");
    fs::write(
        source.join("rules/marker.luau"),
        format!(
            "data:extend {{ \
             {{ type = 'animation_marker', name = 'marker:beat', clip = 'osakaStand01', frame = {frame} }}, \
             {{ type = 'audio_event', name = 'marker:beat', sound = 'openosaka-mod/marker/tap', trigger = 'manual' }}, \
             {{ type = 'marker_script', name = 'marker:listen', marker = 'marker:beat', script = 'marker:sound' }}, \
             {{ type = 'marker_script', name = 'marker:queue', marker = 'marker:beat', script = 'marker:wait' }}, \
             {{ type = 'script', name = 'marker:sound', run = function(a) a.sound('marker:beat') end }}, \
             {{ type = 'script', name = 'marker:wait', run = function(a) a.emit('wait', '7t') end }} \
             }}\n"
        ),
    )
    .expect("write marker listeners");
    modpack::add(content, mods, &source).expect("install marker pack");
}

fn marker_observations(store: &ContentStore, interrupt: Option<usize>) -> Vec<usize> {
    Session::with(store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("disable autonomy");
        session
            .command(Command::PlayClip { clip: "stand".into(), duration_ms: 30000, timing: Timing::Now })
            .expect("play repeated stand");
        let mut occurrences = Vec::new();
        for tick in 0..800 {
            if interrupt == Some(tick) {
                session
                    .command(Command::PlayClip { clip: "sleep".into(), duration_ms: 30000, timing: Timing::Now })
                    .expect("interrupt stand");
            }
            session.step(1)?;
            let sound = session
                .drain_events()
                .any(|event| matches!(&event.kind, EventKind::ModSound { binding, .. } if binding == "marker:beat"));
            if sound {
                occurrences.push(tick);
                assert!(
                    session.state().queue.iter().any(|action| action == "wait"),
                    "a second listener queues a normal action"
                );
            }
        }
        Ok(occurrences)
    })
    .expect("marker session")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn shifted_animation_markers_run_multiple_scripts_without_surviving_interruptions() {
    let scratch = Scratch::new("animation-marker-scripts");
    let content = openosaka_testkit::content();
    let mut beats = Vec::new();
    for frame in [5, 20] {
        let mods = scratch.join(format!("mods-{frame}"));
        install_marker_fixture(&content, &scratch, &mods, frame);
        let store = ContentStore::open_with_mods(&content, &mods).expect("open marker content");
        let occurrences = marker_observations(&store, None);
        assert!(occurrences.len() >= 3, "frame {frame} repeats over several clip cycles: {occurrences:?}");
        let interrupted = marker_observations(&store, Some(occurrences[0] + 1));
        assert_eq!(interrupted, occurrences[..1], "interrupted clip emits no further marker sounds");
        beats.push(occurrences);
    }
    assert_ne!(beats[0][0], beats[1][0], "moving the marker moves the reactions");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_marker_on_an_authored_clip_dispatches_during_playback() {
    let scratch = Scratch::new("authored-clip-marker");
    let content = openosaka_testkit::content();
    let source = scratch.join("source");
    let mods = scratch.join("mods");
    modpack::init_sound_event("marker", &source).expect("sound starter");
    fs::create_dir(source.join("anims")).expect("create clips directory");
    let mut json = br#"{
      "asset":{"version":"2.0"},
      "nodes":[{"name":"osakaRoot"}],
      "buffers":[{"byteLength":32}],
      "bufferViews":[{"buffer":0,"byteLength":8},{"buffer":0,"byteOffset":8,"byteLength":24}],
      "accessors":[
        {"bufferView":0,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]},
        {"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"}
      ],
      "animations":[{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}],
        "samplers":[{"input":0,"output":1,"interpolation":"LINEAR"}]}]
    }"#
    .to_vec();
    json.resize(json.len().next_multiple_of(4), b' ');
    let bin: Vec<_> = [0.0_f32, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes).collect();
    let mut glb = b"glTF".to_vec();
    glb.extend(2_u32.to_le_bytes());
    glb.extend(u32::try_from(28 + json.len() + bin.len()).unwrap().to_le_bytes());
    for (kind, bytes) in [(b"JSON", &json), (b"BIN\0", &bin)] {
        glb.extend(u32::try_from(bytes.len()).unwrap().to_le_bytes());
        glb.extend(kind);
        glb.extend(bytes);
    }
    fs::write(source.join("anims/marker--move.glb"), glb).expect("write authored clip");
    fs::write(
        source.join("rules/sound.luau"),
        "data:extend {
           { type = 'action', name = 'marker:move', group = 'marker--move', kind = 'clip', zero_root = false },
           { type = 'animation_marker', name = 'marker:beat', clip = 'marker--move', frame = 12 },
           { type = 'audio_event', name = 'marker:tap', sound = 'openosaka-mod/marker/tap', trigger = 'manual' },
           { type = 'marker_script', name = 'marker:listen', marker = 'marker:beat', script = 'marker:tap' },
           { type = 'script', name = 'marker:tap', run = function(a) a.sound('marker:tap') end },
         }",
    )
    .expect("write marker rules");
    modpack::add(&content, &mods, &source).expect("install authored clip");
    let store = ContentStore::open_with_mods(&content, &mods).expect("load authored clip");
    Session::with(&store, &SessionConfig::new(7), |session| {
        session.command(Command::SetAutonomy(false)).expect("disable autonomy");
        session
            .command(Command::PlayClip { clip: "marker:move".into(), duration_ms: 1000, timing: Timing::Now })
            .expect("play mod clip");
        session.step(2)?;
        assert!(!session.drain_events().any(|event| matches!(event.kind, EventKind::ModSound { .. })));
        session.command(Command::SetPaused(true)).expect("pause");
        session.step(120)?;
        assert!(!session.drain_events().any(|event| matches!(event.kind, EventKind::ModSound { .. })));
        session.command(Command::SetPaused(false)).expect("resume");
        session.step(30)?;
        assert_eq!(
            session
                .drain_events()
                .filter(|event| matches!(&event.kind, EventKind::ModSound { binding, .. } if binding == "marker:tap"))
                .count(),
            1
        );
        Ok(())
    })
    .expect("play authored clip");
}
