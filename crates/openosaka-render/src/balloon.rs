//! The picture of a speech written out of words: a white shape with a dark outline, the lines in the same ink. It is
//! drawn at several texels per canvas pixel with a mip chain below, so it stays sharp on a large window and smooth on
//! a small one. The shapes are signed distances, negative inside, evaluated once per texel.

use openosaka_content::DecodedTexture;
use openosaka_scene::BalloonStyle;
use openosaka_scene::scene::{BALLOON_LINE_HEIGHT, BALLOON_LINE_WIDTH, BALLOON_TEXT_SIZE, CLOUD_BUMP, TextBalloon};

use crate::text::{Coverage, fonts, rasterize};

/// Texels drawn per canvas pixel: one to one on a surface 1920 pixels high.
const TEXELS_PER_PIXEL: f32 = 4.0;
/// Mip levels kept, down to one texel for two canvas pixels.
const LEVELS: u32 = 4;
/// The dark of the outline and the words.
const INK: [u8; 3] = [38, 32, 40];
/// Width of the outline, in canvas pixels, inside the shape's edge.
const OUTLINE: f32 = 2.0;
/// Radius of a said balloon's corners.
const CORNER: f32 = 16.0;
/// Left and right ends of the tail's base, from the middle of the balloon; it leans from there to the tip in the middle.
const TAIL_BASE: [f32; 2] = [-5.0, 11.0];
/// Distance between the circles of a cloud, which gives it its scallops.
const BUMP_SPACING: f32 = 20.0;
/// The two circles under a thought: right of the middle, below the box, and radius. The second ends the picture.
const BUBBLES: [[f32; 3]; 2] = [[8.0, CLOUD_BUMP + 8.0, 6.0], [0.0, CLOUD_BUMP + 18.0, 4.0]];
/// Where the baseline of a line stands under the middle of its row, in ems: the middle of a capital or a kana.
const BASELINE: f32 = 0.36;
/// Bytes of one RGBA pixel.
const PIXEL: usize = 4;

type Point = [f32; 2];

/// Distance to the box `[left, top, right, bottom]` with corners of `radius`.
fn rounded_box([x, y]: Point, [left, top, right, bottom]: [f32; 4], radius: f32) -> f32 {
    let q = [
        (x - (left + right) * 0.5).abs() - (right - left) * 0.5 + radius,
        (y - (top + bottom) * 0.5).abs() - (bottom - top) * 0.5 + radius,
    ];
    q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - radius
}

fn circle([x, y]: Point, [at_x, at_y]: Point, radius: f32) -> f32 {
    (x - at_x).hypot(y - at_y) - radius
}

fn triangle(p: Point, corners: [Point; 3]) -> f32 {
    let cross = |a: Point, b: Point| a[0] * b[1] - a[1] * b[0];
    let [a, b, c] = corners;
    let orientation = cross([b[0] - a[0], b[1] - a[1]], [a[0] - c[0], a[1] - c[1]]).signum();
    // The squared distance to each side, and the side of its line the point is on.
    let (mut nearest, mut side) = (f32::MAX, f32::MAX);
    for (from, to) in [(a, b), (b, c), (c, a)] {
        let edge = [to[0] - from[0], to[1] - from[1]];
        let v = [p[0] - from[0], p[1] - from[1]];
        let t = ((v[0] * edge[0] + v[1] * edge[1]) / (edge[0] * edge[0] + edge[1] * edge[1])).clamp(0.0, 1.0);
        let off = [v[0] - edge[0] * t, v[1] - edge[1] * t];
        nearest = nearest.min(off[0] * off[0] + off[1] * off[1]);
        side = side.min(orientation * cross(v, edge));
    }
    -nearest.sqrt() * side.signum()
}

