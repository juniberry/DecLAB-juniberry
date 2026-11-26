// made by CasualArclamp
//! The Motorola (P25) talker alias: the reassembly of its three fragment
//! carriers and the shared message decode.
//!
//! The message (once reassembled) is a packed bit stream: WACN(20) +
//! system(12) + radio(24) — the "SUID" — then the alias obfuscated by a
//! proprietary per-byte cipher (2 bytes per UTF-16 BE character) and a
//! trailing CRC-16/GSM (poly 0x1021, init 0, xor-out 0xFFFF). The cipher
//! region is self-delimiting: it is the shortest even length whose CRC
//! matches with only zero pad after it, which strips a carrier's block
//! filler before the length-seeded cipher runs.
//!
//! Carriers (each with its own assembler here, all feeding
//! [`decode_message`]):
//! - phase 1 voice: link control LCF 0x15 (header) / 0x17 (data block),
//!   44 bits per block;
//! - phase 2 traffic: FACCH-S MAC PDUs, opcode 0x91 (header) / 0x95
//!   (data) under MFID 0x90, nibble-aligned fragments;
//! - control channel: vendor TSBK opcode 0x15 under MFID 0x90 (Motorola)
//!   or 0xA4 (Harris), 3 bytes of cipher per block.
//!
//! The framing, the per-byte cipher and its 256-byte table are facts
//! about Motorola's wire format, documented by GopherTrunk's clean-room
//! reverse engineering (Apache-2.0,
//! https://github.com/MattCheramie/GopherTrunk, issues #376 and #773);
//! this is a faithful port with attribution. Verified end to end against
//! their real-capture ground truth: RID 200062 → "CRIO 0062", CRC
//! 0x6A96.

pub const MAX_BLOCKS: usize = 32;
const STALE_S: f64 = 10.0;
/// The SUID's width (WACN 20 + system 12 + radio 24).
const SUID_BYTES: usize = 7;

/// A decoded alias message.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub wacn: u32,
    pub system_id: u16,
    pub radio_id: u32,
    pub alias: String,
    /// Clean printable ASCII: trustworthy as a name.
    pub reliable: bool,
    /// The trailing CRC-16/GSM matched.
    pub crc_ok: bool,
}

/// Decode a reassembled, byte-packed message (MSB first).
pub fn decode_message(msg: &[u8]) -> Option<Message> {
    if msg.len() < SUID_BYTES + 2 + 2 {
        return None;
    }
    let bits = |start: usize, n: usize| {
        (start..start + n).fold(0u32, |v, i| {
            let bit = (msg[i / 8] >> (7 - i % 8)) & 1;
            (v << 1) | u32::from(bit)
        })
    };
    let wacn = bits(0, 20);
    let system_id = bits(20, 12) as u16;
    let radio_id = bits(32, 24);

    // The cipher region: the shortest even length whose CRC-16/GSM
    // matches with only zero pad after it.
    let max = msg.len() - SUID_BYTES - 2;
    let mut len = None;
    for l in (2..=max).step_by(2) {
        let end = SUID_BYTES + l;
        if crc16_gsm(&msg[..end]) == u16::from_be_bytes([msg[end], msg[end + 1]])
            && msg[end + 2..].iter().all(|&b| b == 0)
        {
            len = Some(l);
            break;
        }
    }
    // No self-consistent CRC: legacy framing — the final two bytes are
    // the CRC and everything between them and the SUID is ciphertext.
    let cipher_len = len.unwrap_or(max);
    let crc_ok = if len.is_some() {
        true
    } else {
        crc16_gsm(&msg[..SUID_BYTES + max])
            == u16::from_be_bytes([msg[SUID_BYTES + max], msg[SUID_BYTES + max + 1]])
    };
    let encoded = &msg[SUID_BYTES..SUID_BYTES + cipher_len];

    let (alias, reliable) = render(decode_cipher(encoded));
    Some(Message {
        wacn,
        system_id,
        radio_id,
        alias,
        reliable,
        crc_ok,
    })
}

/// CRC-16/GSM (poly 0x1021, init 0, xor-out 0xFFFF, no reflection).
pub fn crc16_gsm(data: &[u8]) -> u16 {
    data.iter()
        .fold(0u16, |crc, &b| {
            let c = crc ^ (u16::from(b) << 8);
            (0..8).fold(c, |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 })
        })
        ^ 0xFFFF
}

