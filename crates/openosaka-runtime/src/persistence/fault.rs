//! The checkpoints of the publish protocol that the tests fault or abort at; they compile to nothing in production.

use std::io;
#[cfg(test)]
use std::io::Write;
/// Test-only fault/abort checkpoints; compiled to nothing in production.
#[cfg(not(test))]
#[inline(always)]
pub(super) fn point(_: &str) -> io::Result<()> {
    Ok(())
}
#[cfg(test)]
thread_local! { pub(super) static FAULT: std::cell::RefCell<Option<(String, bool, u32)>> = const { std::cell::RefCell::new(None) }; }
/// `block` faults park the process (stdout READY) so a test can inspect and kill it; others return an error.
#[cfg(test)]
pub(super) fn point(name: &str) -> io::Result<()> {
    let hit = FAULT.with(|f| match f.borrow_mut().as_mut() {
        Some((n, block, skip)) if n == name => {
            if *skip > 0 {
                *skip -= 1;
                None
            } else {
                Some(*block)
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
