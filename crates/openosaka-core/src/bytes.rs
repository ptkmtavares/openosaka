//! Sequential reads from a borrowed byte slice.

/// A bounded cursor for binary formats. Failed reads leave the cursor unchanged.
#[derive(Clone, Copy)]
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

    /// Reads one byte.
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    /// Reads an unsigned 16-bit little-endian integer.
    pub fn u16_le(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    /// Reads an unsigned 32-bit little-endian integer.
    pub fn u32_le(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// Reads a signed 32-bit little-endian integer.
    pub fn i32_le(&mut self) -> Option<i32> {
        self.u32_le().map(|word| word.cast_signed())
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
    pub const fn finish(&self) -> bool {
        self.remaining() == 0
    }
}