/// The per-byte cipher's substitution table (GopherTrunk, clean-room).
#[rustfmt::skip]
const LUT: [u8; 256] = [
    0x21, 0x45, 0x23, 0x7a, 0xb2, 0x98, 0xe3, 0xad, 0xf6, 0xab, 0xbf, 0xb8, 0x46, 0x57, 0x00, 0xcc,
    0x87, 0x1e, 0x1b, 0x27, 0xa0, 0xde, 0x24, 0xe2, 0xb9, 0x42, 0x3e, 0xcd, 0x4a, 0xb3, 0x43, 0x84,
    0x76, 0x56, 0x80, 0x63, 0xd6, 0xe7, 0xc5, 0x83, 0x19, 0xe1, 0x82, 0x6a, 0x9e, 0xdb, 0x58, 0x8f,
    0x81, 0x85, 0xc6, 0x61, 0x22, 0x12, 0x50, 0xfa, 0xc1, 0xd0, 0xe4, 0x18, 0x0f, 0x38, 0xb4, 0xa1,
    0x73, 0x7f, 0x6b, 0x2a, 0xd7, 0x37, 0xe6, 0xec, 0xa7, 0x75, 0x53, 0x88, 0xfb, 0x79, 0xed, 0xf9,
    0x74, 0x26, 0x1d, 0x3a, 0xe5, 0x44, 0x5d, 0xdc, 0x2b, 0xf8, 0x7e, 0x2c, 0x6e, 0x39, 0xe0, 0x06,
    0x25, 0xd8, 0xda, 0x20, 0xff, 0xe8, 0x62, 0xc9, 0x36, 0xe9, 0x04, 0xd5, 0x4e, 0x95, 0xd4, 0x01,
    0xc2, 0x29, 0x0e, 0x1f, 0xc0, 0x1a, 0x9c, 0xcf, 0x64, 0xb6, 0x65, 0x69, 0x6f, 0xdd, 0x94, 0x8d,
    0x41, 0x7d, 0xb5, 0xdf, 0xc3, 0xd9, 0xbe, 0xc7, 0x0a, 0xa2, 0x52, 0x60, 0xb7, 0x1c, 0x93, 0x66,
    0x77, 0xae, 0x6d, 0xd3, 0xc4, 0xc8, 0xbd, 0xea, 0x7b, 0x0d, 0xb1, 0x7c, 0x40, 0xcb, 0x07, 0xd2,
    0x28, 0x9d, 0xbc, 0x51, 0xb0, 0x8c, 0xf7, 0x55, 0x08, 0x47, 0xeb, 0x86, 0x89, 0x72, 0x10, 0x9f,
    0x3c, 0xee, 0xfe, 0x8a, 0x0c, 0xd1, 0x09, 0xef, 0x2e, 0x11, 0x96, 0x71, 0x3f, 0x3d, 0xf0, 0x4d,
    0xf1, 0x5f, 0xaa, 0x97, 0xa6, 0xf2, 0x54, 0xaf, 0xca, 0x5c, 0x48, 0xbb, 0x02, 0xa5, 0x9b, 0x0b,
    0x78, 0xf3, 0x5e, 0x3b, 0x05, 0xf4, 0xf5, 0x8b, 0xce, 0xba, 0x03, 0x70, 0xfc, 0xfd, 0x13, 0x17,
    0x14, 0xac, 0x2d, 0x2f, 0x6c, 0x68, 0x9a, 0x15, 0x5b, 0x8e, 0xa9, 0x16, 0x30, 0xa8, 0xa4, 0xa3,
    0x99, 0x92, 0x91, 0x31, 0x32, 0x49, 0x4f, 0x33, 0x34, 0x67, 0x90, 0x5a, 0x59, 0x35, 0x4b, 0x4c,
];

/// Inverses mod 256 of every odd byte (computed, not copied).
fn inv_odd() -> [u8; 256] {
    let mut t = [0u8; 256];
    for a in (1..256u16).step_by(2) {
        for x in (1..256u16).step_by(2) {
            if (a * x) & 0xFF == 1 {
                t[a as usize] = x as u8;
                break;
            }
        }
    }
    t
}

