use openosaka_content::save::{ItemKey, SavedItem};
use openosaka_sim::Rng;
use openosaka_sim::action::{Command, Params};
use openosaka_sim::actor::ActorState;
use openosaka_sim::callbacks::{self, CallbackAction, CallbackEvent, CallbackKind, FadeAction};
use openosaka_sim::controller::{Action, Controller};
use openosaka_sim::layer::Layers;
use openosaka_sim::predicate::command_predicate;
use openosaka_sim::registry;
use openosaka_sim::simulation::Brain;

use crate::support::{synthetic, tables};

/// The items of a save of the built-in rules.
fn from_save(items: &[SavedItem<'_>]) -> openosaka_sim::simulation::Items<'static> {
    openosaka_sim::items::from_save(&tables(), items)
}

fn tokens(values: &[&str]) -> Params {
    Params::copy_of(values).unwrap()
}

fn saved(key: &'static [u8], status: u32) -> SavedItem<'static> {
    SavedItem { key: ItemKey::Ansi(key), status }
}

/// The synthetic store and model the registry builds on.
fn content() -> (synthetic::Store, openosaka_content::ModelAsset) {
    (synthetic::world_store(), synthetic::osaka_model())
}

#[test]
fn registry_inserts_fade_and_six_callbacks_between_wait_and_stand() {
    let actions: Vec<&str> = tables().base_entries().iter().map(|entry| entry.action).collect();
    assert_eq!(
        &actions[..9],
        &["wait", "fadeColor", "changeAcce", "changeCloth", "roomOut", "eaten", "japanet", "ending", "stand"]
    );
}

#[test]
fn fade_set_needs_seven_tokens_and_is_not_applied_when_short() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut fade = FadeAction::new();
    fade.set(&tokens(&["0", "0", "0", "1", "1", "1", "4"]), &mut actor).unwrap();
    assert!(fade.update(0.12, false, 1.0, &mut actor).unwrap(), "elapsed 2 of 4 keeps running");
    assert_eq!(actor.fade_color, Some([0.5, 0.5, 0.5, 1.0]));
    assert_eq!(fade.words()[0], 2.0f32.to_bits());
    fade.set(&tokens(&["9", "9", "9", "9", "9", "9"]), &mut actor).unwrap();
    assert_eq!(fade.words()[0], 2.0f32.to_bits(), "a short set leaves elapsed untouched");
    assert!(!fade.update(0.12, false, 1.0, &mut actor).unwrap(), "elapsed reaches the duration and finishes");
    assert_eq!(actor.fade_color, Some([1.0, 1.0, 1.0, 1.0]), "short set kept the seven-token colors");
}

#[test]
fn fade_lifecycle_set_update_finish_boundaries() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut fade = FadeAction::new();
    fade.set(&tokens(&["0", "0", "0", "1", "1", "1", "2"]), &mut actor).unwrap();
    assert_eq!(actor.fade_color, None, "set stores the fade without writing the renderer output");
    fade.prepare(false, &mut actor);
    assert_eq!(actor.fade_color, None, "prepare is a no-op");
    assert!(fade.update(0.06, false, 1.0, &mut actor).unwrap(), "elapsed 1 of 2 is running");
    assert_eq!(actor.fade_color, Some([0.5, 0.5, 0.5, 1.0]));
    fade.finish(false, &mut actor);
    assert_eq!(actor.fade_color, Some([0.5, 0.5, 0.5, 1.0]), "finish is a no-op");
    assert!(!fade.update(0.06, false, 1.0, &mut actor).unwrap(), "elapsed 2 finishes");
    assert_eq!(actor.fade_color, Some([1.0, 1.0, 1.0, 1.0]));
}

#[test]
fn fade_negative_elapsed_clamps_to_start_and_finishes() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut fade = FadeAction::new();
    fade.set(&tokens(&["0", "0", "0", "1", "1", "1", "2"]), &mut actor).unwrap();
    assert!(!fade.update(-0.06, false, 1.0, &mut actor).unwrap());
    assert_eq!(fade.words()[0], 0.0f32.to_bits());
    assert_eq!(actor.fade_color, Some([0.0, 0.0, 0.0, 1.0]));
}

