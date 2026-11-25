// made by CasualArclamp
//! TETRA speech channel decoding (TCH/S), ETSI EN 300 395-2 clause 5.
//!
//! The receiver hands over the descrambled type-4 soft bits of one timeslot:
//! 432 for a full slot, or 216 when the first half was stolen for signalling.
//! This module deinterleaves them, runs the rate-compatible punctured
//! convolutional code over the two protected sensitivity classes, checks the
//! class-2 CRC, and reorders the result into the one or two 137-bit speech
//! frames the ACELP codec decodes.
//!
//! The reference implementation's Viterbi decoder uses a 30-step sliding
//! window. A whole-block Viterbi with the code's zero tail is equivalent on a
//! clean channel and simpler; on a noisy one it can only do better.

use tetra_acelp::FRAME_BITS;

/// The two speech frames of one timeslot and their bad-frame flags
/// (bit 0 frame 1, bit 1 frame 2).
pub struct Slot {
    pub frames: [[u8; FRAME_BITS]; 2],
    pub bfi: u32,
}

const K: usize = 5;
const G: [u32; 3] = [0x1F, 0x1B, 0x15];

const N0: usize = 51;
const N1: usize = 56;
const N2: usize = 30;
const N0_2: usize = 102;
const N1_2: usize = 112;
const N2_2: usize = 60;
const N1_2_CODED: usize = 168;
const N2_2_CODED: usize = 162;
const N1_CODED: usize = 84;
const N2_CODED: usize = 81;
const CRC: usize = 8;
const FS_CRC: usize = 4;
const LINES: usize = 24;
const COLUMNS: usize = 18;

// Numeric tables of EN 300 395-2 clause 5.2.3 (CRC), 5.2.4 (interleaving)
// and 5.2.5 (sensitivity classes), not copied implementation.
//
// Sensitivity-class order, one-based bit positions in a 137-bit frame.
const TAB0: [usize; N0] = [
    35, 36, 37, 38, 39, 40, 41, 42, 43, 47, 48, 56, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 74,
    75, 83, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 101, 102, 110, 115, 116, 117, 118, 119, 120,
    121, 122, 123, 124, 128, 129, 137,
];
const TAB1: [usize; N1] = [
    58, 85, 112, 54, 81, 108, 135, 50, 77, 104, 131, 45, 72, 99, 126, 55, 82, 109, 136, 5, 13, 34,
    8, 16, 17, 22, 23, 24, 25, 26, 6, 14, 7, 15, 60, 87, 114, 46, 73, 100, 127, 44, 71, 98, 125,
    33, 49, 76, 103, 130, 59, 86, 113, 57, 84, 111,
];
const TAB2: [usize; N2] = [
    18, 19, 20, 21, 31, 32, 53, 80, 107, 134, 1, 2, 3, 4, 9, 10, 11, 12, 27, 28, 29, 30, 52, 79,
    106, 133, 51, 78, 105, 132,
];

const A1: [u8; 24] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
const A2: [u8; 24] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0, 0,
];
const FS_A2: [u8; 24] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
];

