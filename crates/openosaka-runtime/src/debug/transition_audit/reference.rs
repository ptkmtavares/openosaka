//! The ordinary-motion reference: histograms of every metric per bone and per clip.

use super::{BINS, Hist, MIN_SAMPLES, RefStore};

/// Values at or under this (and NaN) fall in the first bin: the lower edge of a [`Hist`].
pub(super) const HIST_FLOOR: f32 = 1e-5;
/// Bins per power of ten of a [`Hist`]: a bin is a 12 % wide step.
const BINS_PER_DECADE: f32 = 20.0;
/// Decades below 1 that [`HIST_FLOOR`] lies: `log10(1e-5)`.
const FLOOR_DECADES: f32 = 5.0;

impl Hist {
    pub(super) fn new() -> Self {
        Self { bins: vec![0; BINS], n: 0 }
    }
    fn bin(value: f32) -> usize {
        if value.is_nan() || value <= HIST_FLOOR {
            0
        } else {
            (((value.log10() + FLOOR_DECADES) * BINS_PER_DECADE) as usize).min(BINS - 1)
        }
    }
    pub(super) fn add(&mut self, value: f32) {
        self.bins[Self::bin(value)] += 1;
        self.n += 1;
    }
    /// Upper edge of the bin holding quantile `q`.
    pub(super) fn quantile(&self, q: f64) -> f32 {
        let want = (q * self.n as f64).ceil().max(1.0) as u64;
        let mut seen = 0;
        for (index, &count) in self.bins.iter().enumerate() {
            seen += u64::from(count);
            if seen >= want {
                return 10f32.powf((index + 1) as f32 / BINS_PER_DECADE - FLOOR_DECADES);
            }
        }
        10f32.powf(BINS as f32 / BINS_PER_DECADE - FLOOR_DECADES)
    }
    fn merge(&mut self, other: &Hist) {
        for (a, b) in self.bins.iter_mut().zip(&other.bins) {
            *a += b;
        }
        self.n += other.n;
    }
}

/// Adds the histograms of `other` to those of `mine` under every key; a key `mine` lacks gets a copy.
fn merge_into<K: Copy + Eq + std::hash::Hash>(
    mine: &mut std::collections::HashMap<K, [Hist; 6]>,
    other: &std::collections::HashMap<K, [Hist; 6]>,
) {
    for (key, hists) in other {
        match mine.get_mut(key) {
            Some(mine) => {
                for (a, b) in mine.iter_mut().zip(hists) {
                    a.merge(b);
                }
            }
            None => {
                mine.insert(*key, hists.clone());
            }
        }
    }
}

impl RefStore {
    pub(super) fn add(&mut self, clip: Option<usize>, bone: usize, values: [f32; 6]) {
        let blank = || std::array::from_fn(|_| Hist::new());
        if let Some(clip) = clip {
            let hists = self.clip.entry((clip, bone)).or_insert_with(blank);
            for (h, v) in hists.iter_mut().zip(values) {
                h.add(v);
            }
        }
        let hists = self.global.entry(bone).or_insert_with(blank);
        for (h, v) in hists.iter_mut().zip(values) {
            h.add(v);
        }
    }
    /// Adds what `other` collected; `other` stays whole (several references are built from the same workers' stores).
    pub(super) fn merge(&mut self, other: &RefStore) {
        merge_into(&mut self.clip, &other.clip);
        merge_into(&mut self.global, &other.global);
        self.poses.merge(&other.poses);
    }
    /// p99.9 of `metric` for `bone` in `clip` (global bone distribution when the clip has too few samples).
    pub(super) fn p999(&self, clip: Option<usize>, bone: usize, metric: usize) -> f32 {
        clip.and_then(|clip| self.clip.get(&(clip, bone)))
            .filter(|h| h[metric].n >= MIN_SAMPLES)
            .or_else(|| self.global.get(&bone))
            .map_or(0.0, |h| h[metric].quantile(0.999))
    }
}
