//! The `[debug]` section of the registry: session journal.

use super::{Key, Scope};

/// Highest `debug.journal_keep`.
const MAX_JOURNAL_KEEP: u64 = 1000;

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "debug.journal",
        Scope::Install,
        "true",
        "Record every play session (inputs and state checks) so `openosaka debug replay` can reproduce it.",
        |s| s.journal
    ),
    uint_key!(
        "debug.journal_keep",
        Scope::Install,
        1,
        MAX_JOURNAL_KEEP,
        "integer 1..=1000",
        "10",
        "How many of the most recent session journals are kept.",
        u32,
        |s| s.journal_keep
    ),
];
