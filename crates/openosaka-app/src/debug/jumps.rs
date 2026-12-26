//! `debug audit jumps`: a scene run headless, one update at a time, and watched for what a player sees as a glitch: an
//! update where the picture changes far more than the updates around it do, and a face shown too briefly to be read.
//!
//! The picture is compared square by square, because she fills little of it: a limb that pops, or all of her gone for
//! one update, hardly moves the mean of the whole picture, and a camera on the move would hide it there.
//!
//! The scene is a scenario, the one of `--scenario` or the one [`super::scene`] writes for `--script` and `--action`,
//! played by the director of `play --scenario`. Each update is drawn by the offscreen renderer of `frame_capture` and
//! handed to a [`Watch`], which keeps only the frames a finding can still need, so a long scene does not grow it.
use std::{
    array,
    collections::VecDeque,
    error::Error,
    fmt::Write as _,
    fs::{self, File},
    io::BufWriter,
    ops::Range,
    path::Path,
    thread,
};

use openosaka_config::{Mode, cli::SettingsArgs};
use openosaka_runtime::{
    debug::AuditOutput,
    session::{Director, Session, SessionError, WorldState},
};
use serde_json::{Value, json};

use super::{
    audit::write_output,
    engine::{self, Setup, StartRequest, WORKER_STACK_BYTES, capture::Capture},
    live::Live,
    params::CanvasName,
    scene::{self, Stage, Subject},
    view,
};
use crate::debug_args::{Canvas, JumpsArgs};

/// Side in pixels of the squares a frame's luminance is averaged over before two frames are compared: the small canvas
/// becomes 160x120, which the dither of one pixel does not move.
const BLOCK: usize = 4;
/// Squares across and down the picture that are each compared on their own: one of 64x48 pixels of the small canvas is
/// about her height.
const TILES: usize = 10;
/// Updates on each side of one whose median difference says how much a square moves there.
const REACH: usize = 8;
/// A square jumps when its difference is above this many times the larger of those medians, so that a walk or a camera on the move,
/// which changes much at every update, is not a row of jumps.
const RATIO: f32 = 3.0;
/// And this many levels of luminance (of 255) above it: below that a still square flickers with her breathing and her
/// blinks.
const FLOOR: f32 = 4.0;
/// A face shown for fewer updates than this is not read: 50 ms of the game.
const FLASH_UPDATES: u64 = 3;

const REPORT_JSON: &str = "jumps-audit.json";
const REPORT_MARKDOWN: &str = "jumps-audit.md";
/// The scenario of `--script` and `--action`, left beside the report.
const SCENE_FILE: &str = "scene.jsonl";

/// What one update of a scene shows.
struct Shown {
    update: u64,
    action: Option<String>,
    face: Option<u32>,
    /// Why this picture may differ from the one before without anything being wrong.
    cause: Option<&'static str>,
    /// Where her head is, `x, y, width, height` in pixels, when she shows another face than before: what changes there
    /// is her face.
    new_face: Option<[u32; 4]>,
    rgba: Vec<u8>,
}

/// A [`Shown`] with what the watch worked out about it.
struct Entry {
    shown: Shown,
    /// The updates since the action started; unknown for one that ran already when the watch began.
    frame: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Jump(Jump),
    Cut { cause: &'static str, jump: Jump },
    Face { slot: u32, updates: u64 },
}

#[derive(Debug, Clone, PartialEq)]
struct Finding {
    update: u64,
    kind: Kind,
    action: Option<String>,
    frame: Option<u64>,
}

impl Finding {
    /// The names of the pictures of the update before and of this one.
    fn pictures(&self) -> [String; 2] {
        [format!("u{}-before.png", self.update), format!("u{}-after.png", self.update)]
    }
}

/// The mean difference of luminance, of 255, of every square of a frame to the frame before, row by row.
type Difference = [f32; TILES * TILES];

/// The square of a frame where an update jumps.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Jump {
    /// Its difference to the frame before.
    amount: f32,
    /// What it usually differs by around that update.
    around: f32,
    /// `x, y, width, height` in pixels of the frame.
    rect: [u32; 4],
}

