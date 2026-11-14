//! Behavior of the session driver over the imported content: determinism, the clock, a purchase and the ending.
//! Assertions are about what a player observes, never about frozen numbers.
use openosaka_config::Persistence;
use openosaka_content::ContentStore;
use openosaka_content::{
    native_save::encode_native_save,
    save::{ItemKey, ProgressView, SavedItem},
};
use openosaka_runtime::session::{
    Command, CommandError, Event, EventKind, OfferPhase, Profile, Session, SessionConfig, SessionError, WorldState,
};
use openosaka_sim::{ending::Phase, items::RECEIVERS};
use openosaka_testkit::Scratch;

use crate::common::base_content;

fn content() -> ContentStore {
    ContentStore::open(base_content()).expect("open the base content")
}

/// Steps one pass at a time until `done` holds; fails after `limit` passes.
fn step_until(
    session: &mut Session<'_>,
    limit: u32,
    done: impl Fn(&WorldState) -> bool,
) -> Result<WorldState, SessionError> {
    for _ in 0..limit {
        session.step(1)?;
        let state = session.state();
        if done(&state) {
            return Ok(state);
        }
    }
    panic!("not reached in {limit} passes: {:?}", session.state());
}

/// The camera words of the original's fresh start (scalar, then the target).
const STOCK_CAMERA: [u32; 4] = [0x4496_0000, 0, 0, 0];

/// A native profile image with every receiver owned except those `owned` rejects, installed into `dir`.
fn profile_with(
    dir: &std::path::Path,
    camera_words: [u32; 4],
    money: u32,
    owned: impl Fn(&str) -> bool,
) -> Persistence {
    let items: Vec<SavedItem<'_>> = RECEIVERS
        .iter()
        .map(|&(key, ..)| SavedItem { key: ItemKey::Ansi(key.as_bytes()), status: u32::from(owned(key)) })
        .collect();
    let view = ProgressView { camera_words, balance: money, items: &items };
    openosaka_runtime::install_profile_image(dir, &encode_native_save(&view).expect("encode"))
        .expect("install the profile");
    Persistence { dir: dir.to_path_buf(), recover: false }
}