const TAB_CRC: [&[usize]; 8] = [
    &[1, 5, 8, 9, 13, 15, 16, 17, 19, 21, 22, 24, 25, 31, 32, 35, 36, 38, 40, 43, 44, 45, 48, 49, 50, 51, 53, 54, 56],
    &[2, 6, 9, 10, 14, 16, 17, 18, 20, 22, 23, 25, 26, 32, 33, 36, 37, 39, 41, 44, 45, 46, 49, 50, 51, 52, 54, 55, 57],
    &[3, 7, 10, 11, 15, 17, 18, 19, 21, 23, 24, 26, 27, 33, 34, 37, 38, 40, 42, 45, 46, 47, 50, 51, 52, 53, 55, 56, 58],
    &[1, 4, 5, 9, 11, 12, 13, 15, 17, 18, 20, 21, 27, 28, 31, 32, 34, 36, 39, 40, 41, 44, 45, 46, 47, 49, 50, 52, 57, 59],
    &[2, 5, 6, 10, 12, 13, 14, 16, 18, 19, 21, 22, 28, 29, 32, 33, 35, 37, 40, 41, 42, 45, 46, 47, 48, 50, 51, 53, 58, 60],
    &[3, 6, 7, 11, 13, 14, 15, 17, 19, 20, 22, 23, 29, 30, 33, 34, 36, 38, 41, 42, 43, 46, 47, 48, 49, 51, 52, 54, 59],
    &[4, 7, 8, 12, 14, 15, 16, 18, 20, 21, 23, 24, 30, 31, 34, 35, 37, 39, 42, 43, 44, 47, 48, 49, 50, 52, 53, 55, 60],
    &[1, 2, 3, 4, 8, 13, 14, 16, 19, 20, 22, 23, 25, 26, 27, 28, 29, 30, 32, 33, 34, 36, 37, 40, 41, 42, 44, 48, 50, 53, 56, 57, 58, 59, 60],
];

const FS_TAB_CRC: [&[usize]; 4] = [
    &[1, 4, 5, 7, 9, 10, 11, 12, 16, 19, 20, 22, 24, 25, 26, 27],
    &[1, 2, 4, 6, 7, 8, 9, 13, 16, 17, 19, 21, 22, 23, 24, 28],
    &[2, 3, 5, 7, 8, 9, 10, 14, 17, 18, 20, 22, 23, 24, 25, 29],
    &[3, 4, 6, 8, 9, 10, 11, 15, 18, 19, 21, 23, 24, 25, 26, 30],
];

/// Decode one timeslot's type-4 soft bits. `llr.len()` is 432 for a full slot
/// or 216 when the first half was stolen.
pub fn decode_slot(llr: &[f32]) -> Slot {
    if llr.len() >= 432 {
        let coded = deinterleave_speech(&llr[..432]);
        let decoded = channel_decode(&coded, false);
        let ok = crc_ok(&decoded, false);
        let frames = unbuild(&decoded, false);
        Slot { frames, bfi: if ok { 0 } else { 3 } }
    } else {
        assert!(llr.len() >= 216, "a TCH/S slot is 432 or 216 soft bits");
        let coded = deinterleave_signalling(&llr[..216]);
        let decoded = channel_decode(&coded, true);
        let ok = crc_ok(&decoded, true);
        let frames = unbuild(&decoded, true);
        Slot { frames, bfi: 1 | if ok { 0 } else { 2 } }
    }
}

/// 24 x 18 block interleaver, clause 5.2.4: the inverse of
/// [`deinterleave_speech`].
fn deinterleave_speech(input: &[f32]) -> Vec<f32> {
    assert_eq!(input.len(), LINES * COLUMNS);
    let mut out = vec![0.0; input.len()];
    for col in 0..COLUMNS {
        for row in 0..LINES {
            out[row * COLUMNS + col] = input[col * LINES + row];
        }
    }
    out
}

/// The signalling interleaver used for a stolen first half, clause 5.2.4.
fn deinterleave_signalling(input: &[f32]) -> Vec<f32> {
    let n = input.len();
    assert_eq!(n, 216);
    (0..n).map(|i| input[(101 * (i + 1)) % n]).collect()
}

