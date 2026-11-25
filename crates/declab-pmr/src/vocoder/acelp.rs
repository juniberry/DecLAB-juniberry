// made by CasualArclamp
//! TETRA speech (TCH/S): the ACELP codec of ETSI EN 300 395-2 with its
//! speech channel decoding, built natively from the vendored clean-room
//! `tetra-acelp` crate.
//!
//! The codec itself is clause 4 of the standard (137 bits per 30 ms frame).
//! TCH/S channel decoding, including the two protected sensitivity classes
//! and their CRC, lives in [`crate::tetra::speech_channel`].
//!
//! Decoding a slot takes the descrambled type-4 soft bits of a full timeslot
//! (432) or of block 2 alone (216, the first half stolen). It writes two
//! 30 ms frames of 8 kHz speech (480 samples, the first concealed when
//! stolen) and returns the bad-frame flags: bit 0 frame 1, bit 1 frame 2.

use tetra_acelp::{Decoder, FRAME_BITS, FRAME_SAMPLES, FrameQuality, SpeechFrame};

use crate::tetra::speech_channel;

/// Samples of 8 kHz speech a slot decodes to (two 30 ms frames).
pub const SLOT_SAMPLES: usize = 2 * FRAME_SAMPLES;

/// One codec instance (the codec keeps state between frames).
#[derive(Default)]
pub struct Acelp {
    decoder: Decoder,
}

impl Acelp {
    pub fn new() -> Acelp {
        Acelp::default()
    }

    /// Decode a slot's soft type-4 bits (432, or 216 when the first half
    /// was stolen) to 480 samples of 8 kHz speech in ±1. Returns the
    /// bad-frame flags (bit 0, bit 1).
    pub fn decode(&mut self, llr: &[f32], out: &mut [f32; SLOT_SAMPLES]) -> u32 {
        let slot = speech_channel::decode_slot(llr);
        let mut pcm = [0i16; SLOT_SAMPLES];
        for (i, frame) in slot.frames.iter().enumerate() {
            let mut bits = [false; FRAME_BITS];
            for (b, &v) in bits.iter_mut().zip(frame) {
                *b = v != 0;
            }
            let quality = if slot.bfi & (1 << i) != 0 {
                FrameQuality::bad()
            } else {
                FrameQuality::good()
            };
            let samples = self.decoder.decode(&SpeechFrame::from_bits(&bits), quality);
            pcm[i * FRAME_SAMPLES..(i + 1) * FRAME_SAMPLES].copy_from_slice(&samples);
        }
        for (o, &s) in out.iter_mut().zip(&pcm) {
            *o = f32::from(s) / 32768.0;
        }
        slot.bfi
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_the_simulated_tone() {
        let bits = crate::tetra::sim::test_traffic(0);
        let llr: Vec<f32> = bits
            .iter()
            .map(|&b| if b == 0 { 1.0 } else { -1.0 })
            .collect();
        let mut acelp = Acelp::new();
        let mut pcm = [0f32; SLOT_SAMPLES];
        assert_eq!(acelp.decode(&llr, &mut pcm), 0);
        // A 1 kHz tone makes 30 rising zero crossings in 30 ms.
        let crossings = pcm[240..]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        let hz = crossings as f32 * 8_000.0 / 240.0;
        assert!((hz - 1_000.0).abs() < 150.0, "heard {hz} Hz");
    }
}
