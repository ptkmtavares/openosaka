//! JSON views of the session's typed values (the runtime has no serde; the wire shape is this adapter's).
use openosaka_runtime::session::{
    ActionInfo, ActionKind, Canvas, Event, EventKind, ItemInfo, Offer, Physics, WorldState,
};
use serde_json::{Value, json};

fn canvas(canvas: Canvas) -> &'static str {
    match canvas {
        Canvas::Small => "small",
        Canvas::Medium => "medium",
        Canvas::Big => "big",
    }
}

fn offer(offer: &Offer) -> Value {
    json!({ "item": offer.item, "price": offer.price, "ending_offer": offer.ending, "phase": format!("{:?}", offer.phase) })
}

/// The physics and transition summary: per-garment reach, the presented body's distance from the authoritative one,
/// the hair (the free guides in the head's frame) and, with `modern-physics` and `secondary_physics` on, how far the
/// hair and each garment are inside the room and the body shapes, and the collider world's counters and cost.
pub(super) fn physics(physics: &Physics) -> Value {
    #[cfg_attr(
        not(feature = "modern-physics"),
        expect(unused_mut, reason = "the secondary-physics views are added only with modern-physics")
    )]
    let mut value = json!({
        "cloth": physics.cloth.iter().map(|piece| json!({ "reach": piece.reach, "pinned": piece.pinned, "loose": piece.loose })).collect::<Vec<_>>(),
        "body_deviation": { "mean": physics.body.mean, "max": physics.body.max },
        "hair": { "guides": physics.hair.guides },
    });
    #[cfg(feature = "modern-physics")]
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

pub(super) fn state(state: &WorldState) -> Value {
    let options = &state.options;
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
        "needs": { "need_50": state.needs.f50, "need_54": state.needs.f54, "need_58": state.needs.f58 },
        "items": state.items,
        "worn": state.worn,
        "completion_percent": state.completion_percent,
        "offer": state.offer.as_ref().map(offer),
        "ending": state.ending.map(|phase| format!("{phase:?}")),
        "options": {
            "smooth_transitions": options.smooth_transitions,
            "smooth_lighting": options.smooth_lighting,
            "secondary_physics": options.secondary_physics,
            "hirahira": options.hirahira,
            "window_clip": options.clip,
            "canvas": canvas(options.canvas),
        },
        "rng": state.rng,
        "pose_digest": format!("{:016x}", state.pose_digest),
        "seed": state.seed,
    })
}

pub(super) fn event(event: &Event) -> Value {
    let (kind, detail) = match &event.kind {
        EventKind::Audio(audio) => ("audio", json!(format!("{audio:?}"))),
        EventKind::ActionStarted(name) => ("action_started", json!(name)),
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

pub(super) fn actions(actions: &[ActionInfo], clips_only: bool) -> Value {
    let rows = actions
        .iter()
        .filter(|action| !clips_only || matches!(action.kind, ActionKind::Clip | ActionKind::Wrapper))
        .map(|action| json!({ "name": action.name, "kind": format!("{:?}", action.kind).to_lowercase(), "group": action.group }))
        .collect::<Vec<_>>();
    json!(rows)
}

pub(super) fn items(items: &[ItemInfo]) -> Value {
    let rows = items
        .iter()
        .map(|item| json!({ "key": item.key, "price": item.price, "wearable": item.wearable, "ending": item.ending }))
        .collect::<Vec<_>>();
    json!(rows)
}