/// Deinterleaved type-3 soft bits to the class-ordered hard bits: class 0,
/// then class 1, then class 2 and its CRC. The four tail bits are dropped.
fn channel_decode(coded: &[f32], half: bool) -> Vec<u8> {
    let (n0, n1, n2, n1_coded, n2_coded, crc, table2) = if half {
        (N0, N1, N2, N1_CODED, N2_CODED, FS_CRC, &FS_A2)
    } else {
        (N0_2, N1_2, N2_2, N1_2_CODED, N2_2_CODED, CRC, &A2)
    };
    assert_eq!(coded.len(), n0 + n1_coded + n2_coded);

    let mut out = Vec::with_capacity(n0 + n1 + n2 + crc);
    for &x in &coded[..n0] {
        out.push(if x >= 0.0 { 0 } else { 1 });
    }

    let steps1 = n1;
    let mut branches = Vec::with_capacity(n1 + n2 + crc + K - 1);
    let mut idx = 0;
    for step in 0..steps1 {
        let p = step % 8;
        let mut b = [None; 3];
        for row in 0..3 {
            if A1[p + row * 8] != 0 {
                b[row] = Some(coded[n0 + idx]);
                idx += 1;
            }
        }
        branches.push(b);
    }
    assert_eq!(idx, n1_coded, "class 1 puncturing");

    let steps2 = n2 + crc + K - 1;
    idx = 0;
    for step in 0..steps2 {
        let p = step % 8;
        let mut b = [None; 3];
        for row in 0..3 {
            if table2[p + row * 8] != 0 {
                b[row] = Some(coded[n0 + n1_coded + idx]);
                idx += 1;
            }
        }
        branches.push(b);
    }
    assert_eq!(idx, n2_coded, "class 2 puncturing");

    let bits = viterbi(&branches);
    out.extend_from_slice(&bits[..bits.len() - (K - 1)]);
    out
}

/// Whole-block soft Viterbi for the K = 5, rate-2/3 mother code. Returns one
/// bit per branch, with the zero tail included.
fn viterbi(branches: &[[Option<f32>; 3]]) -> Vec<u8> {
    let n = branches.len();
    let mut scores = [f32::NEG_INFINITY; 1 << (K - 1)];
    scores[0] = 0.0;
    let mut back = vec![[0u8; 1 << (K - 1)]; n];

    for (step, branch) in branches.iter().enumerate() {
        let mut next = [f32::NEG_INFINITY; 1 << (K - 1)];
        for arrival in 0..(1 << (K - 1)) {
            let input = ((arrival >> (K - 2)) & 1) as u32;
            for lsb in 0..2 {
                let start = ((arrival & 7) << 1) | lsb;
                if scores[start].is_infinite() {
                    continue;
                }
                let involved = (input << 4) | start as u32;
                let mut metric = scores[start];
                for (k, &g) in G.iter().enumerate() {
                    if let Some(llr) = branch[k] {
                        let expected = (involved & g).count_ones() & 1;
                        metric += if expected == 0 { llr } else { -llr };
                    }
                }
                if metric > next[arrival] {
                    next[arrival] = metric;
                    back[step][arrival] = start as u8;
                }
            }
        }
        scores = next;
    }

    // The encoder is flushed with K - 1 zero bits, so it ends in state 0.
    let mut state = 0usize;
    let mut bits = vec![0u8; n];
    for step in (0..n).rev() {
        bits[step] = ((state >> (K - 2)) & 1) as u8;
        state = back[step][state] as usize;
    }
    bits
}

/// Class-2 CRC, clause 5.2.3: eight bits (four when the first half was
/// stolen), each the parity of a fixed set of class-2 bits.
fn crc_ok(decoded: &[u8], half: bool) -> bool {
    let (n0, n1, n2, tables) = if half {
        (N0, N1, N2, &FS_TAB_CRC[..])
    } else {
        (N0_2, N1_2, N2_2, &TAB_CRC[..])
    };
    let data = &decoded[n0 + n1..n0 + n1 + n2];
    let crc = &decoded[n0 + n1 + n2..n0 + n1 + n2 + tables.len()];
    tables.iter().zip(crc).all(|(positions, &want)| {
        let parity = positions.iter().fold(0u8, |p, &i| p ^ data[i - 1]);
        parity == want
    })
}