/// The states and events of `passes` passes taken in chunks of 200, for comparing two runs.
fn observe(content: &ContentStore, config: &SessionConfig, passes: u32) -> Vec<(WorldState, Vec<Event>)> {
    Session::with(content, config, |session| {
        let mut observed = Vec::new();
        for _ in 0..passes / 200 {
            session.step(200)?;
            observed.push((session.state(), session.drain_events()));
        }
        Ok(observed)
    })
    .expect("the session runs")
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_same_seed_gives_the_same_states_and_events() {
    let content = content();
    let run = |seed| {
        Session::with(&content, &SessionConfig::new(seed), |session| {
            let mut observed: Vec<(WorldState, Vec<Event>)> = Vec::new();
            for _ in 0..8 {
                session.step(250)?;
                observed.push((session.state(), session.drain_events()));
            }
            Ok(observed)
        })
        .expect("the session runs")
    };
    let (a, b, other) = (run(11), run(11), run(12));
    assert_eq!(a, b, "same content, seed and commands must give the same sequence");
    assert_ne!(a.last().map(|s| s.0.rng), other.last().map(|s| s.0.rng), "another seed must change the simulation");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn stepping_advances_updates_and_the_game_clock() {
    let content = content();
    Session::with(&content, &SessionConfig::new(1), |session| {
        let start = session.state();
        assert_eq!(start.updates, 0);
        session.step(600)?;
        let later = session.state();
        assert_eq!(later.updates, 600);
        assert!(later.clock.seconds > start.clock.seconds, "{:?} -> {:?}", start.clock, later.clock);
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn commands_that_cannot_apply_are_refused_without_a_change() {
    let content = content();
    Session::with(&content, &SessionConfig::new(1), |session| {
        let before = session.state();
        assert_eq!(session.command(Command::BuyOffer), Err(CommandError::NoOffer));
        assert_eq!(session.state(), before);
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn buying_an_offer_spends_the_money_and_owns_the_item() {
    let content = content();
    Session::with(&content, &SessionConfig::new(1), |session| {
        let offered = step_until(session, 30_000, |state| {
            state.offer.as_ref().is_some_and(|offer| offer.phase == OfferPhase::Waiting)
        })?;
        let offer = offered.offer.clone().expect("an open offer");
        assert!(!offered.items.contains(&offer.item.as_str()), "the offered item is not owned yet");
        session.drain_events();
        session.command(Command::BuyOffer).expect("the offer is affordable and waiting");
        session.step(1)?;
        let bought = session.state();
        assert!(bought.items.contains(&offer.item.as_str()), "{offer:?} is owned after the click");
        assert_eq!(bought.money, offered.money - offer.price);
        assert!(session.drain_events().iter().any(|event| matches!(&event.kind,
            EventKind::Purchased { item, price } if *item == offer.item && *price == offer.price)));
        assert_eq!(session.command(Command::BuyOffer), Err(CommandError::OfferNotWaiting(OfferPhase::Paying)));
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_ending_is_reachable_by_buying_it_and_hands_back() {
    let content = content();
    let scratch = Scratch::new("session-ending");
    let profile = profile_with(&scratch.dir(), STOCK_CAMERA, 1_000_000, |key| key != "ending");
    let config = SessionConfig { profile: Profile::Directory(profile), ..SessionConfig::new(1791478514) };
    Session::with(&content, &config, |session| {
        let offered = step_until(session, 60_000, |state| state.offer.as_ref().is_some_and(|offer| offer.ending))?;
        assert!(!offered.items.contains(&"ending"));
        session.command(Command::BuyOffer).expect("the ending offer is waiting");
        step_until(session, 600, |state| state.items.contains(&"ending"))?;
        let started = step_until(session, 6_000, |state| state.ending.is_some())?;
        assert!(
            matches!(started.ending, Some(Phase::Entrypoint | Phase::Init | Phase::FadeOut)),
            "{:?}",
            started.ending
        );
        step_until(session, 200_000, |state| state.ending.is_none())?;
        let kinds: Vec<EventKind> = session.drain_events().into_iter().map(|event| event.kind).collect();
        let position = |wanted: &EventKind| kinds.iter().position(|kind| kind == wanted);
        assert!(position(&EventKind::EndingStarted) < position(&EventKind::EndingFinished), "{kinds:?}");
        assert!(position(&EventKind::EndingFinished).is_some());
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_fresh_start_owns_the_starter_items_and_has_money() {
    let content = content();
    Session::with(&content, &SessionConfig::new(1), |session| {
        let start = session.state();
        assert!(start.money > 0);
        for item in ["chair", "door", "tv"] {
            assert!(start.items.contains(&item), "{item} is owned from the start: {:?}", start.items);
        }
        assert!(!start.items.contains(&"ending"));
        assert!(start.offer.is_none() && start.ending.is_none());
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn an_ending_offer_nobody_buys_never_owns_or_starts_the_ending() {
    let content = content();
    let scratch = Scratch::new("session-ending-declined");
    let profile = profile_with(&scratch.dir(), STOCK_CAMERA, 1_000_000, |key| key != "ending");
    let config = SessionConfig { profile: Profile::Directory(profile), ..SessionConfig::new(1791478514) };
    Session::with(&content, &config, |session| {
        step_until(session, 60_000, |state| state.offer.as_ref().is_some_and(|offer| offer.ending))?;
        session.drain_events();
        session.step(3_000)?;
        let waited = session.state();
        assert!(!waited.items.contains(&"ending") && waited.ending.is_none(), "{waited:?}");
        let kinds: Vec<EventKind> = session.drain_events().into_iter().map(|event| event.kind).collect();
        assert!(
            !kinds.iter().any(|kind| matches!(kind, EventKind::Purchased { .. } | EventKind::EndingStarted)),
            "{kinds:?}"
        );
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_profile_that_owns_everything_never_offers_or_starts_the_ending() {
    let content = content();
    let scratch = Scratch::new("session-all-owned");
    let profile = profile_with(&scratch.dir(), STOCK_CAMERA, 1_000_000, |_| true);
    let config = SessionConfig { profile: Profile::Directory(profile), ..SessionConfig::new(1791478514) };
    Session::with(&content, &config, |session| {
        assert!(session.state().items.contains(&"ending"));
        for _ in 0..6 {
            session.step(500)?;
            let state = session.state();
            assert!(state.offer.is_none() && state.ending.is_none(), "{state:?}");
        }
        Ok(())
    })
    .expect("the session runs");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_profile_never_changes_the_simulation_a_stateless_session_produces() {
    let content = content();
    let scratch = Scratch::new("session-independence");
    let stateless = observe(&content, &SessionConfig::new(1791478514), 1_200);
    let config = SessionConfig {
        profile: Profile::Directory(Persistence { dir: scratch.dir(), recover: false }),
        ..SessionConfig::new(1791478514)
    };
    assert_eq!(observe(&content, &config, 1_200), stateless);
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_saved_camera_does_not_change_the_simulation() {
    let content = content();
    let run = |name: &str, camera: [u32; 4]| {
        let scratch = Scratch::new(name);
        let profile = profile_with(&scratch.dir(), camera, 50_000, |key| {
            ["chair", "door", "tv", "clothDefault", "clothPink", "nenekoCap"].contains(&key)
        });
        let config = SessionConfig { profile: Profile::Directory(profile), ..SessionConfig::new(1791478514) };
        observe(&content, &config, 1_200)
    };
    let moved = [1000.0f32, 100.0, 50.0, 100.0].map(f32::to_bits);
    assert_eq!(run("session-camera-stock", STOCK_CAMERA), run("session-camera-moved", moved));
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_purchase_persists_in_the_profile_across_sessions() {
    let content = content();
    let scratch = Scratch::new("session-persist");
    let profile = profile_with(&scratch.dir(), STOCK_CAMERA, 1_000_000, |key| key != "ending");
    let config = SessionConfig { profile: Profile::Directory(profile), ..SessionConfig::new(1791478514) };
    let after_purchase = Session::with(&content, &config, |session| {
        step_until(session, 60_000, |state| state.offer.as_ref().is_some_and(|offer| offer.ending))?;
        session.command(Command::BuyOffer).expect("the ending offer is waiting");
        step_until(session, 600, |state| state.items.contains(&"ending"))?;
        // The shop close publishes the purchase; the scene that follows is not needed.
        step_until(session, 600, |state| state.offer.is_none())?;
        Ok(session.state().money)
    })
    .expect("the first session runs");
    Session::with(&content, &config, |session| {
        let start = session.state();
        assert!(start.items.contains(&"ending"), "the purchase persisted: {:?}", start.items);
        assert_eq!(start.money, after_purchase);
        Ok(())
    })
    .expect("the second session runs");
}
