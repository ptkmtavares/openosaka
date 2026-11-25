use openosaka_config::{Fit, RENDER_SCALE_UNIT};

/// Largest rectangle `(x, y, width, height)` centered in `surface` with the aspect of `canvas`, rounding
/// the fitted extent down. `None` when any input extent is zero or the fitted extent rounds to zero.
pub fn present_rect(canvas: (u32, u32), surface: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    let (cw, ch) = (u64::from(canvas.0), u64::from(canvas.1));
    let (sw, sh) = (u64::from(surface.0), u64::from(surface.1));
    if cw == 0 || ch == 0 || sw == 0 || sh == 0 {
        return None;
    }
    let (w, h) = if sw * ch <= sh * cw { (sw, sw * ch / cw) } else { (sh * cw / ch, sh) };
    if w == 0 || h == 0 {
        return None;
    }
    // w <= sw and h <= sh by construction, so the u32 conversions cannot fail.
    Some(((sw - w) as u32 / 2, (sh - h) as u32 / 2, w as u32, h as u32))
}

/// A scene target rectangle `(x, y, width, height)` and the factors applied to clip `[x, y]`.
pub type SceneLayout = ((u32, u32, u32, u32), [f32; 2]);

/// Scene target rectangle and the clip factors ([`SceneLayout`]).
/// Expansion fills the surface and scales down the clip axis that would otherwise have bars, revealing more of the
/// scene without changing its proportions. Returns `None` if no drawable rectangle fits.
pub fn scene_layout(canvas: (u32, u32), surface: (u32, u32), fit: Fit) -> Option<SceneLayout> {
    if let Some((width, height)) = expanded_canvas(canvas, surface, fit) {
        let scale = [(width / f64::from(surface.0)) as f32, (height / f64::from(surface.1)) as f32];
        return Some(((0, 0, surface.0, surface.1), scale));
    }
    Some((present_rect(canvas, surface)?, [1.0; 2]))
}

/// The unrounded canvas extent inside an expanded surface, or `None` if no axis expands.
fn expanded_canvas(canvas: (u32, u32), surface: (u32, u32), fit: Fit) -> Option<(f64, f64)> {
    let width_product = u64::from(surface.0) * u64::from(canvas.1);
    let height_product = u64::from(surface.1) * u64::from(canvas.0);
    if width_product == 0 || height_product == 0 {
        return None;
    }
    let (width, height) = (f64::from(surface.0), f64::from(surface.1));
    if width_product > height_product && matches!(fit, Fit::ExpandHorizontal | Fit::ExpandBoth) {
        Some((f64::from(canvas.0) * height / f64::from(canvas.1), height))
    } else if height_product > width_product && matches!(fit, Fit::ExpandVertical | Fit::ExpandBoth) {
        Some((width, f64::from(canvas.1) * width / f64::from(canvas.0)))
    } else {
        None
    }
}

/// The extent of the scene target for a content rectangle of `rect` (width, height) drawn at `scale_milli` thousandths
/// of it: each side rounded to the nearest pixel and at least one. Above [`RENDER_SCALE_UNIT`] the target is larger than
/// the rectangle (supersampling). [`RENDER_SCALE_UNIT`] is the rectangle itself, so the default setting draws exactly
/// what the rectangle holds.
pub fn scene_extent(rect: (u32, u32), scale_milli: u32) -> (u32, u32) {
    let side = |length: u32| {
        let scaled = (u64::from(length) * u64::from(scale_milli) + u64::from(RENDER_SCALE_UNIT) / 2)
            / u64::from(RENDER_SCALE_UNIT);
        u32::try_from(scaled).unwrap_or(u32::MAX).max(1)
    };
    (side(rect.0), side(rect.1))
}

/// The largest scale, in thousandths and at most `requested`, whose [`scene_extent`] for `rect` satisfies `fits`. A scale
/// of [`RENDER_SCALE_UNIT`] or below is never reduced: its target is no larger than the rectangle, which the surface
/// already needs. Extents grow with the scale, so the search halves the range.
pub(crate) fn largest_fitting_scale(rect: (u32, u32), requested: u32, fits: impl Fn((u32, u32)) -> bool) -> u32 {
    if requested <= RENDER_SCALE_UNIT || fits(scene_extent(rect, requested)) {
        return requested;
    }
    let (mut fitting, mut failing) = (RENDER_SCALE_UNIT, requested);
    while failing - fitting > 1 {
        let middle = fitting + (failing - fitting) / 2;
        if fits(scene_extent(rect, middle)) {
            fitting = middle;
        } else {
            failing = middle;
        }
    }
    fitting
}

