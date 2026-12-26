//! JSON views of the session's typed values (the runtime has no serde; the wire shape is this adapter's).
use openosaka_runtime::session::{
    ActionInfo, ActionKind, Canvas, Declaration, Event, EventKind, FaceInfo, FactValue, ItemInfo, ModReport, Offer,
    OfferPhase, Options, Physics, PickReport, RuleFacts, StageReport, StageState, Verdict, WorldState,
};
use serde_json::{Map, Value, json};

fn canvas(canvas: Canvas) -> &'static str {
    match canvas {
        Canvas::Small => "small",
        Canvas::Medium => "medium",
        Canvas::Big => "big",
    }
}

fn offer(offer: &Offer) -> Value {
    let phase = match offer.phase {
        OfferPhase::Waiting => "Waiting",
        OfferPhase::Expired => "Expired",
        OfferPhase::Paying => "Paying",
        OfferPhase::Closing => "Closing",
    };
    json!({ "item": offer.item, "price": offer.price, "ending_offer": offer.ending, "phase": phase })
}

/// The physics and transition summary: per-garment reach, the presented body's distance from the authoritative one,
/// the hair (the free guides in the head's frame), penetration, and the collider world's counters and cost.
pub(super) fn physics(physics: &Physics) -> Value {
    let mut value = json!({
        "cloth": physics.cloth.iter().map(|piece| json!({ "reach": piece.reach, "pinned": piece.pinned, "loose": piece.loose })).collect::<Vec<_>>(),
        "body_deviation": { "mean": physics.body.mean, "max": physics.body.max },
        "hair": { "guides": physics.hair.guides },
    });
    {
        let penetration = |found: Option<openosaka_runtime::session::Penetration>| {
            found.map_or(
                Value::Null,
                |found| json!({ "environment": found.environment, "body": found.body, "points": found.points, "stray": found.stray }),
            )
        };
        value["hair"]["penetration"] = penetration(physics.hair.penetration);
        for (piece, entry) in physics.cloth.iter().zip(value["cloth"].as_array_mut().into_iter().flatten()) {
            entry["penetration"] = penetration(piece.penetration);
            entry["cost"] = piece.cost.map_or(Value::Null, |cost| {
                json!({
                    "updates": cost.updates,
                    "mean_microseconds": cost.nanos as f64 / cost.updates.max(1) as f64 / 1000.0,
                    "loose": cost.loose,
                    "shapes": cost.shapes,
                    "volumes": cost.volumes,
                })
            });
        }
        value["skipped"] = json!(physics.skipped);
        value["volumes"] = json!(physics.volumes);
        value["secondary"] = physics.secondary.map_or(Value::Null, |stats| {
            json!({
                "pushed": stats.pushed,
                "dropped": stats.dropped,
                "intruded": stats.intruded,
                "carried": stats.carried,
                "updates": stats.updates,
                "mean_microseconds": stats.nanos as f64 / stats.updates.max(1) as f64 / 1000.0,
            })
        });
    }
    value
}

/// Runtime presentation options as reported by the debug tools.
pub(super) fn options(options: &Options) -> Value {
    json!({
        "smooth_transitions": options.smooth_transitions,
        "smooth_lighting": options.smooth_lighting,
        "smooth_camera": options.smooth_camera,
        "secondary_physics": options.secondary_physics,
        "hirahira": options.hirahira,
        "automatic_camera": options.automatic_camera,
        "window_clip": options.clip,
        "canvas": canvas(options.canvas),
    })
}

pub(super) fn state(state: &WorldState) -> Value {
    let options = options(&state.options);
    json!({
        "updates": state.updates,
        "clock": {
            "seconds": state.clock.seconds,
            "time": format!("{:02}:{:02}", state.clock.hour(), state.clock.minute()),
            "ratio": state.clock.ratio,
        },
        "speed": state.speed,
        "paused": state.paused,
        "autonomous": state.autonomous,
        "money": state.money,
        "action": state.action,
        "queue": state.queue,
        "position": state.position,
        "heading": state.heading,
        "reach": { "cloth": state.reach.cloth, "hair": state.reach.hair },
        "clothing": state.clothing,
        "sleeping": state.sleeping,
        "needs": { "need_50": state.needs.sleepiness, "need_54": state.needs.hunger, "need_58": state.needs.restlessness },
        "items": state.items,
        "worn": state.worn,
        "completion_percent": state.completion_percent,
        "offer": state.offer.as_ref().map(offer),
        "ending": state.ending.map(|phase| format!("{phase:?}")),
        "options": options,
        "rng": state.rng,
        "pose_digest": format!("{:016x}", state.pose_digest),
        "seed": state.seed,
    })
}