/// Saves the pictures of a finding: the frame before and the frame of it, as RGBA.
type Save<'a> = dyn FnMut(&Finding, &[u8], &[u8]) -> Result<(), String> + 'a;

/// Reads a scene update by update. It holds the frames of the last [`REACH`]` + 2` updates and the differences of the
/// last `2 *` [`REACH`]` + 1`, so that a long scene takes no more memory than a short one.
struct Watch {
    /// Updates up to this one are not judged: what it takes to get her where the scene starts.
    lead: u64,
    /// The updates seen so far; the place of an update among them is what the fields below count.
    seen: usize,
    /// The frames of the last updates.
    frames: VecDeque<Entry>,
    /// The differences of the last updates.
    differences: VecDeque<Difference>,
    /// The next update whose whole neighbourhood is not known yet.
    judged: usize,
    /// The thumbnails of the newest frame and of the one before.
    thumbnails: [Vec<u16>; 2],
    /// The width and height of the frames.
    size: (u32, u32),
    /// The action that runs and, when it started under the watch, the update it did.
    action: (Option<String>, Option<u64>),
    /// The face she shows and the place of the update where it came.
    face: Option<(u32, usize)>,
    findings: Vec<Finding>,
}

impl Watch {
    fn new(lead: u64) -> Self {
        Self {
            lead,
            seen: 0,
            frames: VecDeque::with_capacity(REACH + 3),
            differences: VecDeque::with_capacity(2 * REACH + 2),
            judged: 0,
            thumbnails: [Vec::new(), Vec::new()],
            size: (0, 0),
            action: (None, None),
            face: None,
            findings: Vec::new(),
        }
    }

    /// Takes the next update, whose frame is `size` pixels.
    fn push(&mut self, shown: Shown, size: (u32, u32), save: &mut Save<'_>) -> Result<(), String> {
        let place = self.seen;
        self.seen += 1;
        self.size = size;
        let [newest, before] = &mut self.thumbnails;
        std::mem::swap(newest, before);
        thumbnail(&shown.rgba, size, newest);
        let difference =
            if place == 0 { [0.0; TILES * TILES] } else { difference(before, newest, size.0 as usize / BLOCK) };
        self.differences.push_back(difference);
        if self.differences.len() > 2 * REACH + 1 {
            self.differences.pop_front();
        }

        if shown.action != self.action.0 {
            // What runs at the first update started before the watch.
            self.action = (shown.action.clone(), (place > 0).then_some(shown.update));
        }
        let frame = self.action.1.filter(|_| shown.action.is_some()).map(|start| shown.update - start);
        let face = shown.face;
        self.frames.push_back(Entry { shown, frame });
        if self.frames.len() > REACH + 2 {
            self.frames.pop_front();
        }

        if face != self.face.map(|(slot, _)| slot) {
            // A face that was on at the first update has no known start, and one still on at the end no known length.
            if let Some((slot, start)) = self.face.filter(|&(_, start)| start > 0) {
                let updates = (place - start) as u64;
                if updates < FLASH_UPDATES {
                    self.found(start, Kind::Face { slot, updates }, save)?;
                }
            }
            self.face = face.map(|slot| (slot, place));
        }
        while place >= self.judged + REACH {
            self.judge(save)?;
        }
        Ok(())
    }

    /// Judges the last updates, which have no more neighbours to come, and gives the findings in the order of the scene.
    fn finish(mut self, save: &mut Save<'_>) -> Result<Vec<Finding>, String> {
        while self.judged < self.seen {
            self.judge(save)?;
        }
        self.findings.sort_by_key(|finding| finding.update);
        Ok(self.findings)
    }

