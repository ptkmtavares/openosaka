//! A balloon written out of a mod's words: the size of its picture and where the box that holds the lines stands in it,
//! in pixels of the interface's canvas, 480 high. The renderer draws the picture. Not in the original.

use openosaka_content::font::advance_width;
use openosaka_rules::tables::BalloonStyle;

/// The em the words are set at, in canvas pixels: readable on a canvas 480 high.
pub const BALLOON_TEXT_SIZE: f32 = 18.0;
/// Height of a line's row in the box.
pub const BALLOON_LINE_HEIGHT: f32 = 24.0;
/// The widest a balloon is drawn: the narrowest canvas, that of the 5:4 resolution, is 600 pixels wide.
const MAX_WIDTH: f32 = 600.0;
/// Radius of the circles a thought's cloud is made of, which reach this far out of its box.
pub const CLOUD_BUMP: f32 = 11.0;
/// Space kept left and right of the words, and above and below the lines.
const PADDING: [f32; 2] = [14.0, 8.0];
/// The narrowest box, which holds the tail between its rounded corners.
const MIN_BODY_WIDTH: f32 = 52.0;
/// Pixels kept clear around the drawing, for its smoothed edge.
const EDGE: f32 = 1.0;
/// Height of the tail below a said balloon's box.
const TAIL: f32 = 14.0;
/// Height of the two small circles below a thought's cloud.
const TRAIL: f32 = 23.0;

/// The balloon of one speech written out of words.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBalloon {
    /// The speech's name, `<mod>:<slug>`.
    pub name: String,
    /// The lines, top to bottom.
    pub lines: Vec<String>,
    /// The balloon around them.
    pub style: BalloonStyle,
    /// Width and height of the whole picture, in canvas pixels. The tail or the last circle ends in the middle of the
    /// bottom edge.
    pub size: [u32; 2],
    /// Left, top, right and bottom of the box that holds the lines.
    pub body: [f32; 4],
}

impl TextBalloon {
    /// The balloon around `lines`, as wide as the longest and as high as their number.
    pub fn new(name: &str, lines: &[String], style: BalloonStyle) -> Self {
        let widest = lines.iter().map(|line| advance_width(line) * BALLOON_TEXT_SIZE).fold(0.0, f32::max);
        let height = lines.len() as f32 * BALLOON_LINE_HEIGHT + 2.0 * PADDING[1];
        let (margin, below) = match style {
            BalloonStyle::Say => (EDGE, TAIL + EDGE),
            BalloonStyle::Think => (CLOUD_BUMP + EDGE, CLOUD_BUMP + TRAIL),
        };
        let width = (widest + 2.0 * PADDING[0]).ceil().clamp(MIN_BODY_WIDTH, MAX_WIDTH - 2.0 * margin);
        Self {
            name: name.to_owned(),
            lines: lines.to_vec(),
            style,
            size: [(width + 2.0 * margin) as u32, (margin + height + below) as u32],
            body: [margin, margin, margin + width, margin + height],
        }
    }

    /// The width the box has for a line; a longer one is condensed to it.
    pub fn line_width(&self) -> f32 {
        self.body[2] - self.body[0] - 2.0 * PADDING[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box grows with the longest line and the number of lines, and a line too long for the canvas does not widen it
    /// past the limit.
    #[test]
    fn a_balloon_takes_the_size_of_its_text() {
        let size = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|&line| line.to_owned()).collect();
            TextBalloon::new("m:s", &lines, BalloonStyle::Say).size
        };
        let [short, high] = size(&["hi"]);
        let [long, higher] = size(&["hi", "Merry Christmas!", "bye"]);
        assert!(long > short + 90, "{short} {long}");
        assert_eq!(higher - high, 2 * BALLOON_LINE_HEIGHT as u32);
        for style in [BalloonStyle::Say, BalloonStyle::Think] {
            let long = TextBalloon::new("m:s", &["漢".repeat(40)], style);
            assert_eq!(long.size[0], MAX_WIDTH as u32, "{style:?}");
            assert!(long.line_width() < MAX_WIDTH && long.line_width() > 500.0, "{style:?}");
        }
        // Even one narrow letter leaves room for the tail.
        assert!(size(&["."])[0] >= MIN_BODY_WIDTH as u32);
    }
}