/// What `world_state` adds to [`state`] to tell what the actor does and what the rules read: her script, her face and
/// the facts. A trace line leaves them out.
pub(super) fn actor(state: &mut Value, snapshot: &WorldState, facts: &RuleFacts) {
    state["script"] = json!(snapshot.script);
    state["reaction"] = json!(snapshot.reaction);
    state["waiting_reactions"] = json!(snapshot.waiting_reactions);
    state["ambiences"] = json!(snapshot.ambiences);
    state["winds"] = json!(snapshot.winds);
    state["speech"] = json!(snapshot.speech);
    state["room_light"] = json!(snapshot.room_light);
    state["screen_effect"] = snapshot
        .screen_effect
        .as_ref()
        .map_or(Value::Null, |effect| json!({ "name": effect.name, "fade": effect.fade }));
    state["counters"] = json!(snapshot.counters.iter().copied().collect::<std::collections::BTreeMap<_, _>>());
    state["face"] = snapshot.face.as_ref().map_or(Value::Null, |face| {
        let mut value = json!({ "slot": face.slot });
        if let Some(name) = &face.name {
            value["name"] = json!(name);
        }
        value
    });
    let mut values: Map<String, Value> = facts
        .values
        .iter()
        .map(|&(name, value)| {
            let value = match value {
                FactValue::Number(number) => json!(number),
                FactValue::Boolean(boolean) => json!(boolean),
            };
            (name.to_owned(), value)
        })
        .collect();
    values.insert(
        "repetition".to_owned(),
        Value::Object(facts.repetition.iter().map(|(key, value)| (key.clone(), json!(value))).collect()),
    );
    state["facts"] = Value::Object(values);
}

/// The mods of a world: those it runs, and why each other one was left out.
pub(super) fn mods(report: &ModReport<'_>) -> Value {
    let applied: Value = report.applied.iter().map(|info| json!({ "id": info.id, "version": info.version })).collect();
    json!({ "applied": applied, "ignored": report.ignored })
}

/// A pick of the rules: what each stage and record answered. A candidate's `share` is its weight over the sum of the
/// candidates' weights in a stage that draws.
pub(super) fn pick(pick: &PickReport) -> Value {
    json!({
        "update": pick.update,
        "choice": pick.choice,
        "picked": (!pick.picked.is_empty()).then_some(&pick.picked),
        "stages": pick.stages.iter().map(stage).collect::<Value>(),
    })
}

/// A JSON object naming a prototype; the mods that touched it, when any did.
fn declared(kind: &str, declaration: &Declaration) -> Value {
    let mut value = json!({ kind: declaration.name });
    if !declaration.mods.is_empty() {
        value["mods"] = json!(declaration.mods);
    }
    value
}

fn stage(stage: &StageReport) -> Value {
    let total: i64 = stage
        .records
        .iter()
        .filter_map(|record| match record.verdict {
            Verdict::Candidate { weight } => Some(i64::from(weight.max(0))),
            _ => None,
        })
        .sum();
    let records = stage.records.iter().map(|record| {
        let mut value = declared("record", &record.declaration);
        match &record.choice {
            Some(choice) => value["choice"] = json!(choice),
            None => value["key"] = json!(record.key),
        }
        if let Some(from) = &record.from {
            value["from"] = json!(from);
        }
        value["verdict"] = json!(match record.verdict {
            Verdict::Candidate { .. } => "candidate",
            Verdict::WhenFalse => "when_false",
            Verdict::OtherLayer => "other_layer",
            Verdict::OtherKey => "other_key",
            Verdict::NotReached => "not_reached",
        });
        if let Verdict::Candidate { weight } = record.verdict {
            value["weight"] = json!(weight);
            if stage.draws && total > 0 {
                value["share"] = json!((f64::from(weight.max(0)) / total as f64 * 10_000.0).round() / 10_000.0);
            }
        }
        value
    });
    let mut value = declared("stage", &stage.declaration);
    value["state"] = json!(match stage.state {
        StageState::Used => "used",
        StageState::WhenFalse => "when_false",
        StageState::NotReached => "not_reached",
    });
    value["records"] = records.collect();
    value
}