/// Reorder the class-ordered bits into the 137-bit speech frame(s), clause
/// 5.2.5. A stolen first half leaves frame 1 zeroed and only fills frame 2.
fn unbuild(decoded: &[u8], half: bool) -> [[u8; FRAME_BITS]; 2] {
    let mut frames = [[0u8; FRAME_BITS]; 2];
    if half {
        for (i, &pos) in TAB0.iter().enumerate() {
            frames[1][pos - 1] = decoded[i];
        }
        for (i, &pos) in TAB1.iter().enumerate() {
            frames[1][pos - 1] = decoded[N0 + i];
        }
        for (i, &pos) in TAB2.iter().enumerate() {
            frames[1][pos - 1] = decoded[N0 + N1 + i];
        }
    } else {
        for (i, &pos) in TAB0.iter().enumerate() {
            frames[0][pos - 1] = decoded[2 * i];
            frames[1][pos - 1] = decoded[2 * i + 1];
        }
        for (i, &pos) in TAB1.iter().enumerate() {
            frames[0][pos - 1] = decoded[N0_2 + 2 * i];
            frames[1][pos - 1] = decoded[N0_2 + 2 * i + 1];
        }
        for (i, &pos) in TAB2.iter().enumerate() {
            frames[0][pos - 1] = decoded[N0_2 + N1_2 + 2 * i];
            frames[1][pos - 1] = decoded[N0_2 + N1_2 + 2 * i + 1];
        }
    }
    frames
}

fn parity(bits: &[u8], positions: &[usize]) -> u8 {
    positions.iter().fold(0, |p, &i| p ^ bits[i - 1])
}

/// Encode a slot the way the standard does: class order, CRC, punctured
/// convolutional code and the interleaver. Used by the simulator and tests.
pub(crate) fn encode_slot(frames: &[[u8; FRAME_BITS]; 2], half: bool) -> Vec<u8> {
    let (n0, n1, n2) = if half {
        (N0, N1, N2)
    } else {
        (N0_2, N1_2, N2_2)
    };
    let mut class = Vec::new();
    if half {
        class.extend(TAB0.iter().map(|&p| frames[1][p - 1]));
        class.extend(TAB1.iter().map(|&p| frames[1][p - 1]));
        class.extend(TAB2.iter().map(|&p| frames[1][p - 1]));
    } else {
        for &p in &TAB0 {
            class.push(frames[0][p - 1]);
            class.push(frames[1][p - 1]);
        }
        for &p in &TAB1 {
            class.push(frames[0][p - 1]);
            class.push(frames[1][p - 1]);
        }
        for &p in &TAB2 {
            class.push(frames[0][p - 1]);
            class.push(frames[1][p - 1]);
        }
    }

    let data0 = &class[..n0];
    let data1 = &class[n0..n0 + n1];
    let data2 = &class[n0 + n1..n0 + n1 + n2];
    let tables = if half { &FS_TAB_CRC[..] } else { &TAB_CRC[..] };
    let mut bits = Vec::with_capacity(n1 + n2 + tables.len() + K - 1);
    bits.extend_from_slice(data1);
    bits.extend_from_slice(data2);
    bits.extend(tables.iter().map(|t| parity(data2, t)));
    bits.extend([0; K - 1]);

    let coded = convolutional(&bits, &A1, if half { &FS_A2 } else { &A2 }, n1);
    let mut slot = data0.to_vec();
    slot.extend_from_slice(&coded);

    if half {
        let mut out = vec![0u8; 216];
        for i in 0..216 {
            out[(101 * (i + 1)) % 216] = slot[i];
        }
        out
    } else {
        let mut out = vec![0u8; 432];
        for col in 0..COLUMNS {
            for row in 0..LINES {
                out[col * LINES + row] = slot[row * COLUMNS + col];
            }
        }
        out
    }
}

