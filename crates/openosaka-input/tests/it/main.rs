//! The input rules through the public interface: which input a trigger is, the wheel's fractions, and the whole mouse
//! of a surface frontend writing into the camera pointer.
#![expect(clippy::unwrap_used, reason = "the tests parse literal bindings, which cannot fail")]

mod mouse;
mod notches;
mod router;