/// The canvas region `(x, y, width, height)` in surface pixels where overlays are laid out and clicks map:
/// [`present_rect`] for a boxed view, or the shader's continuous centred canvas region for an expanded view.
pub fn canvas_region(canvas: (u32, u32), surface: (u32, u32), fit: Fit) -> Option<(f64, f64, f64, f64)> {
    if let Some((width, height)) = expanded_canvas(canvas, surface, fit) {
        let x = (f64::from(surface.0) - width) / 2.0;
        let y = (f64::from(surface.1) - height) / 2.0;
        return Some((x, y, width, height));
    }
    let (x, y, w, h) = present_rect(canvas, surface)?;
    Some((f64::from(x), f64::from(y), f64::from(w), f64::from(h)))
}

#[cfg(test)]
mod tests {
    use super::{Fit, canvas_region, present_rect, scene_layout};

    #[test]
    fn identity_fills_the_surface() {
        for extent in [(640, 480), (800, 600), (1280, 1024)] {
            assert_eq!(present_rect(extent, extent), Some((0, 0, extent.0, extent.1)));
        }
    }

    #[test]
    fn wide_surface_pillarboxes_each_canvas_ratio() {
        assert_eq!(present_rect((640, 480), (1920, 1080)), Some((240, 0, 1440, 1080)));
        assert_eq!(present_rect((800, 600), (1920, 1080)), Some((240, 0, 1440, 1080)));
        assert_eq!(present_rect((1280, 1024), (1920, 1080)), Some((285, 0, 1350, 1080)));
    }

    #[test]
    fn portrait_surface_letterboxes() {
        assert_eq!(present_rect((640, 480), (1080, 1920)), Some((0, 555, 1080, 810)));
        // Odd bar total: the extra pixel goes to the far side.
        assert_eq!(present_rect((640, 480), (1080, 1921)), Some((0, 555, 1080, 810)));
    }

    #[test]
    fn huge_extents_do_not_overflow() {
        assert_eq!(present_rect((u32::MAX, u32::MAX - 1), (u32::MAX, u32::MAX)), Some((0, 0, u32::MAX, u32::MAX - 1)));
    }

    #[test]
    fn zero_or_degenerate_extents_have_no_rect() {
        assert_eq!(present_rect((0, 480), (100, 100)), None);
        assert_eq!(present_rect((640, 0), (100, 100)), None);
        assert_eq!(present_rect((640, 480), (0, 100)), None);
        assert_eq!(present_rect((640, 480), (100, 0)), None);
        // Fitted height rounds to zero.
        assert_eq!(present_rect((1000, 1), (1, 100)), None);
    }

    #[test]
    fn bars_layout_is_the_content_rectangle_with_unit_scale() {
        for surface in [(1920, 1080), (1080, 1920), (1280, 1024), (3440, 1440)] {
            let (rect, scale) = scene_layout((1280, 1024), surface, Fit::Letterbox).unwrap();
            assert_eq!((Some(rect), scale), (present_rect((1280, 1024), surface), [1.0; 2]));
        }
    }

    #[test]
    fn expand_uses_the_whole_wider_surface_and_scales_clip_x_by_the_aspect_ratio() {
        let (rect, scale) = scene_layout((1280, 1024), (2560, 1440), Fit::ExpandHorizontal).unwrap();
        assert_eq!(rect, (0, 0, 2560, 1440));
        assert_eq!(scale, [1800.0 / 2560.0, 1.0]);
        assert_eq!(scene_layout((800, 600), (1920, 1080), Fit::ExpandHorizontal).unwrap().1, [0.75, 1.0]);
        assert_eq!(
            canvas_region((1280, 1024), (2560, 1440), Fit::ExpandHorizontal),
            Some((380.0, 0.0, 1800.0, 1440.0))
        );
    }

    #[test]
    fn expand_region_is_the_continuous_centre_the_shader_uses() {
        assert_eq!(
            canvas_region((1280, 1024), (1921, 1080), Fit::ExpandHorizontal),
            Some((285.5, 0.0, 1350.0, 1080.0))
        );
        assert_eq!(canvas_region((1280, 1024), (1921, 1080), Fit::Letterbox), Some((285.0, 0.0, 1350.0, 1080.0)));
        let width = 800.0f64 * 1081.0 / 600.0;
        assert_eq!(
            canvas_region((800, 600), (1920, 1081), Fit::ExpandHorizontal),
            Some(((1920.0 - width) / 2.0, 0.0, width, 1081.0))
        );
    }