    fn judge(&mut self, save: &mut Save<'_>) -> Result<(), String> {
        let place = self.judged;
        self.judged += 1;
        // The first update has nothing before it.
        if place == 0 {
            return Ok(());
        }
        let first = self.seen - self.differences.len();
        let size = self.size;
        let head = self.entry(place).shown.new_face;
        let judged = |tile| head.is_none_or(|head| !overlap(head, square(tile, size)));
        let Some((tile, amount, around)) = jump_at(&self.differences, place - first, judged) else { return Ok(()) };
        let jump = Jump { amount, around, rect: square(tile, size) };
        let kind = match self.entry(place).shown.cause {
            Some(cause) => Kind::Cut { cause, jump },
            None => Kind::Jump(jump),
        };
        self.found(place, kind, save)
    }

    /// The entry of the update at `place`, which is among the last ones.
    fn entry(&self, place: usize) -> &Entry {
        &self.frames[place - (self.seen - self.frames.len())]
    }

    fn found(&mut self, place: usize, kind: Kind, save: &mut Save<'_>) -> Result<(), String> {
        let after = self.entry(place);
        if after.shown.update <= self.lead {
            return Ok(());
        }
        let finding =
            Finding { update: after.shown.update, kind, action: after.shown.action.clone(), frame: after.frame };
        save(&finding, &self.entry(place - 1).shown.rgba, &after.shown.rgba)?;
        self.findings.push(finding);
        Ok(())
    }
}

/// The square `tile` of a frame of `size` pixels, `x, y, width, height`.
fn square(tile: usize, (width, height): (u32, u32)) -> [u32; 4] {
    let (width, height) = (width / TILES as u32, height / TILES as u32);
    // Both quotients are below `TILES`.
    [(tile % TILES) as u32 * width, (tile / TILES) as u32 * height, width, height]
}

/// Whether two `x, y, width, height` rectangles share a pixel.
fn overlap([x, y, width, height]: [u32; 4], [other_x, other_y, other_width, other_height]: [u32; 4]) -> bool {
    x < other_x + other_width && other_x < x + width && y < other_y + other_height && other_y < y + height
}

/// The luminance of the RGBA frame of `width` x `height` pixels, summed over squares of [`BLOCK`] pixels, into `out`.
fn thumbnail(rgba: &[u8], (width, height): (u32, u32), out: &mut Vec<u16>) {
    let (width, height) = (width as usize, height as usize);
    let columns = width / BLOCK;
    out.clear();
    out.resize(columns * (height / BLOCK), 0);
    for (row, line) in rgba.chunks_exact(width.max(1) * 4).take(height / BLOCK * BLOCK).enumerate() {
        let sums = &mut out[row / BLOCK * columns..][..columns];
        for (sum, pixels) in sums.iter_mut().zip(line.as_chunks::<4>().0.as_chunks::<BLOCK>().0) {
            for &[r, g, b, _] in pixels {
                // ITU-R BT.601 luma, which is at most 255.
                *sum += ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000) as u16;
            }
        }
    }
}

/// How much every square of a thumbnail of `columns` changed, beyond what moved by a point of it: what either picture
/// has at a point is compared with the darkest and the brightest of the other one around that point. So a thing that
/// drifts or grows into a still square, and a speech balloon that follows her by whole pixels, change nothing.
fn difference(whole_before: &[u16], whole_after: &[u16], columns: usize) -> Difference {
    let columns = columns.max(1);
    let rows = whole_after.len() / columns;
    let mut totals = [0_u32; TILES * TILES];
    let mut sums = [0_u32; TILES * TILES];
    for (row, (before, after)) in whole_before.chunks_exact(columns).zip(whole_after.chunks_exact(columns)).enumerate()
    {
        let first = row * TILES / rows * TILES;
        for column in 0..columns {
            let tile = first + column * TILES / columns;
            let near = |picture: &[u16]| {
                let mut span = [u16::MAX, 0];
                for line in picture.chunks_exact(columns).take(row + 2).skip(row.saturating_sub(1)) {
                    for &value in &line[column.saturating_sub(1)..(column + 2).min(columns)] {
                        span = [span[0].min(value), span[1].max(value)];
                    }
                }
                span
            };
            let beyond = |value: u16, [low, high]: [u16; 2]| low.saturating_sub(value).max(value.saturating_sub(high));
            totals[tile] +=
                u32::from(beyond(after[column], near(whole_before)).max(beyond(before[column], near(whole_after))));
            sums[tile] += 1;
        }
    }
    array::from_fn(|tile| totals[tile] as f32 / (sums[tile].max(1) as usize * BLOCK * BLOCK) as f32)
}

