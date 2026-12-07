//! The checkpoints of the publish protocol that the tests fault or abort at; they compile to nothing in production.

use std::io;
#[cfg(test)]
use std::io::Write;

/// A step of the publish protocol where a test can inject a failure or park the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checkpoint {
    /// The stage file is about to be created.
    CreateStage,
    /// The image is about to be written to the stage.
    WriteStage,
    /// The stage is about to be synced.
    SyncStage,
    /// The stage is fully written and synced.
    StageSynced,
    /// The directory is about to be synced.
    SyncDir,
    /// The quarantine copy is about to be created.
    CreateQuarantine,
    /// The malformed primary is about to be copied.
    CopyQuarantine,
    /// The quarantine copy is about to be synced.
    SyncQuarantine,
    /// The published stage is about to be unlinked.
    RemoveStage,
}

impl Checkpoint {
    /// The operation an error at this checkpoint reports.
    pub(super) const fn operation(self) -> &'static str {
        match self {
            Self::CreateStage => "create stage",
            Self::WriteStage => "write stage",
            Self::SyncStage => "sync stage",
            Self::StageSynced => "stage synced",
            Self::SyncDir => "sync dir",
            Self::CreateQuarantine => "create quarantine",
            Self::CopyQuarantine => "copy quarantine",
            Self::SyncQuarantine => "sync quarantine",
            Self::RemoveStage => "remove stage",
        }
    }
}

/// A fault armed by a test: the checkpoint, whether it parks the process instead of failing, and the hits to let pass.
#[cfg(test)]
pub(super) struct Fault {
    pub(super) at: Checkpoint,
    pub(super) block: bool,
    pub(super) skip: u32,
}

/// Test-only fault/abort checkpoints; compiled to nothing in production.
#[cfg(not(test))]
#[inline(always)]
pub(super) fn point(_: Checkpoint) -> io::Result<()> {
    Ok(())
}
#[cfg(test)]
thread_local! { pub(super) static FAULT: std::cell::RefCell<Option<Fault>> = const { std::cell::RefCell::new(None) }; }
/// `block` faults park the process (stdout READY) so a test can inspect and kill it; others return an error.
#[cfg(test)]
pub(super) fn point(at: Checkpoint) -> io::Result<()> {
    let hit = FAULT.with(|f| match f.borrow_mut().as_mut() {
        Some(fault) if fault.at == at => {
            if fault.skip > 0 {
                fault.skip -= 1;
                None
            } else {
                Some(fault.block)
            }
        }
        _ => None,
    });
    match hit {
        Some(true) => {
            println!("READY");
            let _ = io::stdout().flush();
            std::thread::sleep(std::time::Duration::from_secs(120));
            Ok(())
        }
        Some(false) => Err(io::Error::other("injected fault")),
        None => Ok(()),
    }
}
