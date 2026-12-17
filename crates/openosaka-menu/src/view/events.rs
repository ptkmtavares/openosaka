//! Maps model-independent view events to caller-owned tweens.
use crate::{motion::Tweens, tokens};
use egui::Id;
use std::time::{Duration, Instant};

/// Animation-triggering events translated from the menu model by the page.
#[derive(Clone, Copy)]
pub(crate) enum Event {
    /// Chosen option animation.
    Stamp(Id),
    /// Live-applied fact animation.
    Applied(Id),
    /// Pending ticket flight and bump. The id identifies the ticket.
    Queued(Id),
    /// Toast entrance. The id identifies the toast.
    Toast(Id),
    /// Moved mod row.
    RowFlash(Id),
}

/// Stable ids of the individual animations belonging to an event target.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// Option stamp.
    Stamp,
    /// Applied fact ring.
    Applied,
    /// Pending ticket flight.
    Fly,
    /// Pending ticket bump, or reduced-motion outline.
    Bump,
    /// Toast entrance.
    ToastIn,
    /// Mod row flash, or reduced-motion outline.
    RowFlash,
}
/// Returns the tween id for a target and animation part.
pub(crate) fn tween_id(target: Id, part: Part) -> Id {
    match part {
        Part::Stamp => target.with("stamp"),
        Part::Applied => target.with("applied"),
        Part::Fly => target.with("fly"),
        Part::Bump => target.with("bump"),
        Part::ToastIn => target.with("toast-in"),
        Part::RowFlash => target.with("row-flash"),
    }
}
/// Starts the animations of `events`. Reduced motion keeps only the ticket and row outlines.
pub(crate) fn start(tweens: &mut Tweens, events: &[Event], now: Instant, reduced: bool) {
    for event in events {
        match *event {
            Event::Stamp(id) if !reduced => tweens.start(tween_id(id, Part::Stamp), tokens::STAMP, now),
            Event::Applied(id) if !reduced => tweens.start(tween_id(id, Part::Applied), tokens::APPLIED, now),
            Event::Queued(id) => {
                if !reduced {
                    tweens.start(tween_id(id, Part::Fly), tokens::FLY, now);
                }
                let delay = if reduced { 0 } else { tokens::FLY.ms };
                tweens.start(tween_id(id, Part::Bump), tokens::BUMP, now + Duration::from_millis(u64::from(delay)));
            }
            Event::Toast(id) if !reduced => tweens.start(tween_id(id, Part::ToastIn), tokens::TOAST_IN, now),
            Event::RowFlash(id) => tweens.start(tween_id(id, Part::RowFlash), tokens::ROW_FLASH, now),
            Event::Stamp(_) | Event::Applied(_) | Event::Toast(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_ticket_bumps_when_its_flight_lands() {
        let now = Instant::now();
        let id = Id::unique("target");
        let mut tweens = Tweens::default();
        start(&mut tweens, &[Event::Queued(id)], now, false);
        assert!(tweens.value(tween_id(id, Part::Fly), now).is_some());
        assert_eq!(tweens.value(tween_id(id, Part::Bump), now), Some(0.0));
        assert!(tweens.value(tween_id(id, Part::Bump), now + Duration::from_millis(521)).is_some());
    }
    #[test]
    fn reduced_motion_keeps_only_the_outlines() {
        let now = Instant::now();
        let id = Id::unique("target");
        let mut tweens = Tweens::default();
        start(&mut tweens, &[Event::Stamp(id), Event::Queued(id), Event::Toast(id), Event::RowFlash(id)], now, true);
        assert_eq!(tweens.value(tween_id(id, Part::Stamp), now), None);
        assert_eq!(tweens.value(tween_id(id, Part::Fly), now), None);
        assert_eq!(tweens.value(tween_id(id, Part::ToastIn), now), None);
        assert!(tweens.value(tween_id(id, Part::Bump), now).is_some(), "the ticket keeps its outline");
        assert!(tweens.value(tween_id(id, Part::RowFlash), now).is_some(), "the moved row keeps its outline");
    }
}
