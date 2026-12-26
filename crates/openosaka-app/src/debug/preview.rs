//! `debug preview`: a contact sheet of one action, script or item with the installed mods, or of the faces on her. She
//! is put on open floor facing the camera, which is held still, so every cell has the same framing: the union of where
//! she is over the frames. Each cell is numbered with its update after the start, with the degrees she is turned for an
//! item on her, or with its face. A room object is framed by what differs between the room without and with it. A
//! close-up cuts every cell to the same size around her head or feet in that frame and enlarges it.
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use openosaka_config::cli::SettingsArgs;
use openosaka_scene::scene::CAMERA_EYE;
use serde_json::{Value, json};

use super::{
    client::Client,
    engine::{Output, Request, Setup},
    world::{Run, Start, call_tool, json_of},
};
use crate::{
    debug_args::{CloseUp, PreviewArgs},
    png::Rgba,
};

/// Longest action or script a preview follows to its end: two minutes of the game clock.
const MAX_UPDATES: u64 = 7200;

/// The `stand` clip's duration token that only brings her to her feet, so that nothing starts from the pose the world
/// happened to begin with.
const STAND_UP: &str = "100t";

/// The sides an item she wears is seen from, degrees after `--turn`.
const SIDES: [f32; 4] = [0.0, 90.0, 180.0, 270.0];

/// Most cells in a row of the sheet.
const COLUMNS: usize = 4;

/// Pixels between the cells of the sheet and around them.
const GAP: u32 = 4;

/// The sheet's background.
const BACKGROUND: [u8; 4] = [32, 32, 32, 255];

/// A cell lower than this is drawn twice as large.
const SMALL_CELL: u32 = 240;

/// A close-up is enlarged by whole factors until its cell is at least this tall.
const CLOSE_HEIGHT: u32 = 300;

/// Margin around the drawn part of a close-up, as a fraction of its height, and the fewest pixels of it.
const CLOSE_MARGIN: f32 = 0.08;
const CLOSE_MARGIN_MIN: u32 = 4;

/// Margins around the box of her joints, as fractions of its height: her head reaches well above the highest joint,
/// hands and hair past the outermost ones, her soles just below the lowest.
const MARGIN_TOP: f32 = 0.45;
const MARGIN_SIDE: f32 = 0.3;
const MARGIN_BOTTOM: f32 = 0.12;

/// Margin around a room object, in pixels.
const OBJECT_MARGIN: u32 = 16;

/// Channel difference from which a pixel counts as changed between the room without and with an object.
const CHANGED: u8 = 8;

/// One frame of the preview.
struct Shot {
    /// The number drawn on the cell; `None` for a cell that needs none.
    label: Option<u64>,
    /// The file of the whole frame under `frames/`.
    file: String,
    frame: Rgba,
    /// Where her joints are, `[x, y, width, height]`.
    actor: Option<[u32; 4]>,
    /// Where her drawn head and feet are.
    head: Option<[u32; 4]>,
    feet: Option<[u32; 4]>,
}

/// `debug preview`.
pub(crate) fn run(settings_args: &SettingsArgs, args: PreviewArgs) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(openosaka_config::Mode::Window))?;
    let frames = args.out.join("frames");
    fs::create_dir_all(&frames).map_err(|error| format!("{}: {error}", frames.display()))?;
    let client = Client::start(Setup::new(&settings, settings_args.config.clone()))?;
    // A face is what a face preview is of, so it looks at her head unless told otherwise.
    let close = args.close.or((!args.face.is_empty() && !args.whole).then_some(CloseUp::Head));
    let preview = Preview { client: &client, args: &args };
    let (shots, crop) = match &args.item {
        Some(key) => preview.item(key)?,
        None => {
            let shots = if args.face.is_empty() { preview.timed()? } else { preview.faces()? };
            let crop = around_actor(&shots);
            (shots, crop)
        }
    };
    let mods = json_of(client.call(Request::State)?)?["mods"].take();
    drop(client);
    let crops = match close {
        Some(part) => {
            let parts: Vec<_> = shots
                .iter()
                .map(|shot| match part {
                    CloseUp::Head => shot.head,
                    CloseUp::Feet => shot.feet,
                })
                .collect();
            let frame = shots.first().map_or((0, 0), |shot| shot.frame.dimensions());
            close_crops(&parts, frame)
        }
        None => vec![crop.filter(|_| !args.whole); shots.len()],
    };
    write(&args.out, &shots, &crops, close.is_some(), &mods)?;
    println!("{}", args.out.display());
    Ok(())
}

