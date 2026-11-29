//! Shared Windows desktop launcher.

#[path = "../../openosaka-desktop/src/message_box.rs"]
mod message_box;

pub(crate) fn run(executable: &str) {
    use std::io::Read;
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
            let mut message = String::new();
            let mut tail = Vec::new();
            if let Some(mut stderr) = child.stderr.take() {
                // Drain all output to avoid blocking the child, retaining only a bounded diagnostic.
                let mut buffer = [0_u8; 4096];
                while let Ok(count) = stderr.read(&mut buffer) {
                    if count == 0 {
                        break;
                    }
                    if message.len() < 65536 {
                        message.push_str(&String::from_utf8_lossy(&buffer[..count]));
                    }
                    tail.extend_from_slice(&buffer[..count]);
                    if tail.len() > 8192 {
                        drop(tail.drain(..tail.len() - 4096));
                    }
                }
            }
            match child.wait() {
                Ok(status) if status.success() => return,
                Ok(_) if tail.windows(23).any(|part| part == b"\x1eopenosaka-error-shown\x1e") => return,
                Ok(status) if message.trim().is_empty() => format!("{executable} exited with {status}."),
                Ok(_) => message,
                Err(error) => format!("Could not wait for {executable}: {error}"),
            }
        }
        Err(error) => format!("Could not start {executable}: {error}"),
    };
    message_box::show(&error);
    std::process::exit(1);
}
