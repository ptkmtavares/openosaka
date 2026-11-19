//! The window and canvas sizes a `WindowConfig` selects.

use openosaka_runtime::{window_size, window_size_for};

#[test]
fn window_size_matches_native_windowed_selector_values() {
    assert_eq!(window_size(0).unwrap(), (640, 480));
    assert_eq!(window_size(1).unwrap(), (800, 600));
    assert_eq!(window_size(2).unwrap(), (1280, 1024));
    // `Window&Clip` is the square table; its masks are `clipper_<n>_<n>`.
    assert_eq!([0, 1, 2].map(|config| window_size_for(config, true).unwrap()), [(640, 640), (800, 800), (1200, 1200)]);
    assert_eq!(window_size_for(1, false).unwrap(), (800, 600));
    assert!(window_size_for(3, true).is_err());
}