/// The original divides by the duration with no guard; a mod's instant fade must not draw a color that is not a number.
#[test]
fn an_instant_fade_shows_its_end_color_and_a_short_set_alone_writes_none() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut fade = FadeAction::new();
    fade.set(&tokens(&["0", "0", "0"]), &mut actor).unwrap();
    assert!(!fade.update(0.06, false, 1.0, &mut actor).unwrap());
    assert_eq!(actor.fade_color, None, "a short set changes nothing");
    for duration in ["0", "0.5"] {
        fade.set(&tokens(&["1", "1", "1", "0", "0.5", "1", duration]), &mut actor).unwrap();
        assert!(!fade.update(0.06, false, 1.0, &mut actor).unwrap(), "{duration}");
        assert_eq!(actor.fade_color, Some([0.0, 0.5, 1.0, 1.0]), "{duration}");
    }
}

#[test]
fn callback_set_queues_each_call_and_update_finishes_at_once() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut callback = CallbackAction::new(CallbackKind::Japanet);
    callback.set(&Params::NONE, &mut actor).unwrap();
    callback.set(&tokens(&["x"]), &mut actor).unwrap();
    assert_eq!(
        actor.callbacks,
        vec![
            CallbackEvent::Call { kind: CallbackKind::Japanet, params: Params::NONE },
            CallbackEvent::Call { kind: CallbackKind::Japanet, params: tokens(&["x"]) },
        ]
    );
    callback.prepare(false, &mut actor);
    assert!(!callback.update(0.06, false, 1.0, &mut actor).unwrap(), "update returns false: finished");
    callback.finish(false, &mut actor);
    assert_eq!(actor.callbacks.len(), 2, "prepare, update and finish queue nothing");
}

#[test]
fn controller_consumes_japanet_and_finishes_it_in_the_same_update() {
    let (store, model) = content();
    let mut built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    let mut controller = Controller::default();
    assert!(controller.push(&Command { name: "japanet".into(), params: Params::NONE }, &built.objects));
    let mut predicate = |state: &ActorState<'_>, context: &str, command: &Command| {
        command_predicate(state, context, command, false, &[], std::iter::empty())
    };
    controller.update(0.0, &mut built.objects, &mut actor, &mut predicate).unwrap();
    assert_eq!(actor.callbacks, vec![CallbackEvent::Call { kind: CallbackKind::Japanet, params: Params::NONE }]);
    assert_eq!(controller.current(), None);
    assert_eq!(controller.deferred().map(|index| built.objects.name(index)), Some("japanet"));
}

#[test]
fn japanet_and_ending_set_their_actor_bytes_independently() {
    let mut brain = Brain::new();
    callbacks::japanet(&mut brain);
    assert!(brain.shop_shown);
    assert!(!brain.ending_started);
    callbacks::ending(&mut brain);
    assert!(brain.ending_started);
}

#[test]
fn eaten_clears_only_the_named_receiver_status() {
    let save = [saved(b"haibane", 1), saved(b"bodyVac", 1), saved(b"clothPink", 1)];
    let mut items = from_save(&save);
    assert!(items.active("haibane") && items.active("bodyVac"));
    callbacks::eaten(&mut items, &Params::NONE);
    assert!(items.active("haibane"), "no token does nothing");
    callbacks::eaten(&mut items, &tokens(&["unknownKey"]));
    assert!(items.active("haibane"), "an absent key does nothing");
    callbacks::eaten(&mut items, &tokens(&["haibane", "ignored"]));
    assert!(!items.active("haibane"));
    assert!(items.active("clothPink"));
    // bodyVac is class 004e550c: `vt+14(0)` leaves +29 (written only by `vt+1c(true)`), so +20 stays true.
    callbacks::eaten(&mut items, &tokens(&["bodyVac"]));
    let body_vac = items.candidates.iter().find(|candidate| candidate.key == "bodyVac").unwrap();
    assert!(!body_vac.owned);
    assert!(body_vac.present);
}

