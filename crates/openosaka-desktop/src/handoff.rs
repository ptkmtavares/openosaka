//! Process handoff between the two desktop executables.

use std::{io, process::Command};

/// Prepares a launch of the named frontend beside the current executable, never from `PATH`.
/// Returns `None` when the companion is missing or is not marked executable on Linux.
pub fn companion(name: &str) -> Option<Command> {
    let current = std::env::current_exe().ok()?;
    #[cfg(windows)]
    let name = format!("{name}-launcher");
    let path = current.parent()?.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        const EXECUTE_BITS: u32 = 0o111;
        if metadata.permissions().mode() & EXECUTE_BITS == 0 {
            return None;
        }
    }
    Some(Command::new(path))
}

/// Starts the replacement after the caller has saved, dropped the profile lock and closed its desktop surfaces.
/// Linux replaces the process; Windows starts the graphical launcher without waiting for it.
pub fn launch(mut command: Command) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let result: io::Result<()> = {
        use std::os::unix::process::CommandExt;
        Err(command.exec())
    };
    #[cfg(windows)]
    let result = command.spawn().map(|_| ());
    result.map_err(|error| {
        io::Error::new(error.kind(), format!("starting {}: {error}", command.get_program().to_string_lossy()))
    })
}
