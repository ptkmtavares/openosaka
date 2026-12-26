//! The debug commands of the session driver: each one's effect as `state()` and the events show it.
use openosaka_runtime::MenuCommand;
use openosaka_runtime::session::{
    Command, CommandError, EventKind, FaceRef, MAX_SPEED, Needs, OfferPhase, Session, SessionConfig, SessionError,
    Setting, Timing, WorldState,
};

use crate::support::content;

fn session_run<R>(run: impl FnOnce(&mut Session<'_>) -> Result<R, SessionError>) -> R {
    Session::with(content(), &SessionConfig::new(7), run).expect("the session runs")
}

fn step_until<'s>(
    session: &mut Session<'s>,
    limit: u32,
    done: impl Fn(&WorldState<'_>) -> bool,
) -> Result<WorldState<'s>, SessionError> {
    for _ in 0..limit {
        session.step(1)?;
        let state = session.state();
        if done(&state) {
            return Ok(state);
        }
    }
    panic!("not reached in {limit} ticks: {:?}", session.state());
}

fn kinds<'s>(session: &mut Session<'s>) -> Vec<EventKind<'s>> {
    session.drain_events().map(|event| event.kind).collect()
}

/// A held face is what the state and the drawn frame show, over the clip's, until it is released; a face the rules do
/// not declare changes nothing.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_held_face_shows_until_it_is_released() {
    session_run(|session| {
        let shown = |session: &Session<'_>| session.state().face.map(|face| face.slot);
        session.command(Command::SetAutonomy(false)).expect("autonomy off");
        session.step(60)?;
        let own = shown(session).expect("her clip selects a face");
        let held = if own == 8 { 3 } else { 8 };

        session.command(Command::SetFace(Some(FaceRef::Slot(held)))).expect("a declared face");
        for _ in 0..120 {
            session.step(1)?;
            assert_eq!(shown(session), Some(held));
        }
        let refused = session.command(Command::SetFace(Some(FaceRef::from("smug"))));
        assert!(matches!(refused, Err(CommandError::UnknownFace { .. })), "{refused:?}");
        assert_eq!(shown(session), Some(held), "a refused face changes nothing");
        let frame = session.frame()?;
        let drawn = frame.scene.draws.iter().find(|draw| draw.texture_resource_name == Some("osaka_face"));
        assert_eq!(drawn.map(|draw| draw.texture_frame), Some(held as usize - 1), "the texture of the held face");

        session.command(Command::SetFace(None)).expect("released");
        session.step(1)?;
        assert_ne!(shown(session), Some(held));
        Ok(())
    });
}