#[test]
fn room_out_sets_the_model_gate_or_moves_the_instance_out_of_the_room() {
    let (store, model) = content();
    let built = registry::build(&tables(), &store, &model, &[], Layers::ORIGINAL).unwrap();
    let mut actor = ActorState::cold_start(built.construction_pose);
    callbacks::room_out(&mut actor, &Params::NONE);
    assert_eq!(
        (actor.room_flag, actor.instance[..3].to_vec()),
        (None, vec![200.0, 0.0, 200.0]),
        "no token does nothing"
    );
    callbacks::room_out(&mut actor, &tokens(&["in"]));
    assert_eq!(actor.room_flag, Some(1.0));
    callbacks::room_out(&mut actor, &tokens(&["out"]));
    assert_eq!(actor.room_flag, Some(0.0));
    callbacks::room_out(&mut actor, &tokens(&["hall"]));
    assert_eq!(actor.instance[..3], [0.0, -2000.0, -2000.0]);
    assert_eq!(actor.room_flag, Some(0.0), "the reset arm leaves the gate");
}

fn worn<'a>(items: &openosaka_sim::simulation::Items<'a>) -> Vec<&'a str> {
    items.candidates.iter().zip(&items.worn).filter(|(_, worn)| **worn).map(|(candidate, _)| candidate.key).collect()
}

/// Without `select`: active accessories are unworn first (inactive ones keep their state), then
/// one draw wears `chiyoMimi` only when `r·k < 0.1` (draw 3276 below, 3277 not).
#[test]
fn change_acce_without_select_unwears_active_and_draws_chiyo_mimi_once() {
    for (seed, expected) in [(11_026, vec!["chiyoMimi", "witchCap"]), (31_095, vec!["witchCap"])] {
        let mut items = from_save(&[saved(b"chiyoMimi", 1), saved(b"kumaMimi", 1), saved(b"witchCap", 0)]);
        items.set_worn("kumaMimi", true);
        items.set_worn("witchCap", true);
        let mut rng = Rng::new(seed);
        callbacks::change_acce(&tables(), &mut items, &Params::NONE, &mut rng);
        assert_eq!(worn(&items), expected, "seed {seed}");
        let mut one = Rng::new(seed);
        one.next_u15();
        assert_eq!(rng.state(), one.state(), "seed {seed} draw count");
        assert_eq!(items.chiyo_mimi().unwrap().v2c, expected.contains(&"chiyoMimi"), "seed {seed}");
    }
}

/// With `select` and active haibane, haibaneRing (bucket 4), kumaMimi, nekoMimi (bucket 1) and
/// mugiwaraCap (bucket 0): total 5, set chance 2/5, bucket chances (n/5)·1.5. The constructor-owned
/// `nenekoCap` is explicitly cleared in this sparse save.
#[test]
fn change_acce_select_wears_sets_and_bucket_picks_in_draw_order() {
    let active = [
        saved(b"haibane", 1),
        saved(b"haibaneRing", 1),
        saved(b"kumaMimi", 1),
        saved(b"nekoMimi", 1),
        saved(b"mugiwaraCap", 1),
        saved(b"nenekoCap", 0),
    ];
    // Seed 4 draws 51 (set worn, bucket 0 disabled), 17945 (< 0.6), 27159 % 2 = 1 (nekoMimi).
    // Seed 4009 draws 13130 (0.4007, set fails), 8160 (< 0.3) and 7853 % 1 for mugiwaraCap,
    // 3269 (< 0.6) and 6768 % 2 = 0 for kumaMimi.
    for (seed, draws, expected) in
        [(4, 3, vec!["haibane", "haibaneRing", "nekoMimi"]), (4009, 5, vec!["kumaMimi", "mugiwaraCap"])]
    {
        let mut items = from_save(&active);
        let mut rng = Rng::new(seed);
        callbacks::change_acce(&tables(), &mut items, &tokens(&["select"]), &mut rng);
        assert_eq!(worn(&items), expected, "seed {seed}");
        let mut consumed = Rng::new(seed);
        (0..draws).for_each(|_| {
            consumed.next_u15();
        });
        assert_eq!(rng.state(), consumed.state(), "seed {seed} draw count");
    }
}

