//! What makes a session's run reproducible: where its progression lives, the canvas it simulates at, the seed and the
//! settings.

use std::collections::BTreeMap;
use std::sync::Arc;

use openosaka_config::{Persistence, VisualOptions};
use openosaka_sim::Date;

/// Where a session's progression lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The original's fresh start; nothing is read or written.
    Fresh,
    /// A profile directory: its native save is the start, and later progress is published to it.
    Directory(Persistence),
}

/// The canvas (`WindowConfig`) the session simulates at; clicks are in its pixels. The sizes are the rectangular ones;
/// with `Window&Clip` ([`SessionConfig::clip`]) the canvas is the square of the same config (`window_size_for`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas {
    /// 640x480.
    Small,
    /// 800x600.
    Medium,
    /// 1280x1024.
    Big,
}

impl Canvas {
    /// The `WindowConfig` value of the canvas.
    pub(super) fn window_config(self) -> u8 {
        match self {
            Self::Small => 0,
            Self::Medium => 1,
            Self::Big => 2,
        }
    }

    /// The canvas of a `WindowConfig` value; the world only ever holds the three it validated, so any other value
    /// is read as the largest.
    pub(super) fn of(window_config: i32) -> Self {
        match window_config {
            0 => Self::Small,
            1 => Self::Medium,
            _ => Self::Big,
        }
    }
}

/// Everything that makes a session's run reproducible.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionConfig {
    /// Seed of the simulation's random generator.
    pub seed: u32,
    /// Where progression is read from and published to.
    pub profile: Profile,
    /// Canvas size the session simulates at.
    pub canvas: Canvas,
    /// Seconds of the game day to start at; `None` is the source's start (18:00).
    pub world_seconds: Option<f32>,
    /// The calendar date the rules read.
    pub date: Date,
    /// Resolved modern start routine for replay, independent of wall time and profile persistence.
    pub start_routine: Option<Arc<[u8]>>,
    /// The presentation options ([`super::Command::SetOption`] changes them later). They never change the simulation.
    pub visual: VisualOptions,
    /// `HirahiraMode`; `None` keeps the shipped default (`openosaka_config::DEFAULT_HIRAHIRA`).
    pub hirahira: Option<bool>,
    /// `game.hidden_content`; a session plays the original unless it is set.
    pub hidden_content: bool,
    /// What is chosen for the options of the mods, by `<mod>:<slug>`; an option left out has its default.
    pub mod_options: BTreeMap<String, String>,
    /// `CameraMode` Automatic return timer; `None` keeps the shipped default (`openosaka_config::DEFAULT_CAMERA_AUTO`).
    pub camera_auto: Option<bool>,
    /// Start in `Window&Clip`, the square clipped canvas.
    pub clip: bool,
}

impl SessionConfig {
    /// A stateless session at 800x600 from the source's start time on [`Date::FIXED`], with the original presentation.
    pub fn new(seed: u32) -> Self {
        Self {
            seed,
            profile: Profile::Fresh,
            canvas: Canvas::Medium,
            world_seconds: None,
            date: Date::FIXED,
            start_routine: None,
            visual: VisualOptions::original(),
            hirahira: None,
            hidden_content: false,
            mod_options: BTreeMap::new(),
            camera_auto: None,
            clip: false,
        }
    }
}
