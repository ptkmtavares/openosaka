//! Original complete-word XOR; catalog offsets address the decoded whole pack.
/// Decodes existing owned storage without another allocation. Final 0–3 bytes
/// are untouched, matching the original pack contract.
pub fn decode_pack(bytes: &mut [u8], key: u32) {
    let mut chunks = bytes.chunks_exact_mut(32);
    for chunk in &mut chunks {
        for word in chunk.chunks_exact_mut(4) {
            let decoded = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) ^ key;
            word.copy_from_slice(&decoded.to_le_bytes());
        }
    }
    for word in chunks.into_remainder().chunks_exact_mut(4) {
        let decoded = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) ^ key;
        word.copy_from_slice(&decoded.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::decode_pack;
    #[test]
    fn complete_words_decode_and_incomplete_tail_is_preserved() {
        let key = 0x8795dbbe;
        let mut bytes = vec![0x89, 0xce, 0x88, 0x5d, 0x31, 0x99, 0x41, 0x40, 0xfa, 0x12, 0x34];
        let original = bytes.clone();
        decode_pack(&mut bytes, key);
        assert_eq!(&bytes[..8], &[0x37, 0x15, 0x1d, 0xda, 0x8f, 0x42, 0xd4, 0xc7]);
        assert_eq!(&bytes[8..], &original[8..]);
        decode_pack(&mut bytes, key);
        assert_eq!(bytes, original);
    }
}