/// The distance to the whole balloon's outline at `p`.
fn shape(balloon: &TextBalloon, p: Point) -> f32 {
    let [left, top, right, bottom] = balloon.body;
    let middle = (left + right) * 0.5;
    match balloon.style {
        BalloonStyle::Say => {
            let corner = CORNER.min((bottom - top) * 0.5);
            // The base is inside the box, so no outline crosses where the tail leaves it.
            let base = bottom - 2.0 * OUTLINE;
            let tip = [middle, balloon.size[1] as f32 - 1.0];
            let tail = triangle(p, [[middle + TAIL_BASE[0], base], [middle + TAIL_BASE[1], base], tip]);
            rounded_box(p, balloon.body, corner).min(tail)
        }
        BalloonStyle::Think => {
            // Of the circles spaced evenly along a side, the one nearest along it is the nearest.
            let along = |at: f32, from: f32, to: f32| {
                let count = ((to - from) / BUMP_SPACING).round().max(1.0);
                let step = (to - from) / count;
                from + ((at - from) / step).round().clamp(0.0, count) * step
            };
            let [x, y] = [along(p[0], left, right), along(p[1], top, bottom)];
            let cloud = [[x, top], [x, bottom], [left, y], [right, y]]
                .into_iter()
                .fold(rounded_box(p, balloon.body, 0.0), |d, at| d.min(circle(p, at, CLOUD_BUMP)));
            BUBBLES
                .into_iter()
                .fold(cloud, |d, [aside, below, radius]| d.min(circle(p, [middle + aside, bottom + below], radius)))
        }
    }
}

/// The coverage of the lines on a picture of `width` by `height` texels, `scale` to a canvas pixel.
fn lines(balloon: &TextBalloon, width: usize, height: usize, scale: f32) -> Coverage {
    let mut coverage = Coverage { width, height, values: vec![0; width * height] };
    let mut fonts = fonts();
    let [left, top, right, bottom] = balloon.body;
    let first = top + (bottom - top - balloon.lines.len() as f32 * BALLOON_LINE_HEIGHT) * 0.5;
    for (index, line) in balloon.lines.iter().enumerate() {
        let Some(mut ink) = rasterize(&mut fonts, line, BALLOON_TEXT_SIZE * scale) else { continue };
        let room = (BALLOON_LINE_WIDTH * scale) as usize;
        if ink.coverage.width > room {
            ink.coverage = ink.coverage.resized(room, ink.coverage.height);
        }
        let baseline = first + (index as f32 + 0.5) * BALLOON_LINE_HEIGHT + BASELINE * BALLOON_TEXT_SIZE;
        let across = (left + right) * 0.5 * scale - ink.coverage.width as f32 * 0.5;
        coverage.stamp(&ink.coverage, across.round() as i32, (baseline * scale).round() as i32 + ink.top);
    }
    coverage
}

/// The level below `pixels` of `width` by `height`: each pixel the mean of four, their colours weighted by alpha.
fn halved(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let (half_width, half_height) = ((width / 2).max(1), (height / 2).max(1));
    let mut half = Vec::with_capacity(half_width * half_height * PIXEL);
    for y in 0..half_height {
        for x in 0..half_width {
            let (mut color, mut alpha) = ([0u32; 3], 0u32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let at = ((y * 2 + dy).min(height - 1) * width + (x * 2 + dx).min(width - 1)) * PIXEL;
                let weight = u32::from(pixels[at + 3]);
                for (sum, &channel) in color.iter_mut().zip(&pixels[at..at + 3]) {
                    *sum += u32::from(channel) * weight;
                }
                alpha += weight;
            }
            // A clear pixel keeps the ink's colour, which the filtering at the edge reads.
            let mean = |sum: u32, ink: u8| (sum + alpha / 2).checked_div(alpha).map_or(ink, |mean| mean as u8);
            half.extend(color.into_iter().zip(INK).map(|(sum, ink)| mean(sum, ink)));
            half.push(((alpha + 2) / 4) as u8);
        }
    }
    half
}