/// Decode `encoded` with the length-seeded cipher into UTF-16 BE bytes.
fn decode_cipher(encoded: &[u8]) -> Vec<u8> {
    let n = encoded.len() / 2;
    if n == 0 {
        return Vec::new();
    }
    let inv = inv_odd();
    let mut w: u16 = (0xC433u32 + 586 * (n as u32 - 1)) as u16;
    let mut out = Vec::with_capacity(2 * n);
    for &enc in &encoded[..2 * n] {
        out.push(inv[usize::from((w as u8) | 1)].wrapping_mul(LUT[enc as usize].wrapping_sub((w >> 8) as u8)));
        w = w.wrapping_add((293u32 * (u32::from(enc) + 1)) as u16);
    }
    let mut chars = Vec::with_capacity(2 * n);
    for k in 0..n {
        let (hi, lo) = (out[2 * k], out[2 * k + 1]);
        // A low byte that is a negative int8 packs as high 0xFF.
        chars.push(if lo >= 0x80 { 0xFF } else { hi });
        chars.push(lo);
    }
    chars
}

/// Render the decoded UTF-16 BE characters as printable ASCII; `false`
/// when anything non-printable survived (corruption).
fn render(raw: Vec<u8>) -> (String, bool) {
    let mut reliable = raw.len() % 2 == 0;
    let mut out = Vec::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i + 1 < raw.len() {
        let (hi, lo) = (raw[i], raw[i + 1]);
        if hi == 0 && lo == 0 {
            // NUL: only trailing padding is expected.
            reliable &= raw[i + 2..].iter().all(|&b| b == 0);
            break;
        }
        if hi == 0 && (0x20..0x7F).contains(&lo) {
            out.push(lo);
        } else {
            reliable = false;
        }
        i += 2;
    }
    (String::from_utf8_lossy(&out).into_owned(), reliable)
}

/// One completed alias.
#[derive(Debug, Clone, PartialEq)]
pub struct Alias {
    pub radio_id: u32,
    pub name: String,
    pub reliable: bool,
}

/// Blocks in flight for one message.
struct Blocks {
    parts: Vec<Option<Vec<u8>>>,
    updated_s: f64,
}

impl Blocks {
    fn new(count: usize, now_s: f64) -> Blocks {
        Blocks { parts: vec![None; count], updated_s: now_s }
    }

    fn put(&mut self, index: usize, bytes: Vec<u8>, now_s: f64) {
        if index < self.parts.len() {
            self.parts[index] = Some(bytes);
            self.updated_s = now_s;
        }
    }

    fn stale(&self, now_s: f64) -> bool {
        now_s - self.updated_s > STALE_S
    }

    /// The parts in order, once every block has arrived.
    fn complete(&mut self) -> Option<Vec<Vec<u8>>> {
        if self.parts.iter().all(Option::is_some) {
            Some(self.parts.iter_mut().map(Option::take).map(|p| p.expect("some")).collect())
        } else {
            None
        }
    }
}

fn pack_nibbles(nibs: &[u8]) -> Vec<u8> {
    nibs.chunks(2)
        .map(|c| (c[0] << 4) | c.get(1).copied().unwrap_or(0))
        .collect()
}

fn byte_nibbles(b: &[u8]) -> Vec<u8> {
    b.iter().flat_map(|v| [v >> 4, v & 0x0F]).collect()
}

/// The phase 1 link-control carrier: LCF 0x15 header and 0x17 data
/// blocks over the voice channel (GopherTrunk's
/// `MotorolaTalkerAliasBuf`); each data block carries 44 bits: 4 in the
/// low nibble of its third byte, 40 in bytes 4..9.
#[derive(Default)]
pub struct LcAssembler {
    count: usize,
    seq: u8,
    blocks: Option<Blocks>,
    emitted: Option<(u32, String)>,
}

