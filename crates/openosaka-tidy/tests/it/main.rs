//! Repository policy: the workspace-crate graph, the approved external dependencies and Cargo features, typed errors in
//! library signatures, the readers of the tier-2 test variables, the source layout and the test layout. Each table
//! records the current, approved state; a failure names the file and the fix.
#![expect(clippy::expect_used, clippy::panic, reason = "test helpers fail loudly")]

mod errors;
mod fixtures;
mod graph;
mod layout;
mod names;
mod support;