/// The picture of `balloon`, no side longer than `max_side` texels.
pub(crate) fn compose(balloon: &TextBalloon, max_side: u32) -> DecodedTexture {
    let [canvas_width, canvas_height] = balloon.size;
    let scale = TEXELS_PER_PIXEL.min(max_side as f32 / canvas_width.max(canvas_height) as f32);
    let [width, height] = balloon.size.map(|side| ((side as f32 * scale).ceil() as u32).min(max_side));
    let (columns, rows) = (width as usize, height as usize);
    let text = lines(balloon, columns, rows, scale);
    let mut pixels = Vec::with_capacity(columns * rows * PIXEL);
    for (at, &written) in text.values.iter().enumerate() {
        let p = [((at % columns) as f32 + 0.5) / scale, ((at / columns) as f32 + 0.5) / scale];
        let distance = shape(balloon, p);
        // A distance in texels of half a texel either way is the smoothed edge.
        let inside = |depth: f32| (0.5 - (distance + depth) * scale).clamp(0.0, 1.0);
        let white = inside(OUTLINE) * (1.0 - f32::from(written) / 255.0);
        pixels.extend(INK.map(|ink| (f32::from(ink) + f32::from(255 - ink) * white).round() as u8));
        pixels.push((inside(0.0) * 255.0).round() as u8);
    }
    let levels = LEVELS.min(width.max(height).ilog2() + 1);
    let mut mips = Vec::with_capacity(levels as usize);
    mips.push(pixels);
    for level in 1..levels {
        let below = halved(&mips[mips.len() - 1], columns >> (level - 1), rows >> (level - 1));
        mips.push(below);
    }
    DecodedTexture { width, height, mips }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balloon(lines: &[&str], style: BalloonStyle) -> TextBalloon {
        let lines: Vec<String> = lines.iter().map(|&line| line.to_owned()).collect();
        TextBalloon::new("m:s", &lines, style)
    }

    /// The pixel of the picture's first level at the canvas point `p`.
    fn pixel(picture: &DecodedTexture, p: Point) -> [u8; 4] {
        let [x, y] = p.map(|v| (v * TEXELS_PER_PIXEL) as usize);
        let at = (y * picture.width as usize + x) * PIXEL;
        picture.mips[0][at..at + PIXEL].try_into().unwrap()
    }

    /// Whether the box of `balloon` holds ink in the row of line `index`, clear of the outline.
    fn written(picture: &DecodedTexture, balloon: &TextBalloon, index: u32) -> bool {
        let [left, top, right, _] = balloon.body;
        let row = top + 8.0 + index as f32 * BALLOON_LINE_HEIGHT;
        let columns = (left + 6.0) as u32..(right - 6.0) as u32;
        columns.flat_map(|x| (row as u32 + 4..row as u32 + 20).map(move |y| [x as f32, y as f32])).any(|p| {
            let [red, .., alpha] = pixel(picture, p);
            alpha == 255 && red < 100
        })
    }

    /// Both balloons are white inside a dark outline, clear outside, end in the middle of their bottom edge, and have
    /// the ink of each line in its row.
    #[test]
    fn a_balloon_has_its_words_inside_a_white_shape_with_a_dark_outline() {
        let check = |style: BalloonStyle| {
            let balloon = balloon(&["Hello!", "  ", "こんにちは"], style);
            let picture = compose(&balloon, 8192);
            let [width, height] = balloon.size.map(|side| side as f32);
            let [left, top, _, bottom] = balloon.body;
            assert_eq!((picture.width, picture.height), (balloon.size[0] * 4, balloon.size[1] * 4), "{style:?}");
            assert!(written(&picture, &balloon, 0), "{style:?}: the first line");
            assert!(!written(&picture, &balloon, 1), "{style:?}: the blank line");
            assert!(written(&picture, &balloon, 2), "{style:?}: the last line");
            let middle_row = (top + bottom) * 0.5;
            assert_eq!(pixel(&picture, [left + 5.0, middle_row]), [255; 4], "{style:?}: the fill");
            let outline = (0..16).map(|x| pixel(&picture, [x as f32, top + 20.0])).find(|&[.., alpha]| alpha == 255);
            assert_eq!(outline, Some([INK[0], INK[1], INK[2], 255]), "{style:?}: the edge is ink");
            for corner in [[0.0, 0.0], [width - 1.0, 0.0], [0.0, height - 1.0], [width - 1.0, height - 1.0]] {
                assert_eq!(pixel(&picture, corner)[3], 0, "{style:?}: {corner:?} is clear");
            }
            assert!(pixel(&picture, [width * 0.5, height - 2.5])[3] > 0, "{style:?}: the end over her head");
        };
        check(BalloonStyle::Say);
        check(BalloonStyle::Think);
    }

    /// The levels below halve the picture, and a picture is kept within the device's texture size.
    #[test]
    fn a_balloon_has_a_mip_chain_and_fits_the_device() {
        let balloon = balloon(&[&"W".repeat(40)], BalloonStyle::Say);
        let picture = compose(&balloon, 1024);
        assert_eq!(picture.width, 1024);
        assert_eq!(picture.mips.len(), LEVELS as usize);
        for (level, data) in picture.mips.iter().enumerate() {
            let [width, height] = [picture.width, picture.height].map(|side| (side >> level) as usize);
            assert_eq!(data.len(), width * height * PIXEL, "level {level}");
        }
    }
}