impl LcAssembler {
    /// One link control word's 9 bytes (byte 0 is the LCF). Returns the
    /// alias once the header's declared blocks have all arrived.
    pub fn add(&mut self, content: &[u8; 9], now_s: f64) -> Option<Alias> {
        match content[0] & 0x3F {
            // Header: MFID(1) TG(2-3) count(4) format(5) reserved(6)
            // seq(7 hi) checksum.
            0x15 if matches!(content[1], 0x90 | 0xA4) => {
                let count = content[4] as usize;
                if count == 0 || count > MAX_BLOCKS {
                    return None;
                }
                self.seq = content[7] >> 4;
                self.count = count;
                self.blocks = Some(Blocks::new(count, now_s));
                None
            }
            // Data block: MFID(1) number(2, 1-based) seq(3 hi) + the
            // fragment's first nibble (3 lo), then 40 bits (4..9).
            0x17 if matches!(content[1], 0x90 | 0xA4) => {
                let number = content[2] as usize;
                if number == 0 || number > self.count || content[3] >> 4 != self.seq {
                    return None;
                }
                let b = self.blocks.as_mut()?;
                if b.stale(now_s) {
                    return None;
                }
                let mut frag = vec![content[3] & 0x0F];
                frag.extend_from_slice(&content[4..9]);
                b.put(number - 1, frag, now_s);
                let parts = b.complete()?;
                // Each block's 44 bits: its lead nibble then 40 more.
                let nibs: Vec<u8> = parts.iter().flat_map(|p| {
                    let mut n = vec![p[0] & 0x0F];
                    n.extend(byte_nibbles(&p[1..6]));
                    n
                }).collect();
                let msg = pack_nibbles(&nibs);
                self.blocks = None;
                self.emit(&msg)
            }
            _ => None,
        }
    }

    fn emit(&mut self, msg: &[u8]) -> Option<Alias> {
        let m = decode_message(msg)?;
        if !m.reliable || m.alias.is_empty() {
            return None;
        }
        if self.emitted.as_ref() == Some(&(m.radio_id, m.alias.clone())) {
            return None;
        }
        self.emitted = Some((m.radio_id, m.alias.clone()));
        Some(Alias { radio_id: m.radio_id, name: m.alias, reliable: m.reliable })
    }
}

/// The phase 2 FACCH-S carrier: MAC opcodes 0x91 (header) / 0x95 (data)
/// under MFID 0x90 (GopherTrunk's `MotorolaAliasAssembler`). The header
/// carries an 8-byte fragment (the SUID leads it); each data block a
/// 100-bit fragment that leads with one cipher nibble, so the fragments
/// concatenate as a nibble stream.
#[derive(Default)]
pub struct FacchAssembler {
    header: Option<(u16, usize, u8, Vec<u8>)>, // talkgroup, count, seq, fragment
    blocks: Option<Blocks>,
    leads: Vec<u8>,
    emitted: Option<(u32, String)>,
}

impl FacchAssembler {
    /// One MAC PDU's bytes (opcode, MFID, payload). Returns the alias
    /// and the talkgroup once complete.
    pub fn add(&mut self, bytes: &[u8], now_s: f64) -> Option<(Alias, u16)> {
        match (bytes.first().copied()?, bytes.get(1).copied()?) {
            (0x91, 0x90) => {
                let p = &bytes[2..];
                let count = *p.get(3)? as usize;
                if count == 0 || count > MAX_BLOCKS || p.len() < 15 {
                    return None;
                }
                self.header = Some((
                    u16::from_be_bytes([p[1], p[2]]),
                    count,
                    p[5] & 0x0F,
                    p[7..15].to_vec(),
                ));
                self.blocks = Some(Blocks::new(count, now_s));
                self.leads = vec![0u8; count];
                None
            }
            (0x95, 0x90) => self.data(&bytes[2..], now_s),
            _ => None,
        }
    }

