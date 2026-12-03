//! Windows desktop entry point for the game.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(not(windows), cfg(test))]
mod launcher_support;

fn main() {
    #[cfg(windows)]
    launcher_support::run("openosaka.exe");
    #[cfg(not(windows))]
    {
        eprintln!("openosaka-launcher is only available on Windows; run openosaka instead");
        std::process::exit(1);
    }
}
