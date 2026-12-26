//! The Windows wallpaper (NOT native-verified; no native Windows run yet): a borderless winit window per selected
//! monitor, re-parented under the shell's wallpaper host (WorkerW / Progman) with `SetParent`. Modules: `app` (the
//! side of `winit_loop` this system adds), `logic` (pure decisions, compiled on Linux too so their tests run there),
//! `ffi` (every Win32 call), `audio` (other programs' sound, over COM), `gpu_check` (whether the graphics driver
//! survives a start on such a window).
#![cfg_attr(
    not(windows),
    expect(dead_code, reason = "the Win32 code is compiled out off Windows, so only the tested `logic` uses it")
)]

mod logic;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod gpu_check;

#[cfg(windows)]
pub(super) use app::run;
#[cfg(windows)]
pub(crate) use audio::AudioWatch;
#[cfg(windows)]
pub(crate) use gpu_check::check_gpu;