/// The pack's kotatsu crawl exists only in a world with hidden content: refused without it, and with it it plays through
/// the production update.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_hidden_clip_plays_only_in_a_world_with_hidden_content() {
    for hidden_content in [false, true] {
        let mut config = SessionConfig::new(7);
        config.hidden_content = hidden_content;
        Session::with(content(), &config, |session| {
            session.command(Command::SetAutonomy(false)).expect("autonomy off");
            let crawl = Command::PlayClip { clip: "kotatsu10".into(), duration_ms: 1500, timing: Timing::Now };
            let forced = session.command(crawl);
            assert_eq!(forced.is_ok(), hidden_content, "hidden_content {hidden_content}: {forced:?}");
            if hidden_content {
                step_until(session, 3000, |state| state.action.as_deref() == Some("kotatsu10"))?;
            }
            Ok(())
        })
        .expect("the session runs");
    }
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_forced_action_runs_now_or_behind_the_queue() {
    for (case, command, action) in [
        ("clip", Command::PlayClip { clip: "sleep".into(), duration_ms: 3000, timing: Timing::Now }, "sleep"),
        ("walk", Command::WalkTo { x: 100.0, z: 100.0, timing: Timing::Now }, "walk"),
    ] {
        session_run(|session| {
            session.command(Command::SetAutonomy(false)).expect("autonomy off");
            session.command(command).unwrap_or_else(|error| panic!("{case}: {error}"));
            step_until(session, 10, |state| state.action.as_deref() == Some(action))
                .unwrap_or_else(|error| panic!("{case}: {error}"));
            Ok(())
        });
    }
    session_run(|session| {
        session.step(600)?;
        session.command(Command::SetAutonomy(false)).expect("autonomy off");
        assert!(!session.state().autonomous);
        session
            .command(Command::PlayClip { clip: "sleep".into(), duration_ms: 3000, timing: Timing::Now })
            .expect("clip");
        session.drain_events();
        let running = step_until(session, 10, |state| state.action.as_deref() == Some("sleep"))?;
        assert!(running.queue.is_empty());
        assert!(kinds(session).contains(&EventKind::ActionStarted("sleep".into())));

        session
            .command(Command::ForceAction { action: "wait".into(), params: vec!["600t".into()], timing: Timing::Next })
            .expect("queued");
        assert_eq!(session.state().queue, ["wait"], "queued behind the running action");
        session
            .command(Command::PlayClip { clip: "stand".into(), duration_ms: 1000, timing: Timing::Now })
            .expect("interrupt");
        step_until(session, 10, |state| state.action.as_deref() == Some("stand"))?;
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn unknown_names_are_refused_with_the_valid_ones_listed() {
    session_run(|session| {
        let before = session.state();
        let unknown =
            session.command(Command::ForceAction { action: "dance".into(), params: vec![], timing: Timing::Now });
        let Err(CommandError::UnknownAction { name, valid }) = unknown else { panic!("{unknown:?}") };
        assert_eq!(name, "dance");
        assert!(valid.iter().any(|name| name == "stand") && valid.iter().any(|name| name == "walk"));
        let walk = session.command(Command::PlayClip { clip: "walk".into(), duration_ms: 100, timing: Timing::Now });
        assert!(matches!(walk, Err(CommandError::NotAClip { .. })), "{walk:?}");
        let item = session.command(Command::GrantItem("sword".into()));
        let Err(CommandError::UnknownItem { valid, .. }) = item else { panic!("{item:?}") };
        assert!(valid.iter().any(|name| name == "greenCap"));
        for (case, command) in [
            ("buy without an offer", Command::BuyOffer),
            ("unknown offer", Command::ForceOffer("sword".into())),
            ("zero speed", Command::SetSpeed(0.0)),
            ("excess speed", Command::SetSpeed(MAX_SPEED + 1.0)),
            ("non-finite clock", Command::SetClock { seconds: f32::NAN }),
        ] {
            let error = session.command(command);
            assert!(error.is_err(), "{case}: {error:?}");
            if case == "buy without an offer" {
                assert_eq!(error, Err(CommandError::NoOffer), "{case}");
            }
            assert_eq!(session.state(), before, "{case}: a refused command changes nothing");
        }
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn state_commands_show_in_the_state_and_the_clock_runs_from_where_it_was_set() {
    session_run(|session| {
        let needs = Needs { sleepiness: 11.0, hunger: 22.0, restlessness: 33.0 };
        session.command(Command::SetNeeds(needs)).expect("needs");
        session.command(Command::SetSleeping(true)).expect("sleeping");
        session.command(Command::SetMoney(123_456)).expect("money");
        session.command(Command::SetTimeRatio(600.0)).expect("ratio");
        session.command(Command::SetClock { seconds: 12.0 * 3600.0 }).expect("clock");
        let state = session.state();
        assert_eq!((state.needs, state.sleeping, state.money), (needs, true, 123_456));
        assert_eq!((state.clock.hour(), state.clock.minute(), state.clock.ratio), (12, 0, 600.0));
        session.drain_events();
        session.step(3)?;
        assert_eq!(session.state().money, 123_456);
        let later = session.state();
        assert!(later.clock.seconds > 12.0 * 3600.0, "{:?}", later.clock);
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn speed_and_pause_change_how_many_updates_a_tick_runs() {
    session_run(|session| {
        session.step(100)?;
        assert_eq!(session.state().updates, 100);
        session.command(Command::SetSpeed(4.0)).expect("speed");
        session.step(100)?;
        assert_eq!(session.state().updates, 500);
        session.command(Command::SetSpeed(0.5)).expect("speed");
        session.step(100)?;
        assert_eq!(session.state().updates, 550);
        session.command(Command::SetPaused(true)).expect("pause");
        let paused = session.state();
        session.step(100)?;
        assert_eq!((session.state().updates, session.state().paused), (550, true));
        assert_eq!(session.state().pose_digest, paused.pose_digest);
        session.command(Command::SetPaused(false)).expect("resume");
        session.step(10)?;
        assert!(session.state().updates > 550);
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn granting_and_revoking_an_item_is_visible_and_evented() {
    session_run(|session| {
        assert!(!session.state().items.contains(&"greenCap"));
        session.command(Command::GrantItem("greenCap".into())).expect("grant");
        session.step(1)?;
        assert!(session.state().items.contains(&"greenCap"));
        assert!(kinds(session).contains(&EventKind::ItemGained("greenCap")));
        session.command(Command::RevokeItem("greenCap".into())).expect("revoke");
        session.step(1)?;
        assert!(!session.state().items.contains(&"greenCap"));
        assert!(kinds(session).contains(&EventKind::ItemLost("greenCap")));
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_forced_offer_opens_buys_and_expires_through_the_shop() {
    session_run(|session| {
        assert_eq!(session.command(Command::ExpireOffer), Err(CommandError::NoOffer));
        session.command(Command::ForceOffer("greenCap".into())).expect("offer");
        session.step(2)?;
        let offered = session.state().offer.expect("the forced offer is open");
        assert_eq!((offered.item.as_str(), offered.phase, offered.ending), ("greenCap", OfferPhase::Waiting, false));
        assert!(kinds(session).contains(&EventKind::ShopOpened { item: "greenCap", price: offered.price }));

        session.command(Command::ExpireOffer).expect("expire");
        step_until(session, 600, |state| state.offer.is_none())?;
        let events = kinds(session);
        assert!(events.contains(&EventKind::ShopClosed), "{events:?}");
        assert!(!session.state().items.contains(&"greenCap"), "an expired offer buys nothing");

        session.command(Command::ForceOffer("greenCap".into())).expect("offer again");
        session.step(2)?;
        session.command(Command::BuyOffer).expect("buy");
        step_until(session, 600, |state| state.items.contains(&"greenCap"))?;
        assert!(session.state().money < 50_000);
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn triggering_the_ending_starts_the_scene() {
    session_run(|session| {
        assert!(session.state().ending.is_none());
        session.command(Command::TriggerEnding).expect("ending");
        step_until(session, 20, |state| state.ending.is_some())?;
        assert!(kinds(session).contains(&EventKind::EndingStarted));
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn presentation_options_toggle_without_changing_the_simulation() {
    let run = |toggle: bool| {
        session_run(|session| {
            session.step(300)?;
            if toggle {
                session.command(Command::SetOption(Setting::SmoothLighting(false))).expect("lighting");
                session.command(Command::SetOption(Setting::SmoothCamera(true))).expect("camera");
                session.command(Command::SetOption(Setting::SecondaryPhysics(false))).expect("secondary");
                let options = session.state().options;
                assert!(!options.smooth_lighting && !options.secondary_physics);
            }
            session.step(300)?;
            let state = session.state();
            Ok((state.rng, state.pose_digest, state.updates))
        })
    };
    assert_eq!(run(false), run(true), "presentation options never change the simulation");
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn the_same_debug_commands_give_the_same_states() {
    let run = || {
        session_run(|session| {
            session.step(200)?;
            session.command(Command::SetAutonomy(false)).expect("autonomy");
            session
                .command(Command::PlayClip { clip: "sleep".into(), duration_ms: 500, timing: Timing::Now })
                .expect("clip");
            session.command(Command::SetMoney(7)).expect("money");
            session.step(200)?;
            let state = session.state();
            Ok(format!("{state:?} {:?}", session.drain_events().collect::<Vec<_>>()))
        })
    };
    assert_eq!(run(), run());
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_frame_can_be_prepared_without_changing_the_simulation() {
    session_run(|session| {
        let first = session.frame()?;
        assert!(!first.scene.draws.is_empty());
        session.step(30)?;
        let before = session.state();
        let frame = session.frame()?;
        assert_eq!(frame.updates, 30);
        assert!(!frame.scene.draws.is_empty());
        assert_eq!(session.state(), before, "preparing a frame is read-only for the simulation state");
        Ok(())
    });
}

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn resized_frames_keep_the_new_aspect_without_an_update() {
    for initial_updates in [0, 1] {
        session_run(|session| {
            session.step(initial_updates)?;
            let before = session.frame()?.scene.camera.projection;
            session.command(Command::Menu(MenuCommand::Resolution(2))).expect("resize");
            for _ in 0..2 {
                let frame = session.frame()?;
                assert_eq!(frame.scene.camera.projection[5], before[5]);
                assert_eq!(frame.scene.camera.projection[0], before[5] / 1.25);
            }
            session.step(1)?;
            let frame = session.frame()?;
            assert_eq!(frame.scene.camera.projection[0], frame.scene.camera.projection[5] / 1.25);
            Ok(())
        });
    }
}

/// Hair and garments stay on the body through forced actions that put the actor somewhere else in one update, with and
/// without the smoothing layer. The game only changes place between matching poses; a forced action does not, and must not
/// leave the dress stranded where the actor had stood (a long streak across the room) or slide her through it.
#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn a_forced_relocation_leaves_garments_and_hair_on_the_body() {
    // Reach is in world units, so the hair bound is relative to its reach at the first update: the scale of the head
    // is not the test's business. A streak across the room is many times that.
    const CLOTH: f32 = 100.0;
    const HAIR_FACTOR: f32 = 3.0;
    for smooth in [true, false] {
        session_run(|session| {
            session.command(Command::SetOption(Setting::SmoothTransitions(smooth))).expect("smoothing");
            session.step(1)?;
            let initial_hair = session.state().reach.hair;
            assert!(initial_hair > 0.0, "the hair has a reach at the first update");
            let hair = initial_hair * HAIR_FACTOR;
            session.step(599)?;
            let before = session.state().reach;
            assert!(
                before.cloth < CLOTH && before.hair < hair,
                "natural play, smooth {smooth}: {before:?} (hair bound {hair})"
            );
            session.command(Command::SetAutonomy(false)).expect("autonomy off");
            for clip in ["sleep", "doorOut00", "chairRideOn00", "tvDown00", "furo00", "stand"] {
                session
                    .command(Command::PlayClip { clip: clip.into(), duration_ms: 1500, timing: Timing::Now })
                    .expect("clip");
                for tick in 1..=60 {
                    session.step(1)?;
                    let state = session.state();
                    assert!(
                        state.reach.cloth < CLOTH && state.reach.hair < hair,
                        "smooth {smooth}: {clip} tick {tick} (action {:?} at {:?}): {:?}",
                        state.action,
                        state.position,
                        state.reach,
                    );
                }
            }
            Ok(())
        });
    }
}
