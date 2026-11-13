//! Integration tests of the format readers' boundary behavior.
#![expect(clippy::panic, reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies")]
mod hga_tga_boundaries;
mod hgm_boundaries;
mod native_save;
mod save_item_boundaries;
mod selected_assets;
