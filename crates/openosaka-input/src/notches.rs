//! The wheel's fractions. A wheel reports its turn in notches that may be fractions (smooth scrolling, a high-resolution
//! wheel); the game takes whole notches, so the fraction waits for the rest of its notch.

/// The turn of a wheel not yet whole.
#[derive(Debug, Default)]
pub struct Notches(f64);

impl Notches {
    /// Adds `notches` (positive is up) and takes the whole notches there are now; the fraction stays.
    pub fn push(&mut self, notches: f64) -> i32 {
        if !notches.is_finite() {
            return 0;
        }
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
