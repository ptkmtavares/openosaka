//! Windows desktop wallpaper frontend (NOT native-verified; no native Windows run yet).
//!
//! A borderless winit window per selected monitor is re-parented under the shell's wallpaper
//! host (WorkerW / Progman) with `SetParent`. Pure decisions live in `logic` (compiled for every
//! target so its tests run on Linux); every Win32 call lives in `ffi`.
#![cfg_attr(
    not(windows),
    expect(dead_code, reason = "the Win32 code is compiled out off Windows, so only the tested `logic` uses it")
)]

mod logic;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod ffi;

#[cfg(windows)]
pub(crate) use app::run;