struct Preview<'a> {
    client: &'a Client,
    args: &'a PreviewArgs,
}

impl<'a> Preview<'a> {
    /// A new world with her on the spot, turned `turn` degrees from the camera, doing nothing.
    fn stage(&self, turn: f32) -> Result<Run<'a>, String> {
        // The automatic camera follows her: held still, the frames compare.
        let mut options = vec![("automatic_camera".to_owned(), "false".to_owned())];
        options.extend(self.args.world.options.iter().cloned());
        let mut run = Run::start(
            self.client,
            &Start {
                command: "debug preview",
                seed: self.args.seed,
                canvas: self.args.world.canvas,
                options: &options,
                scenario: &[],
                scenario_out: Path::new(""),
            },
        )?;
        call_tool(self.client, "set_autonomy", json!({ "enabled": false }))?;
        for key in &self.args.grant {
            call_tool(self.client, "item_grant", json!({ "key": key }))?;
        }
        self.place(&mut run, turn)?;
        Ok(run)
    }

    /// Puts her on the spot, standing and idle, turned `turn` degrees from the camera.
    fn place(&self, run: &mut Run<'_>, turn: f32) -> Result<(), String> {
        call_tool(self.client, "force_action", json!({ "action": "stand", "params": [STAND_UP] }))?;
        run_until_idle(run)?;
        // Placed once she has stood: getting up can move and turn her.
        let [x, z] = self.args.at;
        let towards_camera = (CAMERA_EYE[0] - x).atan2(CAMERA_EYE[1] - z);
        let heading = towards_camera + turn.to_radians();
        call_tool(self.client, "set_actor", json!({ "position": [x, z], "heading": heading }))?;
        step(run, 1)
    }

    fn shot(&self, label: Option<u64>, file: String) -> Result<Shot, String> {
        match self.client.call(Request::Capture)? {
            Output::Image { png, info } => {
                let path = self.args.out.join("frames").join(&file);
                fs::write(&path, &png).map_err(|error| format!("{}: {error}", path.display()))?;
                let frame = Rgba::decode(&png).map_err(|error| format!("decoding the captured frame: {error}"))?;
                let rect = |name: &str| serde_json::from_value(info[name].clone()).ok().flatten();
                Ok(Shot { label, file, frame, actor: rect("actor"), head: rect("head"), feet: rect("feet") })
            }
            Output::Json(_) => Err("the capture did not return an image".into()),
        }
    }

    /// Queues the action or script the preview is of.
    fn trigger(&self) -> Result<(), String> {
        if let Some(script) = &self.args.script {
            return call_tool(self.client, "force_script", json!({ "script": script, "timing": "next" }));
        }
        let params: Vec<String> = self.args.duration.iter().map(|ms| format!("{ms}t")).collect();
        let action = self.args.action.as_deref().unwrap_or_default();
        call_tool(self.client, "force_action", json!({ "action": action, "params": params, "timing": "next" }))
    }

    /// The updates after the start to draw: `--frames`, else `--count` of them spread until she is idle again.
    fn offsets(&self) -> Result<Vec<u64>, String> {
        if !self.args.frames.is_empty() {
            let mut frames = self.args.frames.clone();
            frames.sort_unstable();
            frames.dedup();
            return Ok(frames);
        }
        let mut run = self.stage(self.args.turn)?;
        self.trigger()?;
        let length = run_until_idle(&mut run)?;
        eprintln!("it takes {length} updates");
        Ok(spread(length, u64::from(self.args.count)))
    }

    fn timed(&self) -> Result<Vec<Shot>, String> {
        let offsets = self.offsets()?;
        let mut run = self.stage(self.args.turn)?;
        let start = run.updates();
        self.trigger()?;
        offsets
            .into_iter()
            .map(|offset| {
                run.step_to(start + offset)?;
                self.shot(Some(offset), format!("u{offset}.png"))
            })
            .collect()
    }

    /// One frame per face of `--face`, held on her as she stands.
    fn faces(&self) -> Result<Vec<Shot>, String> {
        let mut run = self.stage(self.args.turn)?;
        let mut faces = Vec::new();
        for face in &self.args.face {
            if face == "all" {
                let declared = json_of(self.client.call(super::params::list_faces())?)?;
                let slots = declared.as_array().into_iter().flatten().map(|face| face["slot"].to_string());
                faces.extend(slots);
            } else {
                faces.push(face.clone());
            }
        }
        faces
            .iter()
            .map(|face| {
                // Refuses a face that does not exist, naming those that do.
                call_tool(self.client, "set_face", json!({ "face": face }))?;
                step(&mut run, 1)?;
                let slot = json_of(self.client.call(Request::State)?)?["face"]["slot"]
                    .as_u64()
                    .ok_or_else(|| format!("she shows no face after set_face {face}"))?;
                self.shot(Some(slot), format!("face{slot}.png"))
            })
            .collect()
    }

    fn item(&self, key: &str) -> Result<(Vec<Shot>, Option<[u32; 4]>), String> {
        let mut run = self.stage(self.args.turn)?;
        // Refuses a key that does not exist, naming those that do.
        call_tool(self.client, "item_grant", json!({ "key": key }))?;
        let items = json_of(self.client.call(super::params::list_items())?)?;
        let item = items
            .as_array()
            .and_then(|items| items.iter().find(|item| item["key"] == key))
            .ok_or_else(|| format!("item {key:?} is not listed"))?;
        if item["ending"] == true {
            return Err(format!("{key} is the ending: it has nothing to preview"));
        }
        if item["wearable"] == true {
            call_tool(self.client, "item_wear", json!({ "key": key }))?;
        } else if item["clothing"] == true {
            call_tool(self.client, "force_action", json!({ "action": "changeCloth", "params": [key] }))?;
            step(&mut run, 1)?;
            run_until_idle(&mut run)?;
        } else {
            if self.args.close.is_some() {
                return Err(format!("--close frames her, and {key} is a room object"));
            }
            return self.room_object(key);
        }
        let mut shots = Vec::new();
        for side in SIDES {
            self.place(&mut run, self.args.turn + side)?;
            let degrees = (self.args.turn + side).rem_euclid(360.0).round() as u64;
            shots.push(self.shot(Some(degrees), format!("turn{degrees}.png"))?);
        }
        let crop = around_actor(&shots);
        Ok((shots, crop))
    }

    /// The room without and with `key`, at the same update of two worlds, so that only the object differs.
    fn room_object(&self, key: &str) -> Result<(Vec<Shot>, Option<[u32; 4]>), String> {
        let mut shots = Vec::new();
        for (tool, file) in [("item_revoke", "without.png"), ("item_grant", "with.png")] {
            let mut run = self.stage(self.args.turn)?;
            call_tool(self.client, tool, json!({ "key": key }))?;
            step(&mut run, 1)?;
            shots.push(self.shot(None, file.to_owned())?);
        }
        let crop = changed(&shots[0].frame, &shots[1].frame);
        if crop.is_none() {
            eprintln!("{key} changes nothing the camera sees from where it starts: the sheet keeps the whole frame");
        }
        Ok((shots, crop))
    }
}

