//! Repository policy: the workspace-crate graph and its crate map, the approved external dependencies and Cargo
//! features, typed errors in library signatures, the readers of the tier-2 test variables, the source layout and the
//! test layout, and the modern physics' asset names. Each table records the current, approved state; a failure names
//! the file and the fix.
#![expect(clippy::expect_used, clippy::panic, reason = "test helpers fail loudly")]

mod errors;
mod fixtures;
mod graph;
mod layout;
mod names;
mod scan;
mod support;