pub(super) fn event(event: &Event) -> Value {
    let (kind, detail) = match &event.kind {
        EventKind::Audio(audio) => ("audio", json!(format!("{audio:?}"))),
        EventKind::ModSound { binding, member } => ("mod_sound", json!({ "binding": binding, "member": member })),
        EventKind::ActionStarted(name) => ("action_started", json!(name.as_str())),
        EventKind::ShopOpened { item, price } => ("shop_opened", json!({ "item": item, "price": price })),
        EventKind::Purchased { item, price } => ("purchased", json!({ "item": item, "price": price })),
        EventKind::ShopClosed => ("shop_closed", Value::Null),
        EventKind::ItemGained(key) => ("item_gained", json!(key)),
        EventKind::ItemLost(key) => ("item_lost", json!(key)),
        EventKind::MoneyChanged { from, to } => ("money_changed", json!({ "from": from, "to": to })),
        EventKind::EndingStarted => ("ending_started", Value::Null),
        EventKind::EndingFinished => ("ending_finished", Value::Null),
        other => ("other", json!(format!("{other:?}"))),
    };
    json!({ "update": event.update, "kind": kind, "detail": detail })
}

/// A rectangle given as fractions `[left, top, right, bottom]` of a frame, as `[x, y, width, height]` in its pixels,
/// cut to the frame.
pub(super) fn pixels([left, top, right, bottom]: [f32; 4], (width, height): (u32, u32)) -> [u32; 4] {
    // Saturating float to integer: a point off the frame lands on its edge.
    let at = |fraction: f32, size: u32| ((fraction * size as f32).max(0.0) as u32).min(size);
    let (x, y) = (at(left, width), at(top, height));
    [x, y, at(right, width).saturating_sub(x), at(bottom, height).saturating_sub(y)]
}

pub(super) fn actions(actions: &[ActionInfo], clips_only: bool) -> Value {
    let rows = actions
        .iter()
        .filter(|action| !clips_only || matches!(action.kind, ActionKind::Clip | ActionKind::Wrapper))
        .map(|action| {
            let kind = match action.kind {
                ActionKind::Clip => "clip",
                ActionKind::Walk => "walk",
                ActionKind::Wrapper => "wrapper",
                ActionKind::Wait => "wait",
                ActionKind::Fade => "fade",
                ActionKind::Callback => "callback",
            };
            json!({ "name": action.name, "kind": kind, "group": action.group })
        })
        .collect::<Vec<_>>();
    json!(rows)
}

pub(super) fn faces(faces: &[FaceInfo<'_>]) -> Value {
    faces.iter().map(|face| json!({ "slot": face.slot, "name": face.name })).collect()
}

pub(super) fn items(items: &[ItemInfo]) -> Value {
    let rows = items
        .iter()
        .map(|item| {
            json!({
                "key": item.key,
                "label": item.label,
                "price": item.price,
                "wearable": item.wearable,
                "clothing": item.clothing,
                "ending": item.ending,
            })
        })
        .collect::<Vec<_>>();
    json!(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_and_action_names_are_stable_in_the_debug_protocol() {
        for (phase, expected) in [
            (OfferPhase::Waiting, "Waiting"),
            (OfferPhase::Expired, "Expired"),
            (OfferPhase::Paying, "Paying"),
            (OfferPhase::Closing, "Closing"),
        ] {
            let value = offer(&Offer { item: "item".into(), price: 10, ending: false, phase });
            assert_eq!(value["phase"], expected);
        }
        for (kind, expected) in [
            (ActionKind::Clip, "clip"),
            (ActionKind::Walk, "walk"),
            (ActionKind::Wrapper, "wrapper"),
            (ActionKind::Wait, "wait"),
            (ActionKind::Fade, "fade"),
            (ActionKind::Callback, "callback"),
        ] {
            let value = actions(&[ActionInfo { name: "action", kind, group: "group" }], false);
            assert_eq!(value[0]["kind"], expected);
        }
    }
}