fn step(run: &mut Run<'_>, updates: u64) -> Result<(), String> {
    run.step_to(run.updates() + updates)
}

/// Steps until no action runs or waits, and says how many updates that took.
fn run_until_idle(run: &mut Run<'_>) -> Result<u64, String> {
    let start = run.updates();
    while run.updates() - start < MAX_UPDATES {
        step(run, 1)?;
        if run.state["action"].is_null() && run.state["queue"].as_array().is_some_and(Vec::is_empty) {
            return Ok((run.updates() - start - 1).max(1));
        }
    }
    eprintln!("it was still running after {MAX_UPDATES} updates; the frames are spread over those");
    Ok(MAX_UPDATES)
}

/// `count` updates from 1 to `length`, evenly spread and without repeats.
fn spread(length: u64, count: u64) -> Vec<u64> {
    let steps = count.saturating_sub(1).max(1);
    let mut offsets: Vec<u64> = (0..count).map(|index| 1 + index * length.saturating_sub(1) / steps).collect();
    offsets.dedup();
    offsets
}

/// The union of where she is over `shots`, with the margins her body needs around her joints.
fn around_actor(shots: &[Shot]) -> Option<[u32; 4]> {
    let [left, top, right, bottom] = shots
        .iter()
        .filter_map(|shot| shot.actor)
        .map(|[x, y, width, height]| [x, y, x + width, y + height])
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
    let (frame_width, frame_height) = shots.first()?.frame.dimensions();
    let height = (bottom - top) as f32;
    let margin = |fraction: f32| (height * fraction) as u32;
    let x = left.saturating_sub(margin(MARGIN_SIDE));
    let y = top.saturating_sub(margin(MARGIN_TOP));
    let right = (right + margin(MARGIN_SIDE)).min(frame_width);
    let bottom = (bottom + margin(MARGIN_BOTTOM)).min(frame_height);
    (right > x && bottom > y).then(|| [x, y, right - x, bottom - y])
}

