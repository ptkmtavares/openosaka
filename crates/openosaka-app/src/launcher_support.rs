//! Shared Windows desktop launcher.

#[cfg(windows)]
#[path = "../../openosaka-desktop/src/message_box.rs"]
mod message_box;

/// Bound the diagnostic displayed in the desktop error dialog.
const DIAGNOSTIC_LIMIT: usize = 8192;
/// Read stderr in modest chunks while draining the child's pipe.
const READ_CHUNK: usize = 4096;
#[cfg(windows)]
const ERROR_SHOWN_MARKER: &[u8] = b"\x1eopenosaka-error-shown\x1e";

fn capture_stderr(mut stderr: impl std::io::Read) -> Vec<u8> {
    let mut tail = Vec::new();
    let mut buffer = [0_u8; READ_CHUNK];
    while let Ok(count) = stderr.read(&mut buffer) {
        if count == 0 {
            break;
        }
        let excess = (tail.len() + count).saturating_sub(DIAGNOSTIC_LIMIT);
        tail.drain(..excess);
        tail.extend_from_slice(&buffer[..count]);
    }
    tail
}

fn diagnostic(tail: &[u8]) -> std::borrow::Cow<'_, str> {
    // A bounded tail may begin in the middle of a UTF-8 character.
    let start = tail
        .iter()
        .position(|byte| byte & 0xc0 != 0x80)
        .unwrap_or(tail.len());
    String::from_utf8_lossy(&tail[start..])
}

#[cfg(windows)]
pub(crate) fn run(executable: &str) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    // CREATE_NO_WINDOW: the console executable must not allocate a console for a desktop launch.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let result = std::env::current_exe().and_then(|path| {
        Command::new(path.with_file_name(executable))
            .args(std::env::args_os().skip(1))
            .env("OPENOSAKA_DESKTOP_LAUNCH", "1")
            .env_remove("OPENOSAKA_DETACHED_HANDOFF")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    });
    let error = match result {
        Ok(mut child) => {
            let tail = child.stderr.take().map(capture_stderr).unwrap_or_default();
            match child.wait() {
                Ok(status) if status.success() => return,
                Ok(_)
                    if tail
                        .windows(ERROR_SHOWN_MARKER.len())
                        .any(|part| part == ERROR_SHOWN_MARKER) =>
                {
                    return;
                }
                Ok(status) if diagnostic(&tail).trim().is_empty() => {
                    format!("{executable} exited with {status}.")
                }
                Ok(_) => diagnostic(&tail).into_owned(),
                Err(error) => format!("Could not wait for {executable}: {error}"),
            }
        }
        Err(error) => format!("Could not start {executable}: {error}"),
    };
    message_box::show(&error);
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read};

    struct Chunks<'a>(&'a [&'a [u8]]);

    impl Read for Chunks<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let Some((chunk, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            buffer[..chunk.len()].copy_from_slice(chunk);
            self.0 = rest;
            Ok(chunk.len())
        }
    }

    #[test]
    fn stderr_preserves_utf8_across_reads() {
        let bytes = capture_stderr(Chunks(&[b"path \xe6", b"\x97\xa5", b"\xe6\x9c\xac"]));
        assert_eq!(diagnostic(&bytes), "path 日本");
    }

    #[test]
    fn stderr_keeps_only_the_bounded_tail_and_drains_the_input() {
        let input = [vec![b'a'; DIAGNOSTIC_LIMIT], b"error".to_vec()].concat();
        let captured = capture_stderr(input.as_slice());
        assert_eq!(captured.len(), DIAGNOSTIC_LIMIT);
        assert!(captured.ends_with(b"error"));
        assert_eq!(capture_stderr(b"short".as_slice()), b"short");
        let input = format!("日{}", "a".repeat(DIAGNOSTIC_LIMIT - 2));
        let captured = capture_stderr(input.as_bytes());
        assert_eq!(diagnostic(&captured), "a".repeat(DIAGNOSTIC_LIMIT - 2));
    }
}
