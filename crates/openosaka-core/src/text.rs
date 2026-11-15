//! Formatting into a buffer on the stack, for the hot paths that must not allocate.

use std::fmt;

/// Up to `N` bytes of text written with [`write!`] into an array: a `format!` that allocates nothing. Writing past `N`
/// bytes fails with [`fmt::Error`] and keeps what fitted.
#[derive(Clone, Debug)]
pub struct StackText<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> StackText<N> {
    /// Empty text.
    pub const fn new() -> Self {
        Self { bytes: [0; N], len: 0 }
    }

    /// What has been written so far.
    pub fn as_str(&self) -> &str {
        // Only `write_str` fills the buffer and it copies whole `&str`s, so this never fails; an empty text is the
        // harmless answer to a state that cannot happen.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

impl<const N: usize> Default for StackText<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Write for StackText<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).filter(|end| *end <= N).ok_or(fmt::Error)?;
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    #[test]
    fn it_formats_like_format() {
        let name = "ab";
        let mut text = StackText::<32>::new();
        write!(text, "{:.2}|{}|{:.6}", 12.3456_f64, name, 0.5_f32).unwrap();
        assert_eq!(text.as_str(), format!("{:.2}|{}|{:.6}", 12.3456_f64, name, 0.5_f32));
    }

    #[test]
    fn it_fails_instead_of_overflowing_and_keeps_what_fitted() {
        let mut text = StackText::<4>::new();
        assert!(write!(text, "ab").is_ok());
        assert!(write!(text, "cde").is_err());
        assert_eq!(text.as_str(), "ab");
        assert!(write!(text, "cd").is_ok());
        assert_eq!(text.as_str(), "abcd");
    }
}
