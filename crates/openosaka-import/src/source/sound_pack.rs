//! Reads and decodes the two sound packs into validated PCM members.
use std::io::Read;
use std::path::Path;

use openosaka_content::{AudioError, Member};

use super::sound_catalog::{Pack, SOUND00, SOUND01};
use super::wav::parse_member;

/// Validates the encoded length and span tiling, then XOR-decodes the whole
/// pack once (members sit at unaligned offsets, so never per member).
pub fn decode_pack_bytes(pack: &Pack<'_>, mut bytes: Vec<u8>) -> Result<Vec<u8>, AudioError> {
    if bytes.len() != pack.bytes {
        return Err(AudioError::Pack(format!("{}: expected {} bytes, found {}", pack.file, pack.bytes, bytes.len())));
    }
    let mut next = 0usize;
    for span in pack.spans {
        if span.offset != next {
            return Err(AudioError::Pack(format!(
                "{}/{}: span starts at {}, expected contiguous {next}",
                pack.file, span.name, span.offset
            )));
        }
        next = next
            .checked_add(span.size)
            .ok_or_else(|| AudioError::Pack(format!("{}/{}: overflowing span", pack.file, span.name)))?;
    }
    if next != pack.bytes {
        return Err(AudioError::Pack(format!("{}: spans cover {next} of {} bytes", pack.file, pack.bytes)));
    }
    openosaka_formats::decode_pack(&mut bytes, pack.key);
    Ok(bytes)
}

/// Parses every member of an encoded sound pack.
pub fn members_from_pack(pack: &Pack<'_>, encoded: Vec<u8>) -> Result<Vec<Member>, AudioError> {
    let decoded = decode_pack_bytes(pack, encoded)?;
    pack.spans.iter().map(|span| parse_member(span.name, &decoded[span.offset..span.offset + span.size])).collect()
}

fn read_pack(directory: &Path, pack: &Pack<'_>) -> Result<Vec<u8>, AudioError> {
    let path = directory.join(pack.file);
    let io = |error: std::io::Error| AudioError::Pack(format!("{}: {error}", path.display()));
    let file = std::fs::File::open(&path).map_err(io)?;
    let size = file.metadata().map_err(io)?.len();
    if size != pack.bytes as u64 {
        return Err(AudioError::Pack(format!("{}: expected {} bytes, found {size}", path.display(), pack.bytes)));
    }
    let mut bytes = Vec::with_capacity(pack.bytes);
    file.take(pack.bytes as u64 + 1).read_to_end(&mut bytes).map_err(io)?;
    Ok(bytes)
}

/// Loads all 24 sound00 members and ED_MIX_MASTER from `directory`
/// (the original corpus root containing `sound/`).
pub fn load_members(directory: &Path) -> Result<Vec<Member>, AudioError> {
    let (sound00, sound01) = std::thread::scope(|scope| {
        let h0 = scope.spawn(|| read_pack(directory, &SOUND00).and_then(|bytes| members_from_pack(&SOUND00, bytes)));
        let h1 = scope.spawn(|| read_pack(directory, &SOUND01).and_then(|bytes| members_from_pack(&SOUND01, bytes)));
        (
            h0.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            h1.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        )
    });
    let mut members = sound00?;
    members.extend(sound01?);
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::super::sound_catalog::Span;
    use super::super::wav::synthetic_wav;
    use super::*;

    const KEY: u32 = 0x1234_5678;

    fn encode(mut bytes: Vec<u8>) -> Vec<u8> {
        openosaka_formats::decode_pack(&mut bytes, KEY); // XOR is its own inverse
        bytes
    }

    fn fixture() -> (Vec<u8>, usize) {
        let a = synthetic_wav(1, 22050, 1, 16, &[(b"cue ", vec![0; 4])], &[5, 6, 7]);
        let b = synthetic_wav(2, 44100, 1, 16, &[], &[1, 2, 3, 4]);
        let split = a.len();
        ([a, b].concat(), split)
    }

    macro_rules! pack {
        ($name:ident, $a:expr, $b:expr, $bytes:expr) => {
            let spans = [
                Span { name: "A", offset: 0, size: $a, sha256: "" },
                Span { name: "B", offset: $a, size: $b, sha256: "" },
            ];
            let $name = Pack { file: "t.bin", key: KEY, bytes: $bytes, spans: &spans };
        };
    }

    #[test]
    fn slices_members_at_unaligned_offsets_after_whole_pack_decode() {
        let (wav, split) = fixture();
        assert_ne!(split % 4, 0, "fixture must exercise an unaligned member offset");
        pack!(pack, split, wav.len() - split, wav.len());
        let members = members_from_pack(&pack, encode(wav)).unwrap();
        assert_eq!((members[0].channels, members[0].sample_rate, &members[0].samples[..]), (1, 22050, &[5, 6, 7][..]));
        assert_eq!(
            (members[1].channels, members[1].sample_rate, &members[1].samples[..]),
            (2, 44100, &[1, 2, 3, 4][..])
        );
    }

    #[test]
    fn rejects_wrong_length_gaps_and_corrupt_members() {
        let (wav, split) = fixture();
        pack!(good, split, wav.len() - split, wav.len());
        let mut short = encode(wav.clone());
        short.pop();
        assert!(members_from_pack(&good, short).unwrap_err().to_string().contains("expected"));
        pack!(gap, split, wav.len() - split - 4, wav.len());
        assert!(members_from_pack(&gap, encode(wav.clone())).unwrap_err().to_string().contains("spans cover"));
        let mut corrupt = wav;
        corrupt[0] ^= 0xff;
        assert!(members_from_pack(&good, encode(corrupt)).unwrap_err().to_string().contains("RIFF"));
    }

    #[test]
    fn catalog_spans_tile_both_packs() {
        for pack in [&SOUND00, &SOUND01] {
            let mut next = 0;
            for span in pack.spans {
                assert_eq!(span.offset, next);
                next += span.size;
            }
            assert_eq!(next, pack.bytes);
        }
        assert_eq!(
            (SOUND00.bytes, SOUND00.spans.len(), SOUND01.bytes, SOUND01.spans.len()),
            (4_294_088, 24, 23_195_872, 1)
        );
    }
}
