//! Sequential reads from a borrowed byte slice.

/// A bounded cursor for binary formats. Failed reads leave the cursor unchanged.
#[derive(Clone, Copy, Debug)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> ByteReader<'a> {
    /// Starts at the first byte of `data`.
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// Returns the offset of the next unread byte.
    pub const fn position(&self) -> usize {
        self.at
    }

    /// Returns the number of unread bytes.
    pub const fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    /// Borrows the next `n` bytes and advances on success.
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let bytes = self.data.get(self.at..end)?;
        self.at = end;
        Some(bytes)
    }

    fn take_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let bytes = self.data.get(self.at..end)?.try_into().ok()?;
        self.at = end;
        Some(bytes)
    }

    /// Reads one byte.
    pub fn u8(&mut self) -> Option<u8> {
        self.take_array::<1>().map(|[byte]| byte)
    }

    /// Reads an unsigned 16-bit little-endian integer.
    pub fn u16_le(&mut self) -> Option<u16> {
        self.take_array().map(u16::from_le_bytes)
    }

    /// Reads an unsigned 32-bit little-endian integer.
    pub fn u32_le(&mut self) -> Option<u32> {
        self.take_array().map(u32::from_le_bytes)
    }

    /// Reads a signed 32-bit little-endian integer.
    pub fn i32_le(&mut self) -> Option<i32> {
        self.take_array().map(i32::from_le_bytes)
    }

    /// Reads a little-endian IEEE 754 binary32 value without changing its bits.
    pub fn f32_le(&mut self) -> Option<f32> {
        self.u32_le().map(f32::from_bits)
    }

    /// Advances past `n` bytes if all are available.
    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    /// Returns whether the input has been consumed exactly.
    pub const fn is_finished(&self) -> bool {
        self.remaining() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_values_in_sequence() {
        let mut reader = ByteReader::new(&[1, 2, 0, 3, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff, 0x00, 0x00, 0xc0, 0x7f]);
        assert_eq!(reader.u8(), Some(1));
        assert_eq!(reader.u16_le(), Some(2));
        assert_eq!(reader.u32_le(), Some(3));
        assert_eq!(reader.i32_le(), Some(-2));
        assert_eq!(reader.position(), 11);
        assert_eq!(reader.f32_le().map(f32::to_bits), Some(0x7fc0_0000));
        assert!(reader.is_finished());
    }

    #[test]
    fn a_failed_read_leaves_the_cursor_unchanged() {
        let mut reader = ByteReader::new(&[1, 2, 3]);
        assert_eq!(reader.u32_le(), None);
        assert_eq!(reader.take(4), None);
        assert_eq!(reader.take(usize::MAX), None);
        assert_eq!(reader.skip(4), None);
        assert_eq!((reader.position(), reader.remaining()), (0, 3));
        assert_eq!(reader.skip(2), Some(()));
        assert_eq!(reader.take(1), Some(&[3][..]));
        assert_eq!(reader.u8(), None);
        assert!(reader.is_finished());
    }
}