/// The square whose difference at `index` stands out most both from what that square did before and from what it does
/// after, when one of those `judged` does: the square, the difference and what is usual around it: the larger of those two
/// medians and of [`burst`]. What starts
/// or stops moving into a square is like one side of it, a pop like neither.
fn jump_at(
    differences: &VecDeque<Difference>,
    index: usize,
    judged: impl Fn(usize) -> bool,
) -> Option<(usize, f32, f32)> {
    let before = index.saturating_sub(REACH)..index;
    let after = index + 1..differences.len().min(index + REACH + 1);
    let mut found: Option<(usize, f32, f32)> = None;
    let mut most = 0.0;
    for (tile, &amount) in differences.get(index)?.iter().enumerate() {
        // A median is never below zero, so most squares need none.
        if amount <= FLOOR || !judged(tile) {
            continue;
        }
        let around = median(differences, before.clone(), tile)
            .max(median(differences, after.clone(), tile))
            .max(burst(differences, index, tile));
        let excess = amount - (RATIO * around + FLOOR);
        if excess > most {
            most = excess;
            found = Some((tile, amount, around));
        }
    }
    found
}

/// How much the square `tile` changes in the updates beside `index` when it goes on for three updates or more: the second
/// largest difference of the two before and the two after. A thing that is quick to come or go is movement; a pop takes
/// one update, and one more to undo.
fn burst(differences: &VecDeque<Difference>, index: usize, tile: usize) -> f32 {
    let mut largest = [0.0_f32; 2];
    for place in [index.checked_sub(2), index.checked_sub(1), Some(index + 1), Some(index + 2)].into_iter().flatten() {
        let amount = differences.get(place).map_or(0.0, |difference| difference[tile]);
        if amount > largest[0] {
            largest = [amount, largest[0]];
        } else if amount > largest[1] {
            largest[1] = amount;
        }
    }
    largest[1]
}

/// The median difference of the square `tile` over the updates of `range`, at most [`REACH`]; 0 over none.
fn median(differences: &VecDeque<Difference>, range: Range<usize>, tile: usize) -> f32 {
    let mut sorted = [0.0; REACH];
    let sorted = &mut sorted[..range.len()];
    for (slot, difference) in sorted.iter_mut().zip(differences.range(range)) {
        *slot = difference[tile];
    }
    sorted.sort_unstable_by(f32::total_cmp);
    let half = sorted.len() / 2;
    match sorted.len() {
        0 => 0.0,
        count if count.is_multiple_of(2) => f32::midpoint(sorted[half - 1], sorted[half]),
        _ => sorted[half],
    }
}

/// What of the state the picture may change with for a reason.
struct Scenery<'s> {
    speech: Option<String>,
    screen_effect: Option<String>,
    room_light: Option<[f32; 3]>,
    shop: bool,
    ending: bool,
    items: Vec<&'s str>,
    worn: Vec<&'s str>,
    clothing: &'s str,
}

impl<'s> Scenery<'s> {
    fn of(state: WorldState<'s>) -> Self {
        Self {
            speech: state.speech,
            screen_effect: state.screen_effect.map(|effect| effect.name),
            room_light: state.room_light,
            shop: state.offer.is_some(),
            ending: state.ending.is_some(),
            items: state.items,
            worn: state.worn,
            clothing: state.clothing,
        }
    }

    /// Whether a script's room light moves far in this one update. A slower fade, the half second it usually takes, is no
    /// reason for a jump.
    fn lights_up(&self, now: &Self) -> bool {
        const STEP: f32 = 0.1;
        let [before, after] = [self.room_light, now.room_light].map(|light| light.unwrap_or([1.0; 3]));
        before.iter().zip(after).any(|(before, after)| (before - after).abs() > STEP)
    }

