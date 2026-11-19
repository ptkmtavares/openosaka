//! The audio crate through its public interface: the sound members loaded from content, and a mod layer whose sounds
//! fail after the build.
#![expect(clippy::expect_used, reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies")]

mod base_sound;
mod content;
mod support;