    fn data(&mut self, p: &[u8], now_s: f64) -> Option<(Alias, u16)> {
        if p.len() < 15 {
            return None;
        }
        let (tg, count, seq) = self.header.as_ref().map(|(t, c, s, _)| (*t, *c, *s))?;
        let b = self.blocks.as_mut()?;
        if b.stale(now_s) {
            return None;
        }
        let number = *p.get(1)? as usize;
        if number == 0 || number > count || p[2] >> 4 != seq {
            return None;
        }
        b.put(number - 1, p[3..15].to_vec(), now_s);
        self.leads[number - 1] = p[2] & 0x0F;
        let parts = b.complete()?;
        let header = self.header.take().unwrap_or_default().3;
        self.blocks = None;
        let mut nibs = byte_nibbles(&header);
        for (i, part) in parts.iter().enumerate() {
            nibs.push(self.leads[i]);
            nibs.extend_from_slice(&byte_nibbles(part));
        }
        let m = decode_message(&pack_nibbles(&nibs))?;
        if !m.reliable || m.alias.is_empty() || self.emitted.as_ref() == Some(&(m.radio_id, m.alias.clone())) {
            return None;
        }
        self.emitted = Some((m.radio_id, m.alias.clone()));
        Some((Alias { radio_id: m.radio_id, name: m.alias, reliable: m.reliable }, tg))
    }
}

/// The control-channel carrier: vendor TSBK opcode 0x15 under MFID
/// 0x90/0xA4; 3 bytes of cipher per block, byte-aligned.
#[derive(Default)]
pub struct TsbkAssembler {
    blocks: Option<Blocks>,
    emitted: Option<(u32, String)>,
}

