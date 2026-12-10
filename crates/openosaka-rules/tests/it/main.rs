//! Integration tests of the rules crate: what the data stage accepts, refuses and freezes, and what a file may change in
//! the prototypes the files before it declared.
#![expect(
    clippy::expect_used,
    reason = "the helpers of the data stage tests are not test functions, which clippy exempts"
)]

mod data_stage;
mod declared;
mod mod_rules;
