//! Checked iteration over RIFF chunk lists.

use openosaka_core::bytes::ByteReader;

/// A malformed chunk list, including the available body for a truncated chunk.
#[derive(Debug)]
pub(crate) enum FormatError<'a> {
    Header,
    #[cfg_attr(
        not(any(feature = "mods", test)),
        expect(dead_code, reason = "the mod WAV reader uses the truncated body; the source reader rejects it")
    )]
    Body {
        tag: &'a [u8],
        size: u32,
        available: &'a [u8],
    },
    Padding,
}

/// Walks a chunk list, reporting a missing final pad after its chunk.
pub(crate) fn chunks(data: &[u8]) -> impl Iterator<Item = Result<(&[u8], &[u8]), FormatError<'_>>> {
    let mut reader = ByteReader::new(data);
    let mut padding = false;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        if padding {
            padding = false;
            if reader.skip(1).is_none() {
                done = true;
                return Some(Err(FormatError::Padding));
            }
        }
        if reader.is_finished() {
            return None;
        }
        let Some(tag) = reader.take(4) else {
            done = true;
            return Some(Err(FormatError::Header));
        };
        let Some(size) = reader.u32_le() else {
            done = true;
            return Some(Err(FormatError::Header));
        };
        let Ok(length) = usize::try_from(size) else {
            done = true;
            let available = reader.take(reader.remaining()).unwrap_or_default();
            return Some(Err(FormatError::Body { tag, size, available }));
        };
        let Some(body) = reader.take(length) else {
            done = true;
            let available = reader.take(reader.remaining()).unwrap_or_default();
            return Some(Err(FormatError::Body { tag, size, available }));
        };
        padding = size & 1 != 0;
        Some(Ok((tag, body)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_incomplete_chunks_and_padding() {
        assert!(matches!(chunks(b"abc").next(), Some(Err(FormatError::Header))));
        assert!(matches!(
            chunks(b"data\x04\0\0\0ab").next(),
            Some(Err(FormatError::Body { tag: b"data", size: 4, available: b"ab" }))
        ));
        let mut odd = chunks(b"data\x01\0\0\0x");
        assert!(matches!(odd.next(), Some(Ok((b"data", b"x")))));
        assert!(matches!(odd.next(), Some(Err(FormatError::Padding))));
        assert!(odd.next().is_none());
    }
}
