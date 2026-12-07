//! Touch contacts are resolved before they reach the camera or the shop.

use winit::event::TouchPhase;

/// A contact's first and most recent physical positions.
#[derive(Clone, Copy)]
struct Contact {
    id: u64,
    start: (f64, f64),
    position: (f64, f64),
}

/// The result of one touch event, in surface pixels and source wheel units.
#[derive(Default)]
pub(super) struct Gesture {
    pub motion: Option<(f64, f64)>,
    pub zoom: f64,
    pub tap: Option<((f64, f64), (f64, f64))>,
    pub hold: Option<bool>,
}

/// Touch gesture state. Once a second contact arrives neither contact can become a tap or drag.
#[derive(Default)]
pub(super) struct Touches {
    contacts: [Option<Contact>; 16],
    dragging: bool,
    multi: bool,
}

impl Touches {
    pub(super) fn active(&self) -> bool {
        self.contacts.iter().any(Option::is_some)
    }

    pub(super) fn cancel(&mut self) {
        *self = Self::default();
    }

    pub(super) fn event(&mut self, id: u64, phase: TouchPhase, position: (f64, f64), scale: f64) -> Gesture {
        let mut result = Gesture::default();
        match phase {
            TouchPhase::Started => {
                if let Some(contact) = self.contacts.iter_mut().flatten().find(|contact| contact.id == id) {
                    *contact = Contact { id, start: position, position };
                    if self.dragging {
                        self.dragging = false;
                        result.hold = Some(false);
                    }
                } else {
                    if let Some(slot) = self.contacts.iter_mut().find(|contact| contact.is_none()) {
                        *slot = Some(Contact { id, start: position, position });
                    } else {
                        self.multi = true;
                    }
                    if self.contacts.iter().flatten().count() > 1 {
                        self.multi = true;
                    }
                    if self.multi && self.dragging {
                        self.dragging = false;
                        result.hold = Some(false);
                    }
                }
            }
            TouchPhase::Moved => {
                let previous_distance = self.distance();
                if let Some(contact) = self.contacts.iter_mut().flatten().find(|contact| contact.id == id) {
                    let old = contact.position;
                    contact.position = position;
                    if !self.multi {
                        let distance = (position.0 - contact.start.0).hypot(position.1 - contact.start.1);
                        // Eight logical pixels distinguish a drag from finger jitter.
                        if !self.dragging && distance > 8.0 * scale {
                            self.dragging = true;
                            result.hold = Some(true);
                            result.motion = Some((position.0 - contact.start.0, position.1 - contact.start.1));
                        } else if self.dragging {
                            result.motion = Some((position.0 - old.0, position.1 - old.1));
                        }
                    }
                }
                if self.multi
                    && let (Some(before), Some(after)) = (previous_distance, self.distance())
                    && before > 0.0
                    && after > 0.0
                {
                    // A doubling of separation is two source wheel notches toward zooming in.
                    result.zoom = -240.0 * (after / before).log2();
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if let Some(slot) = self.contacts.iter_mut().find(|contact| contact.is_some_and(|c| c.id == id)) {
                    let contact = slot.take();
                    if !self.multi && phase == TouchPhase::Ended && !self.dragging {
                        result.tap = contact
                            .filter(|contact| {
                                (position.0 - contact.start.0).hypot(position.1 - contact.start.1) <= 8.0 * scale
                            })
                            .map(|contact| (contact.start, position));
                    }
                    if self.dragging {
                        result.hold = Some(false);
                        self.dragging = false;
                    }
                }
                if !self.active() {
                    self.multi = false;
                }
            }
        }
        result
    }

    fn distance(&self) -> Option<f64> {
        let mut contacts = self.contacts.iter().flatten();
        let first = contacts.next()?.position;
        let second = contacts.next()?.position;
        if contacts.next().is_some() {
            return None;
        }
        Some((first.0 - second.0).hypot(first.1 - second.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_drag_and_pinch_do_not_turn_into_each_other() {
        let mut touch = Touches::default();
        let mut send = |id, phase, x, y| touch.event(id, phase, (x, y), 1.0);
        send(1, TouchPhase::Started, 20.0, 20.0);
        assert!(send(1, TouchPhase::Ended, 20.0, 20.0).tap.is_some());
        send(1, TouchPhase::Started, 20.0, 20.0);
        let drag = send(1, TouchPhase::Moved, 40.0, 30.0);
        assert_eq!(drag.hold, Some(true));
        assert_eq!(drag.motion, Some((20.0, 10.0)));
        assert_eq!(send(1, TouchPhase::Moved, 45.0, 35.0).motion, Some((5.0, 5.0)));
        assert!(send(1, TouchPhase::Ended, 45.0, 35.0).tap.is_none());
        send(1, TouchPhase::Started, 20.0, 20.0);
        send(2, TouchPhase::Started, 40.0, 20.0);
        assert!(send(2, TouchPhase::Moved, 60.0, 20.0).zoom < 0.0);
        assert!(send(2, TouchPhase::Ended, 60.0, 20.0).tap.is_none());
        assert!(send(1, TouchPhase::Ended, 20.0, 20.0).tap.is_none());
        send(1, TouchPhase::Started, 20.0, 20.0);
        assert!(send(1, TouchPhase::Cancelled, 20.0, 20.0).tap.is_none());
    }

    #[test]
    fn repeated_start_does_not_leave_a_phantom_contact() {
        let mut touch = Touches::default();
        touch.event(1, TouchPhase::Started, (0.0, 0.0), 1.0);
        touch.event(1, TouchPhase::Started, (1.0, 1.0), 1.0);
        assert!(touch.event(1, TouchPhase::Ended, (1.0, 1.0), 1.0).tap.is_some());
        assert!(!touch.active());
        touch.event(2, TouchPhase::Started, (2.0, 2.0), 1.0);
        assert!(touch.event(2, TouchPhase::Ended, (2.0, 2.0), 1.0).tap.is_some());
    }
}
