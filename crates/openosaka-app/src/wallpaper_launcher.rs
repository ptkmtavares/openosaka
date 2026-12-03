//! Windows desktop entry point for the wallpaper.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(not(windows), cfg(test))]
mod launcher_support;

fn main() {
    #[cfg(windows)]
    launcher_support::run("openosaka-wallpaper.exe");
    #[cfg(not(windows))]
    {
        eprintln!("openosaka-wallpaper-launcher is only available on Windows; run openosaka-wallpaper instead");
        std::process::exit(1);
    }
}
