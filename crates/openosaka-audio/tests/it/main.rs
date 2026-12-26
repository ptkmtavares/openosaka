//! The audio crate through its public interface: the sound members loaded from content, and a mod layer whose sounds
//! fail after the build, and the sound a recording pulls.
#![expect(clippy::expect_used, reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies")]

mod base_sound;
mod content;
mod pulled;
mod support;
