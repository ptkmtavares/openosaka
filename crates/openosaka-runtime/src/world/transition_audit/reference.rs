//! The ordinary-motion reference: histograms of every metric per bone and per clip.

use super::{BINS, Hist, MIN_SAMPLES, RefStore};

impl Hist {
    pub(super) fn new() -> Self {
        Self { bins: vec![0; BINS], n: 0 }
    }
    #[expect(clippy::neg_cmp_op_on_partial_ord, reason = "NaN must take the negated branch, as in the source")]
    fn bin(value: f32) -> usize {
        if !(value > 1e-5) { 0 } else { (((value.log10() + 5.0) * 20.0) as usize).min(BINS - 1) }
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
                return 10f32.powf((index + 1) as f32 / 20.0 - 5.0);
            }
        }
        10f32.powf(BINS as f32 / 20.0 - 5.0)
    }
    fn merge(&mut self, other: &Hist) {
        for (a, b) in self.bins.iter_mut().zip(&other.bins) {
            *a += b;
        }
        self.n += other.n;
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
    pub(super) fn merge(&mut self, other: RefStore) {
        for (key, hists) in other.clip {
            match self.clip.get_mut(&key) {
                Some(mine) => {
                    for (a, b) in mine.iter_mut().zip(&hists) {
                        a.merge(b);
                    }
                }
                None => {
                    self.clip.insert(key, hists);
                }
            }
        }
        for (key, hists) in other.global {
            match self.global.get_mut(&key) {
                Some(mine) => {
                    for (a, b) in mine.iter_mut().zip(&hists) {
                        a.merge(b);
                    }
                }
                None => {
                    self.global.insert(key, hists);
                }
            }
        }
    }
    /// p99.9 of `metric` for `bone` in `clip` (global bone distribution when the clip has too few samples).
    pub(super) fn p999(&self, clip: Option<usize>, bone: usize, metric: usize) -> f32 {
        clip.and_then(|clip| self.clip.get(&(clip, bone)))
            .filter(|h| h[metric].n >= MIN_SAMPLES)
            .or_else(|| self.global.get(&bone))
            .map_or(0.0, |h| h[metric].quantile(0.999))
    }
}
