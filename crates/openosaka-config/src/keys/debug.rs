//! The `[debug]` section of the registry: session journal.

use super::{Key, Scope};

use crate::defaults::MAX_JOURNAL_KEEP;

pub(super) static KEYS: &[Key] = &[
    bool_key!(
        "debug.journal",
        Scope::Install,
        "true",
        "Record every play session (inputs and state checks) so `openosaka debug replay` can reproduce it.",
        |s| s.debug.journal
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
        |s| s.debug.journal_keep
    ),
];
