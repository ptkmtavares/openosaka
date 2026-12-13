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
    for (name, body) in [
        ("frame", "trigger = 'action-frame', action = 'stand', frame = 1"),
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
    fs::write(shadow.join("mod.toml"), "api = 4\nid = \"shadow\"\nname = \"shadow\"\nversion = \"1.0.0\"\n").unwrap();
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
