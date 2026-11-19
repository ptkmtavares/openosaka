//! Helpers of the `sound` tests shared by the tier-1 and tier-2 cases.
use ogg::PacketReader;

pub(crate) struct Decoded {
    pub(crate) channels: usize,
    pub(crate) pre_skip: usize,
    pub(crate) input_rate: u32,
    pub(crate) final_granule: u64,
    pub(crate) eos: bool,
    /// Interleaved samples with pre-skip removed and trimmed to the end granule.
    pub(crate) pcm: Vec<f32>,
}

pub(crate) fn decode(file: Vec<u8>) -> Decoded {
    let mut reader = PacketReader::new(std::io::Cursor::new(file));
    let head = reader.read_packet().expect("read").expect("head");
    assert_eq!(&head.data[..8], b"OpusHead");
    let channels = usize::from(head.data[9]);
    let pre_skip = usize::from(u16::from_le_bytes([head.data[10], head.data[11]]));
    let input_rate = u32::from_le_bytes([head.data[12], head.data[13], head.data[14], head.data[15]]);
    let tags = reader.read_packet().expect("read").expect("tags");
    assert_eq!(&tags.data[..8], b"OpusTags");
    let layout = if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo };
    let mut decoder = opus::Decoder::new(48000, layout).expect("decoder");
    let mut pcm = Vec::new();
    let (mut final_granule, mut eos) = (0, false);
    let mut buf = vec![0f32; 960 * channels];
    while let Some(packet) = reader.read_packet().expect("read") {
        let n = decoder.decode_float(&packet.data, &mut buf, false).expect("decode");
        pcm.extend_from_slice(&buf[..n * channels]);
        final_granule = packet.absgp_page();
        eos = packet.last_in_stream();
    }
    let played = usize::try_from(final_granule).expect("granule") - pre_skip;
    pcm.drain(..pre_skip * channels);
    pcm.truncate(played * channels);
    Decoded { channels, pre_skip, input_rate, final_granule, eos, pcm }
}