    #[test]
    fn expand_falls_back_to_bars_unless_strictly_wider() {
        for surface in [(1280, 1024), (1080, 1920), (1000, 1000), (1279, 1024)] {
            assert_eq!(
                scene_layout((1280, 1024), surface, Fit::ExpandHorizontal),
                scene_layout((1280, 1024), surface, Fit::Letterbox)
            );
        }
        assert_eq!(scene_layout((640, 480), (0, 100), Fit::ExpandHorizontal), None);
    }

    #[test]
    fn expansion_fills_only_the_enabled_axes_without_distorting_the_canvas() {
        let canvas = (800, 600);
        for (fit, surface, rect, scale, region) in [
            (Fit::ExpandVertical, (800, 1201), (0, 0, 800, 1201), [1.0, 600.0 / 1201.0], (0.0, 300.5, 800.0, 600.0)),
            (Fit::ExpandBoth, (800, 1201), (0, 0, 800, 1201), [1.0, 600.0 / 1201.0], (0.0, 300.5, 800.0, 600.0)),
            (Fit::ExpandVertical, (1600, 600), (400, 0, 800, 600), [1.0, 1.0], (400.0, 0.0, 800.0, 600.0)),
            (Fit::ExpandBoth, (1600, 600), (0, 0, 1600, 600), [0.5, 1.0], (400.0, 0.0, 800.0, 600.0)),
            (Fit::ExpandBoth, (800, 600), (0, 0, 800, 600), [1.0, 1.0], (0.0, 0.0, 800.0, 600.0)),
        ] {
            assert_eq!(scene_layout(canvas, surface, fit), Some((rect, scale)), "{fit:?} at {surface:?}");
            assert_eq!(canvas_region(canvas, surface, fit), Some(region), "{fit:?} at {surface:?}");
        }
    }

    #[test]
    fn the_scene_extent_rounds_each_side_and_never_leaves_a_pixel() {
        use super::{RENDER_SCALE_UNIT, scene_extent};
        for rect in [(1920, 1080), (1, 1), (7, 3), (u32::MAX, u32::MAX)] {
            assert_eq!(scene_extent(rect, RENDER_SCALE_UNIT), rect, "full scale is the rectangle");
        }
        assert_eq!(scene_extent((1920, 1080), 500), (960, 540));
        assert_eq!(scene_extent((1920, 1080), 750), (1440, 810));
        assert_eq!(scene_extent((1281, 1025), 500), (641, 513), "halves round up");
        assert_eq!(scene_extent((1280, 1024), 333), (426, 341), "to the nearest pixel");
        assert_eq!(scene_extent((3, 2), 250), (1, 1), "at least one pixel");
        assert_eq!(scene_extent((1, 1), 1), (1, 1));
        assert_eq!(scene_extent((1920, 1080), 2000), (3840, 2160), "above 1 the target is larger than the rectangle");
        assert_eq!(scene_extent((1920, 1080), 1500), (2880, 1620));
        assert_eq!(scene_extent((1281, 1025), 1250), (1601, 1281), "to the nearest pixel");
        assert_eq!(scene_extent((1, 1), 1400), (1, 1));
        assert_eq!(scene_extent((u32::MAX, 2), 2000), (u32::MAX, 4), "a side never overflows");
    }

    #[test]
    fn the_largest_scale_that_fits_is_the_request_or_the_biggest_below_it() {
        use super::{largest_fitting_scale, scene_extent};
        let within = |limit: u32| move |(width, height): (u32, u32)| width <= limit && height <= limit;
        let rect = (1920, 1080);
        let table = [
            ("everything fits", 2000, 16384, 2000),
            ("exactly the limit", 2000, 3840, 2000),
            ("one pixel over", 2000, 3839, 1999),
            ("a limit between 1.5 and 2", 2000, 3000, 1562),
            ("no room above 1", 2000, 1920, 1000),
            ("below 1 is never reduced", 500, 1, 500),
            ("1 is never reduced", 1000, 1, 1000),
        ];
        for (name, requested, limit, expected) in table {
            let scale = largest_fitting_scale(rect, requested, within(limit));
            assert_eq!(scale, expected, "{name}");
            if scale > 1000 && scale < requested {
                assert!(scene_extent(rect, scale).0 <= limit, "{name}: the result fits");
                assert!(scene_extent(rect, scale + 1).0 > limit, "{name}: one more does not");
            }
        }
    }
}
