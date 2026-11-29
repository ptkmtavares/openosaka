//! Shared Windows desktop launcher.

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
    let message: Vec<u16> = format!("{error}\0").encode_utf16().collect();
    let title: Vec<u16> = "OpenOsaka\0".encode_utf16().collect();
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    // SAFETY: both strings are NUL-terminated and remain alive for the duration of the call; the window is null.
    unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), 0x10) };
    std::process::exit(1);
}