/// The cells of a close-up: all of one size, the largest of `parts` with its margin, each centred on the part of its
/// frame (on the frame's middle where she is not drawn). `None` for every cell when no frame draws the part.
fn close_crops(parts: &[Option<[u32; 4]>], (frame_width, frame_height): (u32, u32)) -> Vec<Option<[u32; 4]>> {
    let largest = parts
        .iter()
        .flatten()
        .map(|&[_, _, width, height]| {
            let margin = ((height as f32 * CLOSE_MARGIN) as u32).max(CLOSE_MARGIN_MIN);
            [width + 2 * margin, height + 2 * margin]
        })
        .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])]);
    let Some([width, height]) = largest else { return vec![None; parts.len()] };
    let (width, height) = (width.min(frame_width), height.min(frame_height));
    parts
        .iter()
        .map(|part| {
            let (x, y) = part
                .map_or((frame_width / 2, frame_height / 2), |[x, y, width, height]| (x + width / 2, y + height / 2));
            let start = |centre: u32, size: u32, frame: u32| centre.saturating_sub(size / 2).min(frame - size);
            Some([start(x, width, frame_width), start(y, height, frame_height), width, height])
        })
        .collect()
}

/// The rectangle that holds the pixels where `a` and `b` differ, with a margin; `None` when they do not.
fn changed(a: &Rgba, b: &Rgba) -> Option<[u32; 4]> {
    let (width, height) = a.dimensions();
    let [left, top, right, bottom] = a
        .pixels()
        .filter(|&(x, y, pixel)| pixel.iter().zip(b.pixel(x, y)).any(|(&one, other)| one.abs_diff(other) >= CHANGED))
        .map(|(x, y, _)| [x, y, x + 1, y + 1])
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
    let (x, y) = (left.saturating_sub(OBJECT_MARGIN), top.saturating_sub(OBJECT_MARGIN));
    Some([x, y, (right + OBJECT_MARGIN).min(width) - x, (bottom + OBJECT_MARGIN).min(height) - y])
}