impl TsbkAssembler {
    /// One vendor TSBK: the source id, block index (0-based), count and
    /// the block's 3 cipher bytes.
    pub fn add(&mut self, source: u32, index: u8, count: u8, data: [u8; 3], now_s: f64) -> Option<Alias> {
        let count = count as usize;
        if count == 0 || count > MAX_BLOCKS || usize::from(index) >= count {
            return None;
        }
        let fresh = self
            .blocks
            .as_ref()
            .is_none_or(|b| b.parts.len() != count || b.stale(now_s));
        if fresh {
            self.blocks = Some(Blocks::new(count, now_s));
        }
        let b = self.blocks.as_mut()?;
        b.put(usize::from(index), data.to_vec(), now_s);
        let parts = b.complete()?;
        self.blocks = None;
        let msg: Vec<u8> = parts.concat();
        let m = decode_message(&msg)?;
        if !m.reliable || m.alias.is_empty() || m.radio_id != source {
            return None;
        }
        if self.emitted.as_ref() == Some(&(m.radio_id, m.alias.clone())) {
            return None;
        }
        self.emitted = Some((m.radio_id, m.alias.clone()));
        Some(Alias { radio_id: m.radio_id, name: m.alias, reliable: m.reliable })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GopherTrunk #376/#773 ground truth: the Victorian MMR FACCH-S
    /// alias for RID 200062 reassembles to SUID | 18 cipher bytes |
    /// CRC 0x6A96 | pad, and decodes to "CRIO 0062".
    #[test]
    fn decodes_the_real_capture_message() {
        let msg: Vec<u8> = vec![
            0xBE, 0xE0, 0x01, 0x64, 0x03, 0x0D, 0x7E, // SUID (RID 200062)
            0x24, 0x44, 0xF6, 0xFF, 0x2F, 0xA9, 0xAC, 0x3E, 0xC3, 0x44,
            0x32, 0xFA, 0x63, 0xCC, 0x81, 0xC3, 0xC5, 0xD9, // cipher
            0x6A, 0x96, // CRC-16/GSM
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pad
        ];
        let m = decode_message(&msg).expect("decodes");
        assert_eq!(m.radio_id, 200062);
        assert_eq!(m.alias, "CRIO 0062");
        assert!(m.reliable);
        assert!(m.crc_ok);
    }

    /// The FACCH-S assembler over the SDRTrunk MSG dumps (opcode, MFID,
    /// payload; trailing FACCH CRC bytes dropped), including the
    /// nibble-aligned data fragments and a live-length 16-byte payload.
    #[test]
    fn assembles_the_facch_pdus() {
        let header = [
            0x91, 0x90, 0x11, 0x4E, 0xF0, 0x02, 0x01, 0x00, 0x06, 0xBE, 0xE0, 0x01, 0x64, 0x03, 0x0D, 0x7E, 0x24,
        ];
        let data1 = [
            0x95, 0x90, 0x11, 0x01, 0x04, 0x4F, 0x6F, 0xF2, 0xFA, 0x9A, 0xC3, 0xEC, 0x34, 0x43, 0x2F, 0xA6, 0x3C,
        ];
        let data2 = [
            0x95, 0x90, 0x11, 0x02, 0x0C, 0x81, 0xC3, 0xC5, 0xD9, 0x6A, 0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        let mut a = FacchAssembler::default();
        assert!(a.add(&header, 0.0).is_none());
        assert!(a.add(&data1, 1.0).is_none());
        let (alias, tg) = a.add(&data2, 2.0).expect("completes");
        assert_eq!(tg, 20208);
        assert_eq!(alias.radio_id, 200062);
        assert_eq!(alias.name, "CRIO 0062");

        // The same with a live decoder's extra trailing byte, ignored.
        let mut a = FacchAssembler::default();
        let mut live = header.to_vec();
        live.push(0xA5);
        assert!(a.add(&live, 0.0).is_none());
        let mut live1 = data1.to_vec();
        live1.push(0xA5);
        assert!(a.add(&live1, 1.0).is_none());
        let (alias, _) = a.add(&data2, 2.0).expect("completes");
        assert_eq!(alias.name, "CRIO 0062");
    }

    #[test]
    fn the_lc_assembler_reassembles_44_bit_blocks() {
        // A message of exactly 5 blocks × 44 bits = 220 bits: the 27
        // real bytes (SUID + 18 cipher + CRC) plus 4 zero bits. Split
        // across the LC data blocks with the block lead nibble inside
        // the stream; the trailing zeros are the pad the CRC search
        // strips.
        let mut msg: Vec<u8> = vec![0xBE, 0xE0, 0x01, 0x64, 0x03, 0x0D, 0x7E];
        msg.extend_from_slice(&[
            0x24, 0x44, 0xF6, 0xFF, 0x2F, 0xA9, 0xAC, 0x3E, 0xC3, 0x44,
            0x32, 0xFA, 0x63, 0xCC, 0x81, 0xC3, 0xC5, 0xD9,
        ]);
        msg.extend_from_slice(&crc16_gsm(&msg).to_be_bytes());
        // Pad to a whole number of 44-bit blocks (even counts keep the
        // total byte-aligned); the zeros are the pad the CRC search
        // strips.
        while msg.len() * 8 % 44 != 0 {
            msg.push(0);
        }
        assert_eq!(msg.len() * 8 % 44, 0);
        assert_eq!(crc16_gsm(&msg[..25]), 0x6A96);

        let mut a = LcAssembler::default();
        let mut header = [0u8; 9];
        header[0] = 0x15;
        header[1] = 0x90;
        header[2..4].copy_from_slice(&4001u16.to_be_bytes());
        header[4] = (msg.len() * 8 / 44) as u8;
        header[5] = 1;
        assert!(a.add(&header, 0.0).is_none());
        for (i, block) in msg.chunks(6).enumerate() {
            let mut content = [0u8; 9];
            content[0] = 0x17;
            content[1] = 0x90;
            content[2] = (i + 1) as u8;
            let bit = 44 * i;
            let get = |off: usize, n: usize| {
                (off..off + n).fold(0u64, |v, p| {
                    let b = msg.get(p / 8).copied().unwrap_or(0);
                    (v << 1) | u64::from((b >> (7 - p % 8)) & 1)
                })
            };
            content[3] = get(bit, 4) as u8;
            let mut frag = [0u8; 5];
            let rest = get(bit + 4, 40);
            for (j, f) in frag.iter_mut().enumerate() {
                *f = (rest >> (32 - 8 * j)) as u8;
            }
            content[4..9].copy_from_slice(&frag);
            let last = i + 1 == msg.len() * 8 / 44;
            if last {
                let alias = a.add(&content, 1.0).expect("completes");
                assert_eq!(alias.radio_id, 200062);
                assert_eq!(alias.name, "CRIO 0062");
            } else {
                assert!(a.add(&content, 1.0).is_none());
            }
        }
    }

    #[test]
    fn the_tsbk_assembler_rejects_a_short_message() {
        let mut a = TsbkAssembler::default();
        assert!(a.add(7, 0, 2, [1, 2, 3], 0.0).is_none());
        assert!(a.add(7, 1, 2, [4, 5, 6], 1.0).is_none(), "too short to decode");
    }
}
