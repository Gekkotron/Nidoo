//! FLAC on the wire: the `codec_header` of a FLAC `stream/start` and the
//! encoder that turns the group's s16le PCM chunks into FLAC frames.
//!
//! The spec asks for `codec_header` to be the `fLaC` marker followed by the
//! STREAMINFO block; sendspin-cpp (ESPHome) accepts exactly that, 42 bytes
//! with STREAMINFO flagged as the last metadata block. Each audio chunk
//! carries whole frames; a chunk of the group's 20 ms is one frame.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flacenc::component::{BitRepr, StreamInfo};
use flacenc::error::Verify;
use flacenc::source::{Fill, FrameBuf};

use crate::pacer::CHUNK_FRAMES;

/// Samples per channel in one frame (STREAMINFO's minimum and maximum
/// block size): the group's 20 ms chunk at 48 kHz.
pub const BLOCK_FRAMES: usize = CHUNK_FRAMES;

/// Length of [`codec_header`]: marker, block header and STREAMINFO body.
pub const CODEC_HEADER_LEN: usize = 4 + 4 + 34;

/// `fLaC` and a STREAMINFO block (the last metadata block) for a stream of
/// [`BLOCK_FRAMES`]-sample frames. Frame sizes, sample count and MD5 are
/// unknown in a live stream and left at 0, as FLAC allows.
pub fn codec_header(sample_rate: u32, channels: u8, bit_depth: u8) -> [u8; CODEC_HEADER_LEN] {
    let mut h = [0u8; CODEC_HEADER_LEN];
    h[..4].copy_from_slice(b"fLaC");
    // Last-metadata-block flag, type 0 (STREAMINFO), length 34.
    h[4..8].copy_from_slice(&[0x80, 0x00, 0x00, 0x22]);
    let block = (BLOCK_FRAMES as u16).to_be_bytes();
    h[8..10].copy_from_slice(&block);
    h[10..12].copy_from_slice(&block);
    // Minimum and maximum frame size (24 bits each): unknown, 0.
    // Then 20 bits of sample rate, 3 of channels - 1, 5 of bits per sample - 1
    // and the top 4 of the 36-bit sample count (0).
    let packed: u64 = (u64::from(sample_rate) << 44)
        | (u64::from(channels.saturating_sub(1)) << 41)
        | (u64::from(bit_depth.saturating_sub(1)) << 36);
    h[18..26].copy_from_slice(&packed.to_be_bytes());
    // The rest of the sample count and the MD5 signature: 0.
    h
}

/// [`codec_header`] in the standard base64 `stream/start` carries.
pub fn codec_header_base64(sample_rate: u32, channels: u8, bit_depth: u8) -> String {
    STANDARD.encode(codec_header(sample_rate, channels, bit_depth))
}

/// Encodes one stream's s16le PCM chunks into FLAC frames, numbered from 0
/// at each new stream.
pub struct FlacEncoder {
    config: flacenc::error::Verified<flacenc::config::Encoder>,
    info: StreamInfo,
    channels: usize,
    next_frame: usize,
}

