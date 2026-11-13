use openosaka_config::Fit;

fn canvas_click(canvas: (u32, u32), surface: (u32, u32), position: (f64, f64)) -> Option<(i32, i32)> {
    super::ui_click(canvas, canvas, surface, Fit::Bars, position)
}

/// A proportional UI floors once from the fractional canvas position, never from an already floored pixel.
#[test]
fn ui_click_floors_once_from_the_fractional_position() {
    // 1280x1024 canvas shown 1:1: UI 600x480 -> factor 0.46875.
    let ui = |x: f64, y: f64| super::ui_click((600, 480), (1280, 1024), (1280, 1024), Fit::Bars, (x, y));
    assert_eq!(ui(2.1, 2.1), Some((0, 0)));
    assert_eq!(ui(2.2, 2.3), Some((1, 1)));
    assert_eq!(ui(1279.99, 1023.99), Some((599, 479)));
    assert_eq!(ui(1280.0, 5.0), None);
}

#[test]
fn canvas_click_is_the_floor_at_identity() {
    assert_eq!(canvas_click((640, 480), (640, 480), (0.0, 0.0)), Some((0, 0)));
    assert_eq!(canvas_click((640, 480), (640, 480), (12.9, 7.5)), Some((12, 7)));
    assert_eq!(canvas_click((640, 480), (640, 480), (639.99, 479.99)), Some((639, 479)));
    assert_eq!(canvas_click((640, 480), (640, 480), (640.0, 10.0)), None);
    assert_eq!(canvas_click((640, 480), (640, 480), (-0.5, 10.0)), None);
}

#[test]
fn canvas_click_pillarboxes_4_3_in_16_9() {
    // 1920x1080 surface: content 1440x1080 at x=240.
    let c = (640, 480);
    let s = (1920, 1080);
    assert_eq!(canvas_click(c, s, (239.9, 500.0)), None);
    assert_eq!(canvas_click(c, s, (240.0, 0.0)), Some((0, 0)));
    assert_eq!(canvas_click(c, s, (960.0, 540.0)), Some((320, 240)));
    assert_eq!(canvas_click(c, s, (1679.9, 1079.9)), Some((639, 479)));
    assert_eq!(canvas_click(c, s, (1680.0, 500.0)), None);
    assert_eq!(canvas_click(c, s, (960.0, 1080.0)), None);
}

#[test]
fn canvas_click_pillarboxes_5_4_in_16_9() {
    // 1920x1080 surface: content 1350x1080 at x=285.
    let c = (1280, 1024);
    let s = (1920, 1080);
    assert_eq!(canvas_click(c, s, (284.9, 10.0)), None);
    assert_eq!(canvas_click(c, s, (285.0, 0.0)), Some((0, 0)));
    assert_eq!(canvas_click(c, s, (1634.9, 1079.9)), Some((1279, 1023)));
    assert_eq!(canvas_click(c, s, (1635.0, 10.0)), None);
}

#[test]
fn canvas_click_scales_hidpi_surfaces_and_rejects_empty_ones() {
    // 2x HiDPI 1440x900 window: surface 2880x1800, content 2400x1800 at x=240.
    assert_eq!(canvas_click((800, 600), (2880, 1800), (1440.0, 900.0)), Some((400, 300)));
    assert_eq!(canvas_click((800, 600), (2880, 1800), (239.0, 900.0)), None);
    assert_eq!(canvas_click((800, 600), (0, 0), (0.0, 0.0)), None);
    assert_eq!(canvas_click((800, 600), (640, 0), (1.0, 0.0)), None);
}

/// `fit=expand` draws the 3D view over the whole surface, but the canvas (overlays, clicks) stays the exact
/// centred region the shader keeps: clicks in the widened side areas are no-ops, as in the bars.
#[test]
fn expand_click_region_is_the_centred_canvas_including_odd_margins() {
    let expand = |canvas, surface, x| super::ui_click(canvas, canvas, surface, Fit::Expand, (x, 700.0));
    // 2560x1440, canvas 1280x1024: region x = 380..2180.
    assert_eq!(expand((1280, 1024), (2560, 1440), 379.9), None);
    assert_eq!(expand((1280, 1024), (2560, 1440), 380.0), Some((0, 497)));
    assert_eq!(expand((1280, 1024), (2560, 1440), 2179.9).map(|(x, _)| x), Some(1279));
    assert_eq!(expand((1280, 1024), (2560, 1440), 2180.0), None);
    // 1921x1080: region x = 285.5..1635.5, the half pixel the shader centres on.
    assert_eq!(expand((1280, 1024), (1921, 1080), 285.4), None);
    assert_eq!(expand((1280, 1024), (1921, 1080), 285.5).map(|(x, _)| x), Some(0));
    assert_eq!(expand((1280, 1024), (1921, 1080), 1635.4).map(|(x, _)| x), Some(1279));
    assert_eq!(expand((1280, 1024), (1921, 1080), 1635.5), None);
    // Not wider: the bars region.
    assert_eq!(
        super::ui_click((1280, 1024), (1280, 1024), (1080, 1920), Fit::Expand, (540.0, 960.0)),
        canvas_click((1280, 1024), (1080, 1920), (540.0, 960.0))
    );
}

/// The menu's settings writes may not land in the content directory or in the mods directory.
#[test]
fn the_settings_writer_protects_the_content_and_the_mods_directories() {
    let dir = std::env::temp_dir().join(format!("openosaka-app-protected-{}", std::process::id()));
    let (content, mods) = (dir.join("content"), dir.join("mods"));
    std::fs::create_dir_all(&content).unwrap();
    std::fs::create_dir_all(&mods).unwrap();
    let settings = openosaka_config::Settings {
        mods: Some(mods.clone()),
        source: Some(mods.join("settings.toml")),
        ..openosaka_config::Settings::default()
    };
    let protected = super::settings_protected(&content, &settings);
    assert_eq!(protected, [content.clone(), mods.clone()]);
    // `persist` passes exactly this list: a settings file inside `mods/` is refused and nothing is written.
    assert!(settings.update(&[openosaka_config::Change::Set("audio.volume", "5")], &protected).is_err());
    assert!(!mods.join("settings.toml").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// Presentation pauses while the window is covered or its requested redraw has gone unanswered for a quarter
/// second (a throttled frame callback), and runs again as soon as neither holds.
#[test]
fn presentation_pauses_while_covered_or_a_redraw_goes_unanswered() {
    use std::time::{Duration, Instant};
    let paused = super::present::presentation_paused;
    let at = Instant::now();
    let later = |ms: u64| at + Duration::from_millis(ms);
    // Nothing is outstanding: presenting.
    assert!(!paused(false, None, later(10_000)));
    // A request answered within a refresh (42 ms at 24 Hz) is not starvation.
    assert!(!paused(false, Some(at), later(42)));
    assert!(!paused(false, Some(at), later(249)));
    // Unanswered for a quarter second: the compositor throttles the window's frame callbacks.
    assert!(paused(false, Some(at), later(250)));
    assert!(paused(false, Some(at), later(1000)));
    // Covered: paused even with nothing outstanding, and after the callback arrives.
    assert!(paused(true, None, at));
    assert!(paused(true, Some(at), at));
    // A clock that reads earlier than the request is not starvation.
    assert!(!paused(false, Some(later(500)), at));
}
