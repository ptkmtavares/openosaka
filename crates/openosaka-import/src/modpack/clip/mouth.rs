//! `mouth`: the face switches that open and close her mouth with the loudness of a voice.

use super::super::sound_in::Pcm;
use super::keys::{Keys, Reader};
use super::map;
use crate::anim::FRAMES_PER_SECOND;
use serde_json::Value;

/// A frame is as loud as the sound over the frames from one before it to one after it.
const WINDOW_FRAMES: f64 = 3.0;
/// Below this share of the loudest frame the mouth is shut.
const HALF_LEVEL: f64 = 0.15;
/// From this share of the loudest frame on it is wide open.
const OPEN_LEVEL: f64 = 0.5;
/// The fewest frames a mouth shape is held.
const HOLD_FRAMES: usize = 4;
/// Most lines of one clip: each reads and measures its sound.
const MAX_LINES: usize = 64;
/// Highest face slot a rule can register.
const MAX_FACE: f64 = 255.0;

/// One spoken sound: when it starts, how long it is and the face of its mouth at each of its frames.
struct Line {
    start: usize,
    closed: f64,
    faces: Vec<f64>,
}

/// The face at each frame of the sound from its loudness.
fn faces(sound: &Pcm, shapes: [f64; 3]) -> Vec<f64> {
    let channels = usize::from(sound.channels.max(1));
    let samples = sound.samples.len() / channels;
    let per_frame = f64::from(sound.rate) / f64::from(FRAMES_PER_SECOND);
    let count = (samples as f64 / per_frame).ceil() as usize;
    let at = |frame: f64| ((frame * per_frame).max(0.0) as usize).min(samples);
    let loudness: Vec<f64> = (0..count)
        .map(|frame| {
            let middle = frame as f64 + 0.5;
            let (from, to) = (at(middle - WINDOW_FRAMES / 2.0), at(middle + WINDOW_FRAMES / 2.0));
            let window = &sound.samples[from * channels..to * channels];
            let power: f64 = window.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
            (power / window.len().max(1) as f64).sqrt()
        })
        .collect();
    let loudest = loudness.iter().copied().fold(0.0, f64::max);
    loudness
        .iter()
        .map(|&level| {
            let share = if loudest > 0.0 { level / loudest } else { 0.0 };
            shapes[usize::from(share >= HALF_LEVEL) + usize::from(share >= OPEN_LEVEL)]
        })
        .collect()
}