impl FlacEncoder {
    /// A 16-bit encoder; errors when FLAC cannot carry the format.
    pub fn new(sample_rate: u32, channels: u8) -> anyhow::Result<Self> {
        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|(_, e)| anyhow::anyhow!("FLAC encoder config: {e:?}"))?;
        let info = StreamInfo::new(sample_rate as usize, usize::from(channels), 16)
            .map_err(|e| anyhow::anyhow!("FLAC stream info: {e:?}"))?;
        Ok(Self {
            config,
            info,
            channels: usize::from(channels),
            next_frame: 0,
        })
    }

    /// The FLAC frames for `pcm` (s16le, interleaved): one per
    /// [`BLOCK_FRAMES`] samples, the last one shorter when `pcm` does not
    /// fill it. Trailing bytes short of one sample per channel are ignored.
    pub fn encode(&mut self, pcm: &[u8]) -> anyhow::Result<Vec<u8>> {
        let frame_bytes = self.channels * 2;
        let usable = pcm.len() / frame_bytes * frame_bytes;
        let mut out = Vec::with_capacity(usable / 2);
        for block in pcm[..usable].chunks(BLOCK_FRAMES * frame_bytes) {
            let mut buf = FrameBuf::with_size(self.channels, block.len() / frame_bytes)
                .map_err(|e| anyhow::anyhow!("FLAC frame buffer: {e:?}"))?;
            buf.fill_le_bytes(block, 2)
                .map_err(|e| anyhow::anyhow!("FLAC frame buffer: {e:?}"))?;
            let frame =
                flacenc::encode_fixed_size_frame(&self.config, &buf, self.next_frame, &self.info)
                    .map_err(|e| anyhow::anyhow!("FLAC frame: {e:?}"))?;
            self.next_frame += 1;
            let mut sink = flacenc::bitsink::ByteSink::new();
            frame
                .write(&mut sink)
                .map_err(|e| anyhow::anyhow!("FLAC frame bytes: {e:?}"))?;
            out.extend_from_slice(sink.as_slice());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 20 ms stereo chunk of two different tones, so the channels differ.
    fn tone_chunk(start: usize) -> Vec<u8> {
        let mut pcm = Vec::with_capacity(BLOCK_FRAMES * 4);
        for i in start..start + BLOCK_FRAMES {
            let t = i as f64 / 48_000.0;
            let l = (t * 440.0 * std::f64::consts::TAU).sin() * 12_000.0;
            let r = (t * 660.0 * std::f64::consts::TAU).sin() * 8_000.0;
            pcm.extend_from_slice(&(l as i16).to_le_bytes());
            pcm.extend_from_slice(&(r as i16).to_le_bytes());
        }
        pcm
    }

    /// Decodes a header and frames with an independent decoder (claxon) into
    /// s16le bytes.
    fn decode(stream: &[u8]) -> (claxon::metadata::StreamInfo, Vec<u8>) {
        let mut reader = claxon::FlacReader::new(std::io::Cursor::new(stream)).unwrap();
        let info = reader.streaminfo();
        let mut pcm = Vec::new();
        for s in reader.samples() {
            pcm.extend_from_slice(&(s.unwrap() as i16).to_le_bytes());
        }
        (info, pcm)
    }

    #[test]
    fn codec_header_is_marker_and_last_streaminfo() {
        let h = codec_header(48_000, 2, 16);
        assert_eq!(&h[..8], b"fLaC\x80\x00\x00\x22");
        let b64 = codec_header_base64(48_000, 2, 16);
        // sendspin-cpp checks the exact length.
        assert_eq!(b64.len(), 56);
        assert_eq!(STANDARD.decode(&b64).unwrap(), h);

        let (info, pcm) = decode(&h);
        assert_eq!(info.sample_rate, 48_000);
        assert_eq!(info.channels, 2);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!((info.min_block_size, info.max_block_size), (960, 960));
        assert_eq!(info.samples, None);
        assert!(pcm.is_empty());
    }

    #[test]
    fn frames_decode_to_the_same_pcm() {
        let mut enc = FlacEncoder::new(48_000, 2).unwrap();
        let mut stream = codec_header(48_000, 2, 16).to_vec();
        let mut pcm = Vec::new();
        for c in 0..5 {
            let chunk = tone_chunk(c * BLOCK_FRAMES);
            stream.extend(enc.encode(&chunk).unwrap());
            pcm.extend(chunk);
        }
        let (_, decoded) = decode(&stream);
        assert_eq!(decoded, pcm);
    }

    #[test]
    fn frames_are_smaller_than_pcm() {
        let mut enc = FlacEncoder::new(48_000, 2).unwrap();
        let chunk = tone_chunk(0);
        let flac = enc.encode(&chunk).unwrap();
        assert!(flac.len() < chunk.len() * 3 / 4, "{} bytes", flac.len());
        // Silence, between tracks or while held, costs next to nothing.
        let silence = enc.encode(&[0; BLOCK_FRAMES * 4]).unwrap();
        assert!(silence.len() < 64, "{} bytes", silence.len());
    }

    #[test]
    fn long_and_short_chunks_split_into_whole_frames() {
        let mut enc = FlacEncoder::new(48_000, 2).unwrap();
        let mut stream = codec_header(48_000, 2, 16).to_vec();
        // Two blocks and a half, then a stray byte that is not a whole sample.
        let mut pcm = tone_chunk(0);
        pcm.extend(tone_chunk(BLOCK_FRAMES));
        pcm.extend(&tone_chunk(2 * BLOCK_FRAMES)[..BLOCK_FRAMES * 2]);
        let mut sent = pcm.clone();
        sent.push(7);
        stream.extend(enc.encode(&sent).unwrap());
        let (_, decoded) = decode(&stream);
        assert_eq!(decoded, pcm);
    }
}
