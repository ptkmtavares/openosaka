//! What `mod build` warns about in a mod's sounds: a source cut off at full scale, and a level far above the imported
//! sounds the new one plays beside. Clipping is measured on the samples of a WAV source, since the Opus decoder rounds
//! flat tops off; loudness on the converted sound, which is what the game plays.

use openosaka_content::sound::{Member, decode_opus_sound};
use openosaka_content::{ContentStore, MUSIC_MEMBER};

use super::lint::Layer;

/// Longest flat stretch at full scale that goes unreported: the imported effects have stretches of up to 3 samples.
pub(super) const CLIPPED_RUN: usize = 3;

/// Loudness is the mean power of the loudest stretch of this many blocks, 400 ms; a shorter sound counts as if
/// silence followed it, so a click is quieter than a tone of the same peak.
const WINDOW_BLOCKS: usize = 4;

/// Blocks per second of audio.
const BLOCKS_PER_SECOND: u32 = 10;

/// How far above the sound it replaces a replacement may be, in dB.
const REPLACEMENT_HEADROOM_DB: f64 = 6.0;

/// How far above the loudest imported effect a new sound may be, in dB.
const NEW_HEADROOM_DB: f64 = 3.0;

/// The warnings of the sounds among `outputs`.
pub(super) fn warnings(layer: &Layer<'_>, outputs: &[&str]) -> Vec<String> {
    let mut sounds = outputs.iter().filter(|logical| logical.starts_with("sounds/")).peekable();
    if sounds.peek().is_none() {
        return Vec::new();
    }
    let base = match layer.store.base_only() {
        Ok(base) => base,
        Err(error) => return vec![format!("mod `{}`: sound levels not checked: {error}", layer.id)],
    };
    // Decoded once, and only for a mod that adds a sound.
    let mut loudest_effect = None;
    let mut warnings = Vec::new();
    for &logical in sounds {
        let file = layer.staging.join(format!("{logical}.opus"));
        // `sound_file` proved the sound decodes.
        let Some(sound) = std::fs::read(file).ok().and_then(|bytes| decode_opus_sound(logical, &bytes).ok()) else {
            continue;
        };
        let found = loudness(&sound);
        let (reference, headroom, beside) = match base.load_sound(logical) {
            Ok(replaced) => (loudness(&replaced), REPLACEMENT_HEADROOM_DB, "the sound it replaces"),
            Err(_) => {
                let loudest = *loudest_effect.get_or_insert_with(|| loudest_of_effects(&base));
                (loudest, NEW_HEADROOM_DB, "the loudest imported effect")
            }
        };
        // Negative infinity: nothing audible to compare with.
        if reference.is_finite() && found > reference + headroom {
            warnings.push(format!(
                "mod `{}`: `{logical}`: far louder than {beside}: {found:.0} dB against {reference:.0} dB of full \
                 scale in the loudest 400 ms; lower it by about {:.0} dB",
                layer.id,
                found - reference
            ));
        }
    }
    warnings
}

/// The loudness of the loudest imported effect (the ending music is not one); negative infinity when there is none.
fn loudest_of_effects(base: &ContentStore) -> f64 {
    base.list_prefix("sounds/")
        .into_iter()
        .filter(|logical| logical.strip_prefix("sounds/") != Some(MUSIC_MEMBER))
        .filter_map(|logical| base.load_sound(logical).ok())
        .map(|sound| loudness(&sound))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Loudness in dB of full scale; negative infinity for silence.
fn loudness(sound: &Member) -> f64 {
    let block = (sound.sample_rate / BLOCKS_PER_SECOND).max(1) as usize * usize::from(sound.channels.max(1));
    let powers: Vec<f64> = sound
        .samples
        .chunks(block)
        .map(|samples| samples.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum())
        .collect();
    let window = (block * WINDOW_BLOCKS) as f64;
    let loudest = (0..powers.len())
        .map(|start| powers[start..].iter().take(WINDOW_BLOCKS).sum::<f64>() / window)
        .fold(0.0, f64::max);
    let full_scale = f64::from(i16::MAX);
    10.0 * (loudest / (full_scale * full_scale)).log10()
}

/// The longest flat stretch of one channel at positive or negative full scale, in samples.
pub(super) fn clipped_run(channels: u16, samples: &[i16]) -> usize {
    let channels = usize::from(channels.max(1));
    // The length of the current stretch of each channel, negative while it is at negative full scale.
    let mut runs = vec![0_isize; channels];
    let mut longest = 0;
    for frame in samples.chunks_exact(channels) {
        for (run, &sample) in runs.iter_mut().zip(frame) {
            *run = if sample == i16::MAX {
                (*run).max(0) + 1
            } else if sample <= -i16::MAX {
                (*run).min(0) - 1
            } else {
                0
            };
            longest = longest.max(run.unsigned_abs());
        }
    }
    longest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of a 500 Hz square wave of `amplitude` at 8 kHz: its power is the square of its amplitude.
    fn square(amplitude: i16) -> Member {
        let samples = (0..8000).map(|index| if index / 8 % 2 == 0 { amplitude } else { -amplitude }).collect();
        Member { name: "square".to_owned(), channels: 1, sample_rate: 8000, samples }
    }

    #[test]
    fn loudness_is_the_power_of_the_loudest_stretch() {
        let half = loudness(&square(16384));
        assert!((half + 6.02).abs() < 0.01, "{half}");

        // The same tone for a tenth of a second carries a quarter of the energy of the 400 ms window.
        let mut click = square(16384);
        click.samples.truncate(800);
        assert!((loudness(&click) - (half - 6.02)).abs() < 0.01);
    }

    #[test]
    fn a_clipped_run_is_a_flat_top_of_one_sign_in_one_channel() {
        assert_eq!(clipped_run(1, &square(i16::MAX).samples), 8);
        assert_eq!(clipped_run(1, &square(i16::MAX - 1).samples), 0);
        // Interleaved stereo: the left channel holds full scale for three frames, the right never does.
        assert_eq!(clipped_run(2, &[i16::MIN, 0, i16::MIN, 0, i16::MIN, 0, i16::MAX, 0]), 3);
    }
}