fn convolutional(bits: &[u8], table1: &[u8; 24], table2: &[u8; 24], n1: usize) -> Vec<u8> {
    let mut state = 0u32;
    let mut mother = Vec::with_capacity(bits.len() * 3);
    for &bit in bits {
        let involved = (u32::from(bit) << 4) | state;
        for &g in &G {
            mother.push((involved & g).count_ones() as u8 & 1);
        }
        state = (state >> 1) | (u32::from(bit) << 3);
    }
    let mut out = Vec::new();
    for step in 0..n1 {
        let p = step % 8;
        for row in 0..3 {
            if table1[p + row * 8] != 0 {
                out.push(mother[step * 3 + row]);
            }
        }
    }
    let base = n1 * 3;
    for step in 0..bits.len() - n1 {
        let p = step % 8;
        for row in 0..3 {
            if table2[p + row * 8] != 0 {
                out.push(mother[base + step * 3 + row]);
            }
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    fn bits(seed: &mut u32) -> [u8; FRAME_BITS] {
        let mut f = [0u8; FRAME_BITS];
        for b in &mut f {
            *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            *b = ((*seed >> 16) & 1) as u8;
        }
        f
    }

    #[test]
    fn full_slot_round_trip() {
        let mut seed = 7;
        let frames = [bits(&mut seed), bits(&mut seed)];
        let slot = decode_slot(&llr(&encode_slot(&frames, false)));
        assert_eq!(slot.bfi, 0);
        assert_eq!(slot.frames, frames);
    }

    #[test]
    fn stolen_first_half_round_trip() {
        let mut seed = 9;
        let frames = [[0u8; FRAME_BITS], bits(&mut seed)];
        let slot = decode_slot(&llr(&encode_slot(&frames, true)));
        assert_eq!(slot.bfi, 1);
        assert_eq!(slot.frames[1], frames[1]);
    }

    #[test]
    fn a_corrupt_crc_is_flagged() {
        let frames = [[0u8; FRAME_BITS]; 2];
        let mut values = llr(&encode_slot(&frames, false));
        for x in values.iter_mut().step_by(3) {
            *x = -*x;
        }
        let slot = decode_slot(&values);
        assert_ne!(slot.bfi, 0);
    }

    fn llr(bits: &[u8]) -> Vec<f32> {
        bits.iter().map(|&b| if b == 0 { 1.0 } else { -1.0 }).collect()
    }

    fn frame_str(frame: &[u8; FRAME_BITS]) -> String {
        frame.iter().map(|&b| if b == 0 { '0' } else { '1' }).collect()
    }

    fn slot_llr(bits: &str) -> Vec<f32> {
        bits.bytes().map(|b| if b == b'0' { 1.0 } else { -1.0 }).collect()
    }

    // ETSI EN 300 395-2 reference `ccoder`/`cdecoder` on two random speech
    // frames (full slot) and on a stolen first half.
    #[test]
    fn matches_etsi_reference_full_slot() {
        let slot = "001011010011011011010010111110001000111010100011100100100010000000010100111010110001110010101001010011110110111010000101101111101110110000000110101011110100010000011110011011110000110101111110011001000111011101111000101111000011111110101000101111001111101111101101100110010101011010100111100010001101011001100100111000110110110101101101000100101111101010000000011100101100101001111010010000110000001010011101101100111010100101001001";
        let want = [
            "11000011111011001000011001101000010101011001110011011001101001000110011101100001010000100010001010110100000110000011011001010001100011011",
            "11001111000010001011011001110100011110111010111101101000001010011011111001001010101000011101011011011100110001010011110000010101101000110",
        ];
        let out = decode_slot(&slot_llr(slot));
        assert_eq!(out.bfi, 0);
        assert_eq!(frame_str(&out.frames[0]), want[0]);
        assert_eq!(frame_str(&out.frames[1]), want[1]);
    }

    #[test]
    fn matches_etsi_reference_stolen_half() {
        let slot = "111111001011100101010100011011000111110110110010110100100110111001101111110010101011100000010100110011110110011011010000011000100010101110110000101001111010001000111001110010000000111011001101110001000001101110011101";
        let want = "11011000000010001011010101001100101001100000011000101001010110100011011001110011111000011010011001011101010110010011110001111111100001000";
        let out = decode_slot(&slot_llr(slot));
        assert_eq!(out.bfi, 1);
        assert_eq!(frame_str(&out.frames[1]), want);
    }
}
