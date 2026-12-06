//! Linux wallpaper backend selection with isolated display variables.

use std::process::Command;

#[test]
#[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
fn unavailable_displays_report_the_relevant_backend() {
    let scratch = openosaka_testkit::Scratch::new("wallpaper-display");
    let content = openosaka_testkit::content();
    let runtime = scratch.join("runtime");
    std::fs::create_dir(&runtime).unwrap();

    for (display, wayland, socket, expected, warning) in [
        ("", None, None, "DISPLAY is not set", false),
        ("invalid", None, None, "X server", false),
        ("invalid", Some("missing"), None, "X server", true),
        ("invalid", None, Some("invalid"), "X server", true),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_openosaka-wallpaper"));
        command
            .env("HOME", &*scratch)
            .env("XDG_CONFIG_HOME", scratch.join("config"))
            .env("XDG_STATE_HOME", scratch.join("state"))
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("DISPLAY", display)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .arg("--content")
            .arg(&content)
            .args(["--persistence", "off", "--set", "debug.journal=false"]);
        if let Some(value) = wayland {
            command.env("WAYLAND_DISPLAY", value);
        }
        if let Some(value) = socket {
            command.env("WAYLAND_SOCKET", value);
        }
        let output = command.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
        assert_eq!(stderr.contains("warning: no Wayland compositor"), warning, "{stderr}");
    }
}
