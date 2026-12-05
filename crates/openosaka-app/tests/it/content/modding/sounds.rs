//! Event sounds through the real, headless session, using original-free authored assets.
use std::{fs, path::Path};

use openosaka_content::ContentStore;
use openosaka_import::modpack;
use openosaka_runtime::session::{Command, Event, EventKind, Session, SessionConfig, Timing, WorldState};
use openosaka_testkit::Scratch;

fn declaration(root: &Path, name: &str, body: &str) {
    fs::write(root.join("sound-events").join(format!("{name}.toml")), format!("{body}\nsound = \"tap\"\n"))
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
    fs::rename(sound.join("sound-events"), decor.join("sound-events")).expect("move event declarations");
    fs::rename(sound.join("sounds"), decor.join("sounds")).expect("move generated sound");
    for (name, body) in [
        ("frame", "event = \"action-frame\"\naction = \"stand\"\nframe = 1"),
        ("offer", "event = \"shop-offer\"\nitem = \"greenCap\""),
        ("purchase", "event = \"shop-purchase\"\nitem = \"greenCap\""),
        ("worn", "event = \"item-worn\"\nitem = \"greenCap\""),
        ("shown", "event = \"item-shown\"\nitem = \"furin\""),
        ("cycle", "event = \"decor-cycle\"\ndecor = \"marker\"\nclip = \"bob\""),
    ] {
        declaration(&decor, name, body);
    }
    modpack::add(content, mods, &decor).expect("install event and decor pack");
    let later = root.join("later-source");
    modpack::init_sound_event("later", &later).expect("second sound starter");
    modpack::add(content, mods, &later).expect("install overriding sound pack");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn an_overridden_event_sound_is_warned_once() {
    let scratch = crate::support::Scratch::exclusive("sound-event-warning").unwrap();
    let content = openosaka_testkit::content();
    let mods = scratch.join("mods");
    let owner = scratch.join("owner-source");
    modpack::init_sound_event("owner", &owner).unwrap();
    modpack::add(&content, &mods, &owner).unwrap();

    let shadow = scratch.join("shadow-source");
    let sounds = shadow.join("sounds/openosaka-mod/owner");
    fs::create_dir_all(&sounds).unwrap();
    fs::write(shadow.join("mod.toml"), "api = 1\nid = \"shadow\"\nname = \"shadow\"\nversion = \"1.0.0\"\n").unwrap();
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
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let warning = "warning: sound-events/owner/stand: the sound belongs to another layer";
    assert_eq!(stderr.lines().filter(|line| line.contains(warning)).count(), 1, "{stderr}");
}

struct Observation {
    state: WorldState,
    events: Vec<Event>,
}

fn observe(session: &mut Session<'_>) -> Observation {
    Observation { state: session.state(), events: session.drain_events().collect() }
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
    assert_eq!(enabled.sound_events().len(), 8, "all authored selectors are admitted");
    let observations = run(&enabled);
    let expected: &[&[&str]] = &[
        &["later:stand"],
        &["later:stand", "effects:frame"],
        &["later:stand", "effects:frame"],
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
        for event in &observation.events {
            if let EventKind::ModSound { binding, member } = &event.kind {
                let owner = binding.split(':').next().expect("qualified binding");
                assert_eq!(member, &format!("openosaka-mod/{owner}/tap"), "compiled member in phase {phase}");
                if binding == "effects:cycle" {
                    cycles.push(event.update);
                } else {
                    actual.push(binding.as_str());
                }
            }
        }
        assert_eq!(actual.as_slice(), *expected, "sound requests at transition {phase}");
        let expected_cycles: Vec<_> =
            (previous_update + 1..=observation.state.updates).filter(|update| (update - 1) % 120 == 0).collect();
        assert_eq!(cycles, expected_cycles, "exact animation boundaries in phase {phase}");
        previous_update = observation.state.updates;
    }

    modpack::set_enabled(&mods, "effects", false).expect("disable effects");
    modpack::set_enabled(&mods, "later", false).expect("disable override");
    let disabled = ContentStore::open_with_mods(&content, &mods).expect("reopen without packs");
    let stock = run(&disabled);
    assert_eq!(observations.len(), stock.len());
    for (phase, (modified, base)) in observations.iter().zip(&stock).enumerate() {
        assert!(
            !base.events.iter().any(|event| matches!(&event.kind, EventKind::ModSound { .. })),
            "disabled packs dispatch nothing in phase {phase}"
        );
        assert_eq!(
            (modified.state.rng, modified.state.pose_digest, modified.state.money, &modified.state.items),
            (base.state.rng, base.state.pose_digest, base.state.money, &base.state.items),
            "presentation packs do not change stock state in phase {phase}"
        );
        let stock_cues = |events: &[Event]| {
            events
                .iter()
                .filter_map(|event| match &event.kind {
                    EventKind::Audio(cue) => Some(*cue),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            stock_cues(&modified.events),
            stock_cues(&base.events),
            "supplementary events leave stock cues unchanged in phase {phase}"
        );
    }
}
