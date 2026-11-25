//! The wheel's fractions. A wheel reports its turn in notches that may be fractions (smooth scrolling, a high-resolution
//! wheel); the game takes whole notches, so the fraction waits for the rest of its notch.

/// The turn of a wheel not yet whole.
#[derive(Debug, Default)]
pub struct Notches(f64);

impl Notches {
    /// Adds `notches` (positive is up) and takes the whole notches there are now; the fraction stays.
    pub fn push(&mut self, notches: f64) -> i32 {
        self.0 += notches;
        let whole = self.0.trunc();
        self.0 -= whole;
        whole as i32
    }

    /// Forgets the fraction: the wheel is no longer the one that turned.
    pub fn clear(&mut self) {
        self.0 = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1.2 notches arrive as 0.4 + 0.4 + 0.4: one notch is taken, the 0.2 left over waits. Down is negative.
    #[test]
    fn a_fraction_of_a_notch_waits_for_the_rest() {
        for (name, steps, taken) in [
            ("three thirds of 0.4", &[0.4, 0.4, 0.4][..], &[0, 0, 1][..]),
            ("a notch at once", &[1.0], &[1]),
            ("two and a half", &[2.5, 0.5], &[2, 1]),
            ("down", &[-1.5, -0.5], &[-1, -1]),
            ("up then down cancel", &[0.6, -0.6], &[0, 0]),
        ] {
            let mut notches = Notches::default();
            let got: Vec<i32> = steps.iter().map(|step| notches.push(*step)).collect();
            assert_eq!(got, taken, "{name}");
        }
    }

    #[test]
    fn clearing_forgets_the_fraction() {
        let mut notches = Notches::default();
        notches.push(0.5);
        notches.clear();
        assert_eq!(notches.push(0.5), 0);
    }
}