    /// Why the picture of `now` may differ from this one's.
    fn changed(&self, now: &Self) -> Option<&'static str> {
        [
            (self.speech != now.speech, "speech balloon"),
            (self.screen_effect != now.screen_effect, "screen effect"),
            (self.lights_up(now), "room light"),
            (self.shop != now.shop, "TV shop"),
            (self.ending != now.ending, "ending"),
            (self.clothing != now.clothing, "clothes"),
            (self.worn != now.worn, "accessory"),
            (self.items != now.items, "item"),
        ]
        .into_iter()
        .find_map(|(changed, cause)| changed.then_some(cause))
    }
}

/// Plays the director's scene, showing each update to `watch`. Returns how many updates ran.
fn watch_scene(
    session: &mut Session<'_>,
    setup: &Setup,
    mut director: Box<dyn Director>,
    watch: &mut Watch,
    save: &mut Save<'_>,
) -> Result<u64, String> {
    let mut capture = Capture::new(setup);
    let start = session.state();
    let mut updates = start.updates;
    let mut face = start.face.as_ref().map(|face| face.slot);
    let mut scenery = Scenery::of(start);
    while let Some(passes) = director.direct(session).map_err(|error| error.to_string())? {
        for _ in 0..passes.get() {
            session.step(1).map_err(|error| error.to_string())?;
            let state = session.state();
            // A paused or slowed scenario runs no update on some ticks: there is nothing new to see.
            if state.updates == updates {
                continue;
            }
            updates = state.updates;
            let drawn = capture.draw(session, None)?;
            let action = state.action.clone();
            let shown_face = state.face.as_ref().map(|face| face.slot);
            let new_face = if shown_face == face {
                None
            } else {
                let head = session.close_ups().map_err(|error| error.to_string())?.head;
                head.map(|head| view::pixels(head, drawn.size))
            };
            face = shown_face;
            let now = Scenery::of(state);
            let cause = scenery.changed(&now).or(drawn.cut.then_some("the game cuts here"));
            scenery = now;
            let shown = Shown { update: updates, action, face, cause, new_face, rgba: drawn.rgba };
            watch.push(shown, drawn.size, save)?;
        }
    }
    Ok(updates)
}

/// The report's files and, for every jump and flashing face, the line that fails the audit.
fn report(scene: &str, updates: u64, findings: &[Finding]) -> Result<AuditOutput, String> {
    let count = |wanted: fn(&Kind) -> bool| findings.iter().filter(|finding| wanted(&finding.kind)).count();
    let jumps = count(|kind| matches!(kind, Kind::Jump { .. }));
    let faces = count(|kind| matches!(kind, Kind::Face { .. }));
    let cuts = count(|kind| matches!(kind, Kind::Cut { .. }));
    let summary = format!("{scene}: {updates} updates, {jumps} jump(s), {faces} flashing face(s), {cuts} cut(s).");
    let mut markdown = format!("# Jumps audit\n\n{summary}\n");
    if !findings.is_empty() {
        markdown.push_str("\n| update | kind | action | frame | amount | where | before | after |\n");
        markdown.push_str("| ---: | --- | --- | ---: | --- | --- | --- | --- |\n");
    }
    let mut rows = Vec::with_capacity(findings.len());
    let mut failures = Vec::new();
    for finding in findings {
        let [before, after] = finding.pictures();
        let action = finding.action.as_deref().unwrap_or("-");
        let frame = finding.frame.map_or_else(|| "-".to_owned(), |frame| frame.to_string());
        let mut row = json!({
            "update": finding.update, "action": finding.action, "frame": finding.frame,
            "before": before, "after": after,
        });
        let (kind, jump) = match finding.kind {
            Kind::Jump(jump) => {
                row["kind"] = json!("jump");
                ("jump".to_owned(), Some(jump))
            }
            Kind::Cut { cause, jump } => {
                row["kind"] = json!("cut");
                row["cause"] = json!(cause);
                (format!("cut: {cause}"), Some(jump))
            }
            Kind::Face { slot, updates } => {
                row["kind"] = json!("face");
                row["face"] = json!(slot);
                row["updates"] = json!(updates);
                (format!("face {slot}"), None)
            }
        };
        let (amount, place) = match (jump, &finding.kind) {
            (Some(Jump { amount, around, rect }), _) => {
                row["amount"] = json!(amount);
                row["around"] = json!(around);
                row["rect"] = json!(rect);
                let [x, y, width, height] = rect;
                (format!("{amount:.1}, around {around:.1}"), format!("{x},{y},{width},{height}"))
            }
            (None, Kind::Face { updates, .. }) => (format!("{updates} update(s)"), "-".to_owned()),
            (None, _) => ("-".to_owned(), "-".to_owned()),
        };
        let update = finding.update;
        writeln!(markdown, "| {update} | {kind} | {action} | {frame} | {amount} | {place} | {before} | {after} |")
            .map_err(|error| error.to_string())?;
        if !matches!(finding.kind, Kind::Cut { .. }) {
            failures.push(format!("update {update}: {kind} ({amount}) in {action}, frame {frame}"));
        }
        rows.push(row);
    }
    let json: Value = json!({ "scene": scene, "updates": updates, "findings": rows });
    let json = serde_json::to_string_pretty(&json).map_err(|error| error.to_string())?;
    Ok(AuditOutput { files: vec![(REPORT_MARKDOWN.to_owned(), markdown), (REPORT_JSON.to_owned(), json)], failures })
}