/// Writes `sheet.png` and `sheet.json`; `crops` has the cut of each shot, all of one size.
fn write(out: &Path, shots: &[Shot], crops: &[Option<[u32; 4]>], close: bool, mods: &Value) -> Result<(), String> {
    let cells = shots
        .iter()
        .zip(crops)
        .map(|(shot, &crop)| {
            let mut cell = match crop {
                Some([x, y, width, height]) => shot.frame.crop(x, y, width, height).ok_or("the crop left the frame")?,
                None => shot.frame.clone(),
            };
            let factor = match cell.height() {
                height if close => CLOSE_HEIGHT.div_ceil(height.max(1)),
                height if height < SMALL_CELL => 2,
                _ => 1,
            };
            if factor > 1 {
                cell = cell.zoomed(factor).ok_or("the cell is too large to enlarge")?;
            }
            if let Some(label) = shot.label {
                number(&mut cell, label);
            }
            Ok::<_, String>(cell)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some((width, height)) = cells.first().map(Rgba::dimensions) else {
        return Err("there is no frame to draw".into());
    };
    let columns = cells.len().min(COLUMNS);
    let rows = cells.len().div_ceil(columns);
    let size = |count: usize, cell: u32| {
        u32::try_from(count).ok().and_then(|count| count.checked_mul(cell + GAP)).map(|size| size + GAP)
    };
    let (sheet_width, sheet_height) =
        size(columns, width).zip(size(rows, height)).ok_or("the sheet is too large; draw fewer frames")?;
    let mut sheet = Rgba::filled(sheet_width, sheet_height, BACKGROUND);
    for (index, cell) in cells.iter().enumerate() {
        let (column, row) = ((index % columns) as u32, (index / columns) as u32);
        sheet.paste(cell, GAP + column * (width + GAP), GAP + row * (height + GAP));
    }
    let path: PathBuf = out.join("sheet.png");
    sheet.save(&path)?;
    let listed: Vec<Value> = shots
        .iter()
        .zip(crops)
        .map(|(shot, crop)| json!({ "label": shot.label, "file": format!("frames/{}", shot.file), "crop": crop }))
        .collect();
    // Without a close-up every cell is cut alike; with one, each cell names its own cut.
    let crop = crops.first().copied().flatten().filter(|_| !close);
    let report = json!({ "crop": crop, "cell": [width, height], "columns": columns, "cells": listed, "mods": mods });
    let path = out.join("sheet.json");
    let text = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// The digits 0 to 9, three pixels wide and five tall: a row per byte, its low three bits from left to right.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

/// Size of one pixel of a digit.
const DOT: u32 = 3;

/// Draws `value` on a dark plate in the top left corner of `cell`.
fn number(cell: &mut Rgba, value: u64) {
    let digits: Vec<usize> = value.to_string().bytes().map(|digit| usize::from(digit - b'0')).collect();
    // Four columns a digit (three and a gap) and seven rows (five and a border), in dots.
    let plate = (digits.len() as u32 * 4 + 1, 7);
    let (width, height) = cell.dimensions();
    for y in 0..(plate.1 * DOT).min(height) {
        for x in 0..(plate.0 * DOT).min(width) {
            let (column, row) = (x / DOT, y / DOT);
            let lit = column >= 1
                && (1..=5).contains(&row)
                && (column - 1) % 4 < 3
                && digits
                    .get(((column - 1) / 4) as usize)
                    .is_some_and(|&digit| DIGITS[digit][(row - 1) as usize] & (4 >> ((column - 1) % 4)) != 0);
            cell.set_pixel(x, y, if lit { [255; 4] } else { [0, 0, 0, 255] });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_spread_from_the_first_update_to_the_last() {
        assert_eq!(spread(60, 4), [1, 20, 40, 60]);
        assert_eq!(spread(3, 8), [1, 2, 3]);
        assert_eq!(spread(1, 1), [1]);
    }

    #[test]
    fn an_object_is_framed_by_what_it_changes() {
        let empty = Rgba::filled(100, 80, [0; 4]);
        let mut with = empty.clone();
        with.set_pixel(40, 30, [200; 4]);
        with.set_pixel(50, 35, [200; 4]);
        assert_eq!(changed(&empty, &with), Some([24, 14, 43, 38]));
        assert_eq!(changed(&empty, &empty), None);
    }

    #[test]
    fn close_ups_are_one_size_around_the_part_of_their_frame() {
        let parts = [Some([40, 20, 20, 50]), Some([0, 0, 10, 30]), None];
        // The taller part sets the size, 50 and its margins of 4; the others are centred on their own, inside the frame.
        assert_eq!(
            close_crops(&parts, (200, 100)),
            [Some([36, 16, 28, 58]), Some([0, 0, 28, 58]), Some([86, 21, 28, 58])]
        );
        assert_eq!(close_crops(&[None, None], (200, 100)), [None, None]);
    }
}