/// The `osaka_face` keys of `mouth`: the face of each line while it is heard, its closed face after it, no shape for
/// fewer than [`HOLD_FRAMES`] frames and the mouth closed at the last frame. `sound` reads a sound by the name the mod
/// plays it by.
pub(super) fn keys(
    reader: &Reader<'_>,
    value: &Value,
    sound: &mut dyn FnMut(&str) -> Result<Pcm, String>,
    notes: &mut Vec<String>,
) -> Result<Keys, String> {
    let entries = value.as_array().filter(|entries| !entries.is_empty()).ok_or("mouth: expected a list of lines")?;
    if entries.len() > MAX_LINES {
        return Err(format!("mouth: at most {MAX_LINES} lines, not {}", entries.len()));
    }
    let end = reader.period as usize;
    let mut lines = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let here = format!("mouth[{i}]");
        let entry = map(entry, &here)?;
        if let Some(key) =
            entry.keys().find(|key| !matches!(key.as_str(), "sound" | "frame" | "closed" | "half" | "open"))
        {
            return Err(format!("{here}: unknown value `{key}` (sound, frame, closed, half, open)"));
        }
        let required = |key: &str| entry.get(key).ok_or_else(|| format!("{here}: give `{key}`"));
        let face = |key: &str| {
            let face = reader.number(required(key)?, &format!("{here}.{key}"))?;
            if !(1.0..=MAX_FACE).contains(&face) || face.fract() != 0.0 {
                return Err(format!("{here}.{key}: a face is a whole number from 1 to {MAX_FACE}"));
            }
            Ok(face)
        };
        let shapes = [face("closed")?, face("half")?, face("open")?];
        let name = required("sound")?.as_str().ok_or_else(|| format!("{here}.sound: expected the name of a sound"))?;
        let frame = reader.number(required("frame")?, &format!("{here}.frame"))?;
        if !(0.0..=reader.period).contains(&frame) {
            return Err(format!("{here}.frame: frame {frame} is outside 0 to {}", reader.period));
        }
        let start = frame as usize;
        let faces = faces(&sound(name).map_err(|e| format!("{here}.sound: {e}"))?, shapes);
        if start + faces.len() > end {
            notes.push(format!(
                "{here}: `{name}` is heard until frame {}, past the end of the clip at {end}",
                start + faces.len()
            ));
        }
        lines.push(Line { start, closed: shapes[0], faces });
    }
    lines.sort_by_key(|line| line.start);
    // The face wanted at each frame: a line that starts later takes over, and between lines the last one stays shut.
    let wanted = |frame: usize| {
        let started = lines.partition_point(|line| line.start <= frame).saturating_sub(1);
        let line = &lines[started];
        frame.checked_sub(line.start).and_then(|at| line.faces.get(at)).copied().unwrap_or(line.closed)
    };
    let mut switches = vec![(0, wanted(0))];
    let (mut at, mut face) = (0, wanted(0));
    for frame in 1..=end {
        let next = wanted(frame);
        if next != face && frame - at >= HOLD_FRAMES {
            (at, face) = (frame, next);
            switches.push((at, face));
        }
    }
    let closed = lines.last().map_or(face, |line| line.closed);
    if face != closed {
        match end.checked_sub(HOLD_FRAMES).filter(|&last| last >= at + HOLD_FRAMES) {
            Some(last) => switches.push((last, closed)),
            // No room for one more shape: the last one is the closed mouth.
            None => {
                if let Some(last) = switches.last_mut() {
                    last.1 = closed;
                }
            }
        }
    }
    let mut keys = Keys::with_capacity(switches.len() * 2);
    for (frame, face) in switches {
        let frame = frame as f64;
        if let Some(&(_, before)) = keys.last() {
            keys.push((frame, before));
        }
        keys.push((frame, face));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modpack::clip::keys::{Ease, sample};
    use openosaka_content::Places;

    const RATE: u32 = 48_000;

    /// `loud` and `quiet` seconds in turn of a tone at the given amplitudes.
    fn voice(parts: &[(f64, i16)]) -> Pcm {
        let mut samples = Vec::new();
        for &(seconds, amplitude) in parts {
            let count = (seconds * f64::from(RATE)) as usize;
            samples.extend((0..count).map(|i| if i / 40 % 2 == 0 { amplitude } else { -amplitude }));
        }
        Pcm { channels: 1, rate: RATE, samples }
    }

    fn mouth(period: f64, lines: &str, parts: &[(f64, i16)]) -> Keys {
        let places = Places::default();
        let reader = Reader { places: &places, ease: Ease::Linear, period };
        let value: Value = serde_json::from_str(lines).unwrap();
        keys(&reader, &value, &mut |_| Ok(voice(parts)), &mut Vec::new()).unwrap()
    }

    const LINE: &str = r#"[{ "sound": "hi", "frame": 30, "closed": 1, "half": 2, "open": 3 }]"#;

    #[test]
    fn the_mouth_opens_where_the_sound_is_loud_and_shuts_after_it() {
        // Silence, a quiet second half, a loud one, silence: frames 30 to 60, 60 to 90, 90 to 120, 120 to 150.
        let keys = mouth(200.0, LINE, &[(0.5, 0), (0.5, 3000), (0.5, 12000), (0.5, 0)]);
        for (case, frame, face) in [
            ("before it", 10.0, 1.0),
            ("its silence", 45.0, 1.0),
            ("quiet", 75.0, 2.0),
            ("loud", 105.0, 3.0),
            ("after", 150.0, 1.0),
            ("the end", 200.0, 1.0),
        ] {
            assert_eq!(sample(&keys, frame), face, "{case}");
        }
    }

    #[test]
    fn no_shape_is_held_for_fewer_than_four_frames() {
        // Loud and silent every 60 ms, and the sound runs past the end of the clip.
        let parts: Vec<(f64, i16)> = (0..25).map(|i| (0.06, if i % 2 == 0 { 12000 } else { 0 })).collect();
        let keys = mouth(90.0, LINE, &parts);
        let mut switched: Vec<f64> = keys.windows(2).filter(|w| w[0].1 != w[1].1).map(|w| w[1].0).collect();
        assert!(switched.len() > 2, "{keys:?}");
        switched.insert(0, 0.0);
        assert!(switched.windows(2).all(|w| w[1] - w[0] >= 4.0), "{switched:?}");
        assert_eq!(sample(&keys, 90.0), 1.0);
    }
}