/// Writes `rgba` as the PNG `path`.
fn save_picture(path: &Path, size: (u32, u32), rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
    crate::png::encode(BufWriter::new(file), size, rgba).map_err(|error| format!("{}: {error}", path.display()))
}

/// `debug audit jumps`.
pub(crate) fn run(settings_args: &SettingsArgs, args: JumpsArgs) -> Result<(), Box<dyn Error>> {
    let settings = settings_args.load_existing(Some(Mode::Window))?;
    let out = args.out.as_path();
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let (live, lead, name) = if let Some(file) = &args.scenario {
        (Live::load(file, false)?, 0, format!("scenario `{}`", file.display()))
    } else {
        let (subject, name) = match (&args.script, &args.action) {
            (Some(script), _) => (Subject::Script(script), format!("script `{script}`")),
            (None, action) => {
                // The command line asks for one of the three.
                let action = action.as_deref().unwrap_or_default();
                (Subject::Action { name: action, milliseconds: args.duration }, format!("action `{action}`"))
            }
        };
        let stage = Stage { seed: args.seed, canvas: Canvas::Small, options: &args.option, grant: &args.grant };
        let scene = scene::scene(&settings, settings_args.config.clone(), subject, &stage)?;
        let path = out.join(SCENE_FILE);
        fs::write(&path, &scene.text).map_err(|error| format!("{}: {error}", path.display()))?;
        (Live::parse(&scene.text, false)?, scene.lead, name)
    };
    let setup = Setup::new(&settings, settings_args.config.clone());
    let start = StartRequest {
        seed: live.seed,
        profile: live.profile.clone(),
        // Small whatever the scenario asks: the thresholds are of this picture.
        canvas: Some(CanvasName::Small),
        start_time: live.start_time,
        date: Some(live.date),
        replay: None,
    };
    let run = || -> Result<(u64, Vec<Finding>), String> {
        let (content, config, _temporary) = engine::prepare(&setup, &start)?;
        let director = live.headless_director();
        Session::with(&content, &config, |session| {
            // The canvas of every frame the watch holds.
            let size = session.canvas_size();
            let mut save = |finding: &Finding, before: &[u8], after: &[u8]| {
                let [first, second] = finding.pictures();
                save_picture(&out.join(first), size, before)?;
                save_picture(&out.join(second), size, after)
            };
            let mut watch = Watch::new(lead);
            let updates = watch_scene(session, &setup, director, &mut watch, &mut save).map_err(SessionError::new)?;
            let findings = watch.finish(&mut save).map_err(SessionError::new)?;
            Ok((updates, findings))
        })
        .map_err(|error| error.to_string())
    };
    let (updates, findings) = thread::scope(|scope| {
        thread::Builder::new()
            .name("openosaka-jumps".into())
            .stack_size(WORKER_STACK_BYTES)
            .spawn_scoped(scope, run)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "the audit panicked".to_owned())?
    })?;
    write_output(out, report(&name, updates, &findings)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (160, 120);

    /// A grey frame with a white square at `x`, and a dark bar along the bottom at `bar`.
    fn frame(x: usize, bar: usize) -> Vec<u8> {
        let width = SIZE.0 as usize;
        let mut rgba = [100, 100, 100, 255].repeat(width * SIZE.1 as usize);
        let mut fill = |x: usize, y: usize, wide: usize, high: usize, grey: u8| {
            for row in y..y + high {
                for column in x..x + wide {
                    rgba[(row * width + column) * 4..][..3].copy_from_slice(&[grey; 3]);
                }
            }
        };
        fill(x, 24, 8, 8, 255);
        fill(bar, 96, 64, 24, 0);
        rgba
    }

    struct Update {
        x: usize,
        bar: usize,
        face: u32,
        action: &'static str,
        cause: Option<&'static str>,
        new_face: Option<[u32; 4]>,
    }

    fn still(count: usize) -> Vec<Update> {
        let one = || Update { x: 16, bar: 0, face: 1, action: "a", cause: None, new_face: None };
        (0..count).map(|_| one()).collect()
    }

    fn findings(updates: &[Update]) -> Vec<Finding> {
        let mut watch = Watch::new(0);
        let mut saved = Vec::new();
        let mut save = |finding: &Finding, before: &[u8], after: &[u8]| {
            saved.push((finding.update, before.to_vec(), after.to_vec()));
            Ok(())
        };
        let frames: Vec<Vec<u8>> = updates.iter().map(|update| frame(update.x, update.bar)).collect();
        for (place, update) in updates.iter().enumerate() {
            let shown = Shown {
                update: place as u64 + 1,
                action: Some(update.action.to_owned()),
                face: Some(update.face),
                cause: update.cause,
                new_face: update.new_face,
                rgba: frames[place].clone(),
            };
            watch.push(shown, SIZE, &mut save).unwrap();
        }
        let findings = watch.finish(&mut save).unwrap();
        for (update, before, after) in &saved {
            let place = *update as usize - 1;
            assert_eq!((&frames[place - 1], &frames[place]), (before, after), "the pictures of update {update}");
        }
        assert_eq!(saved.len(), findings.len());
        findings
    }

    fn kinds(findings: &[Finding]) -> Vec<(u64, &'static str)> {
        findings
            .iter()
            .map(|finding| {
                let kind = match finding.kind {
                    Kind::Jump(_) => "jump",
                    Kind::Cut { .. } => "cut",
                    Kind::Face { .. } => "face",
                };
                (finding.update, kind)
            })
            .collect()
    }

    #[test]
    fn a_jump_stands_out_from_the_motion_around_it_and_a_reason_makes_it_a_cut() {
        type Case = (&'static str, fn(&mut Vec<Update>), &'static [(u64, &'static str)]);
        let cases: [Case; 11] = [
            ("nothing moves", |_| {}, &[]),
            (
                "something moving steadily",
                |updates| updates.iter_mut().enumerate().for_each(|(i, update)| update.bar = 8 + i),
                &[],
            ),
            ("something still that starts to drift", |updates| updates[20..].iter_mut().for_each(|u| u.x = 20), &[]),
            (
                "something quick across the picture",
                |updates| (0..40).for_each(|i| updates[i].x = 5 * i.clamp(20, 31) - 84),
                &[],
            ),
            ("one update elsewhere", |updates| updates[30].x = 120, &[(31, "jump"), (32, "jump")]),
            (
                "one update elsewhere while something large moves",
                |updates| {
                    updates.iter_mut().enumerate().for_each(|(i, update)| update.bar = i % 2 * 64);
                    updates[30].x = 120;
                },
                &[(31, "jump"), (32, "jump")],
            ),
            (
                "there to stay, at the first updates and at the last",
                |updates| {
                    updates.iter_mut().skip(2).for_each(|update| update.x = 120);
                    updates[39].x = 16;
                },
                &[(3, "jump"), (40, "jump")],
            ),
            (
                "a change the game makes on purpose",
                |updates| {
                    updates.iter_mut().skip(20).for_each(|update| update.x = 120);
                    updates[20].cause = Some("speech balloon");
                },
                &[(21, "cut")],
            ),
            ("a reason where nothing jumps", |updates| updates[20].cause = Some("room light"), &[]),
            (
                "her eyes closing",
                |updates| {
                    updates.iter_mut().skip(20).for_each(|update| update.x = 24);
                    updates[20].new_face = Some([16, 24, 16, 8]);
                },
                &[],
            ),
            (
                "something else popping as her face changes",
                |updates| {
                    updates.iter_mut().skip(20).for_each(|update| update.x = 120);
                    updates[20].new_face = Some([16, 24, 16, 8]);
                },
                &[(21, "jump")],
            ),
        ];
        for (name, change, expected) in cases {
            let mut updates = still(40);
            change(&mut updates);
            assert_eq!(kinds(&findings(&updates)), expected, "{name}");
        }
    }

    #[test]
    fn a_jump_says_the_square_it_is_in() {
        let mut updates = still(20);
        updates[10..].iter_mut().for_each(|update| update.x = 144);
        let found = findings(&updates);
        let Some(Kind::Jump(jump)) = found.first().map(|finding| &finding.kind) else { panic!("{found:?}") };
        // The square is of a tenth of the frame: it holds what left or what came.
        assert!([[16, 24, 16, 12], [144, 24, 16, 12]].contains(&jump.rect), "{jump:?}");
    }

    #[test]
    fn a_face_that_flashes_is_reported_with_the_action_and_how_far_into_it() {
        let mut updates = still(40);
        updates.iter_mut().skip(10).for_each(|update| update.action = "b");
        updates[14].face = 5; // one update
        updates[20].face = 6; // two
        updates[21].face = 6;
        updates.iter_mut().skip(25).take(3).for_each(|update| update.face = 7); // long enough to read
        updates[39].face = 8; // on at the end: its length is not known
        let face = |update, slot, updates, frame| Finding {
            update,
            kind: Kind::Face { slot, updates },
            action: Some("b".into()),
            frame: Some(frame),
        };
        assert_eq!(findings(&updates), [face(15, 5, 1, 4), face(21, 6, 2, 10)]);
        // What ran when the watch began has no known frame.
        let mut updates = still(20);
        updates[5].face = 5;
        assert_eq!(findings(&updates)[0].frame, None);
    }

    #[test]
    fn the_report_fails_on_jumps_and_faces_and_not_on_cuts() {
        let finding = |update, kind| Finding { update, kind, action: None, frame: None };
        let jump = Jump { amount: 9.0, around: 0.5, rect: [64, 48, 64, 48] };
        let output = report(
            "script `x`",
            90,
            &[
                finding(10, Kind::Cut { cause: "clothes", jump }),
                finding(20, Kind::Jump(jump)),
                finding(30, Kind::Face { slot: 3, updates: 1 }),
            ],
        )
        .unwrap();
        assert_eq!(output.failures.len(), 2, "{:?}", output.failures);
        assert!(output.failures[0].starts_with("update 20: jump (9.0, around 0.5)"), "{:?}", output.failures);
        let markdown = &output.files[0].1;
        assert!(markdown.contains("1 jump(s), 1 flashing face(s), 1 cut(s)"), "{markdown}");
        assert!(markdown.contains("| 10 | cut: clothes |") && markdown.contains("| 64,48,64,48 |"), "{markdown}");
        assert!(report("x", 9, &[]).unwrap().failures.is_empty());
    }
}
