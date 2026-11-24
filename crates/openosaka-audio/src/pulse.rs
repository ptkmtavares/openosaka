//! PulseAudio server lookup the way libpulse (`pactl`) does it, for cpal's pure-Rust PulseAudio host, which only
//! understands `PULSE_SERVER=unix:<path>` and `$XDG_RUNTIME_DIR/pulse/native`. Covered here: `PULSE_SERVER` as a
//! bare path, a space-separated list or with a `{machine-id}` prefix, `default-server` / `cookie-file` in
//! `client.conf` (`$PULSE_CLIENTCONFIG`, `~/.config/pulse/client.conf`, `/etc/pulse/client.conf`, then
//! `/etc/pulse/client.conf.d/*.conf`) and the `PULSE_SERVER` property of the X11 root window that
//! `module-x11-publish` sets. Not covered: TCP servers.

use std::path::{Path, PathBuf};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt},
    rust_connection::RustConnection,
};

/// First local socket of a libpulse server list that exists.
fn socket_in(list: &str) -> Option<PathBuf> {
    list.split_whitespace()
        .map(|entry| entry.strip_prefix('{').and_then(|rest| rest.split_once('}')).map_or(entry, |(_, rest)| rest))
        .filter_map(|entry| entry.strip_prefix("unix:").or_else(|| entry.starts_with('/').then_some(entry)))
        .map(PathBuf::from)
        .find(|path| path.exists())
}

/// `key = value` of a client.conf; later files override earlier ones, as in libpulse.
fn conf_value(files: &[PathBuf], key: &str) -> Option<String> {
    let mut found = None;
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with(['#', ';']) {
                continue;
            }
            if let Some((name, value)) = line.split_once('=')
                && name.trim() == key
            {
                found = Some(value.trim().to_owned());
            }
        }
    }
    found
}

fn client_conf_files() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("PULSE_CLIENTCONFIG") {
        return vec![PathBuf::from(path)];
    }
    let mut files = vec![PathBuf::from("/etc/pulse/client.conf")];
    if let Ok(dir) = std::fs::read_dir("/etc/pulse/client.conf.d") {
        let mut extra: Vec<PathBuf> = dir
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "conf"))
            .collect();
        extra.sort();
        files.extend(extra);
    }
    let user = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")));
    files.extend(user.map(|dir| dir.join("pulse/client.conf")));
    files
}

/// Longest `PULSE_SERVER` root property read, in 32-bit words (4 KiB): far above any server list.
const ROOT_PROPERTY_WORDS: u32 = 1024;

/// Whether cpal's host already reaches a server at `$XDG_RUNTIME_DIR/pulse/native`, the default socket it tries.
fn default_socket_exists() -> bool {
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("pulse/native").exists())
}

/// The `PULSE_SERVER` property of the root window of the X server `$DISPLAY` names, which libpulse tries after the
/// environment and `client.conf`. Not asked when cpal's default socket exists, so the usual desktop pays no X round trip
/// before its command line is read (the property only matters for a server published elsewhere), nor in a Wayland
/// session, whose `$DISPLAY` is Xwayland, which a desktop may start on demand.
fn x11_server() -> Option<String> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() || default_socket_exists() {
        return None;
    }
    let (connection, screen) = RustConnection::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let atom = connection.intern_atom(true, b"PULSE_SERVER").ok()?.reply().ok()?.atom;
    let property =
        connection.get_property(false, root, atom, AtomEnum::STRING, 0, ROOT_PROPERTY_WORDS).ok()?.reply().ok()?;
    String::from_utf8(property.value).ok()
}

/// `(PULSE_SERVER, PULSE_COOKIE)` values cpal's host needs to reach the server libpulse would use; `None` when
/// the environment already works for it or nothing is found.
fn resolve() -> (Option<String>, Option<String>) {
    let files = client_conf_files();
    let env_server = std::env::var("PULSE_SERVER").ok();
    let server = match env_server.as_deref() {
        Some(list) => socket_in(list),
        None => conf_value(&files, "default-server")
            .as_deref()
            .and_then(socket_in)
            .or_else(|| x11_server().as_deref().and_then(socket_in)),
    };
    let server = server
        .map(|path| format!("unix:{}", path.display()))
        .filter(|value| env_server.as_deref() != Some(value.as_str()));
    let cookie = std::env::var_os("PULSE_COOKIE")
        .is_none()
        .then(|| conf_value(&files, "cookie-file"))
        .flatten()
        .filter(|path| Path::new(path).exists());
    (server, cookie)
}

/// Exports what `resolve` finds so cpal's PulseAudio host connects where `pactl` does.
///
/// # Safety
/// Mutates the process environment: call before any other thread exists (first thing in `main`).
pub unsafe fn export_pulse_server() {
    let (server, cookie) = resolve();
    // SAFETY: the caller guarantees the process is still single-threaded.
    unsafe {
        if let Some(server) = server {
            std::env::set_var("PULSE_SERVER", server);
        }
        if let Some(cookie) = cookie {
            std::env::set_var("PULSE_COOKIE", cookie);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_lists_accept_bare_paths_prefixes_and_skip_missing_or_remote() {
        let dir = std::env::temp_dir().join(format!("openosaka-pulse-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("native");
        std::fs::write(&socket, b"").unwrap();
        let s = socket.display();
        assert_eq!(socket_in(&format!("{s}")), Some(socket.clone()));
        assert_eq!(socket_in(&format!("unix:{s}")), Some(socket.clone()));
        assert_eq!(socket_in(&format!("tcp:host:4713 /nonexistent {{abc}}unix:{s}")), Some(socket.clone()));
        assert_eq!(socket_in("tcp:localhost /nonexistent"), None);

        let conf = dir.join("client.conf");
        std::fs::write(&conf, format!("# default-server = /x\n; cookie-file = /y\n default-server = {s}\n")).unwrap();
        let later = dir.join("later.conf");
        std::fs::write(&later, "autospawn = no\n").unwrap();
        assert_eq!(conf_value(&[conf.clone(), later], "default-server"), Some(s.to_string()));
        assert_eq!(conf_value(&[conf], "cookie-file"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