#[test]
fn every_accessory_receiver_has_a_bucket() {
    let tables = tables();
    for (key, class, _) in tables.receivers() {
        assert_eq!(
            *class == openosaka_sim::items::ItemKind::Accessory,
            tables.accessory_bucket(key).is_some(),
            "{key}"
        );
    }
}

#[test]
fn change_cloth_draws_once_only_when_no_eligible_name_matches() {
    // Ordinary mode keeps names whose argument7 flag is 0: clothTrainingA (wardrobe 8), swim (17).
    // Clear constructor-owned defaults so the roster is exactly these two active entries.
    let items =
        from_save(&[saved(b"clothTrainingA", 1), saved(b"swim", 1), saved(b"clothDefault", 0), saved(b"clothPink", 0)]);
    let mut expected = Rng::new(4242);
    let rank = u32::from(expected.next_u15()) % 2;
    let mut rng = Rng::new(4242);
    let worn = callbacks::change_cloth(&tables(), &items, false, &Params::NONE, &mut rng);
    assert_eq!(worn, if rank == 0 { "clothTrainingA" } else { "swim" });
    assert_eq!(rng.state(), expected.state(), "exactly one draw without tokens");

    let mut rng = Rng::new(4242);
    assert_eq!(callbacks::change_cloth(&tables(), &items, false, &tokens(&["swim"]), &mut rng), "swim");
    assert_eq!(rng.state(), 4242, "a matching eligible name draws nothing");

    let mut rng = Rng::new(4242);
    callbacks::change_cloth(&tables(), &items, false, &tokens(&["clothDefault"]), &mut rng);
    assert_eq!(rng.state(), expected.state(), "an inactive name is unmatched and draws once");

    // clothPink has argument7 flag 1, so it is ineligible in ordinary mode. Clear constructor-owned
    // clothDefault too, leaving no eligible item so selection falls back without a draw.
    let mut rng = Rng::new(4242);
    let pink = from_save(&[saved(b"clothDefault", 0), saved(b"clothPink", 1)]);
    assert_eq!(callbacks::change_cloth(&tables(), &pink, false, &tokens(&["clothPink"]), &mut rng), "clothDefault");
    assert_eq!(rng.state(), 4242);
}

#[test]
fn change_cloth_reads_pajama_as_pajama_orange_and_empty_wardrobe_selects_default() {
    let items = from_save(&[saved(b"pajamaOrange", 1), saved(b"clothPink", 1)]);
    let mut rng = Rng::new(7);
    assert_eq!(callbacks::change_cloth(&tables(), &items, false, &tokens(&["pajama"]), &mut rng), "pajamaOrange");
    assert_eq!(rng.state(), 7);

    // Clear constructor-owned pink; clothDefault remains the constructor-owned empty fallback.
    let empty_wardrobe = from_save(&[saved(b"clothPink", 0)]);
    let mut rng = Rng::new(9);
    assert_eq!(
        callbacks::change_cloth(&tables(), &empty_wardrobe, true, &tokens(&["clothPink"]), &mut rng),
        "clothDefault"
    );
    assert_eq!(rng.state(), 9, "the empty fallback draws nothing");
}

#[test]
fn change_cloth_hirahira_excludes_default_and_draws_once_over_the_rest() {
    let items = from_save(&[saved(b"clothDefault", 1), saved(b"clothPink", 1)]);
    let mut rng = Rng::new(11);
    assert_eq!(callbacks::change_cloth(&tables(), &items, true, &Params::NONE, &mut rng), "clothPink");
    let mut expected = Rng::new(11);
    expected.next_u15();
    assert_eq!(rng.state(), expected.state());
}
