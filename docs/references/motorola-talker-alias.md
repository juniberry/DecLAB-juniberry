# Motorola (P25) talker alias — reference notes

The Motorola (P25) talker alias, as documented by GopherTrunk's field
guide (https://gophertrunk.org/reference/p25-talker-alias/ and
/reference/motorola-talker-alias-cipher/), collected 2026-11-25 as the
reference for DecLAB's deferred alias work (TRUNK_TRACKING_PLAN.md M6).

This module is a summary for the implementation, not the implementation
itself; the working reference source is GopherTrunk's
`internal/radio/p25/motorola/alias.go`
(https://raw.githubusercontent.com/MattCheramie/GopherTrunk/main/internal/radio/p25/motorola/alias.go),
Apache-2.0, which may be ported with attribution (DecLAB is
GPL-3.0-or-later, so an Apache-2.0 port is fine; SDRTrunk's GPLv3
implementation could be ported too but GopherTrunk's clean-room version
carries the verification story).

# Message framing

Once an alias's fragments are reassembled, the message is a packed bit
stream (MSB first):

```
bits 0..19      WACN (20 bits)
bits 20..31     system ID (12 bits)
bits 32..55     radio (subscriber) ID (24 bits)   — together the "SUID"
bits 56..end-16 the alias, obfuscated by the per-byte cipher (2 bytes
                per UTF-16 BE character)
last 16 bits    CRC-16/GSM (poly 0x1021, init 0, xor-out 0xFFFF, no
                reflection) over everything before it
```

The CRC is self-delimiting: a FACCH block's zero-pad rides along in the
reassembly, so the cipher region is recovered as the shortest even
length L whose CRC-16/GSM over SUID+cipher matches and after which the
frame is all zero. Feeding the pad in as ciphertext corrupts the
cipher's length seed. Verified against a real capture (RID 200062 →
"CRIO 0062", CRC 0x6A96, 6 pad bytes).

# The per-byte cipher

Proprietary Motorola obfuscation, no vendor spec; recovered clean-room
by GopherTrunk (black-box oracle analysis, ~22,000 observations,
validated 1242/1242 held-out characters and against real on-air
traffic). Per encoded byte i, with W a 16-bit accumulator (byte
arithmetic mod 256, W mod 2^16):

```
W     = 0xC433 + 586*(n-1)                              seed, n = len/2 chars
out[i] = invOdd[(W & 0xFF) | 1] · (LUT[enc[i]] − (W >> 8))
W     += 293 * (enc[i] + 1)
```

- `LUT` is a 256-byte bijection (the substitution table in
  `alias.go`; port it verbatim with attribution).
- `invOdd` is the modular inverse of the accumulator's low byte
  (forced odd) mod 256 — computed, not a table to copy.
- The accumulator step is additive; an earlier multiplicative guess
  was wrong.
- Character k packs as (out[2k] high, out[2k+1] low) UTF-16 BE, with
  the high byte forced to 0xFF when the low byte ≥ 0x80 (negative
  int8).

Reliability: the decode is trustworthy when the result is clean
printable ASCII (0x00 high bytes, 0x20..0x7E low bytes, NUL only as
trailing padding); anything else is flagged unreliable and surfaced as
suspect, not a confirmed name.

# Carriers (fragment transports)

All reassemble to the framing above:

- P25 phase 1: LDU1 link control and TDULC link control.
- P25 phase 2: the FACCH-S MAC PDU.
- Control channel: a vendor TSBK, opcode 0x15 under either MFID 0x90
  (Motorola) or 0xA4 (Harris). Each block carries a source ID, a block
  index, a block count and three bytes of alias data (bit layout in
  GopherTrunk's `internal/radio/p25/phase1/tsbk_vendor.go`; same MFID
  dispatch — vendor blocks must never fall through a standard path).

# Provenance and licensing

- GopherTrunk: Apache-2.0. The cipher and table were recovered by
  clean-room reverse engineering (no GPL source or table read);
  SDRTrunk's GPLv3 implementation exists but was deliberately not
  ported by them. For DecLAB either licence is acceptable (DecLAB is
  GPL-3.0-or-later), but the Apache-2.0 provenance is the cleaner
  attribution path.
- Provenance record:
  https://github.com/MattCheramie/GopherTrunk/blob/main/research/p25-talker-alias-cleanroom-provenance.md
- GopherTrunk issues: #773 (cipher verified), #778 (SUID framing /
  nibble-aligned reassembly), #376 (real capture), #711 (unreliable
  flag).

# What this unblocks

Landed 2026-11-26 in `crates/declab-pmr/src/p25/alias.rs`: the framing +
cipher port (`decode_message`) and the three fragment assemblers
(`LcAssembler` for the phase 1 voice channel, `FacchAssembler` for phase 2
FACCH-S, `TsbkAssembler` for the control channel's vendor TSBK 0x15,
parsed as `Tsbk::VendorAlias`). The P25 and p25p2 adapters emit
`TrunkAlias` and the trunk store fills the radio's OTA alias. Pinned
against the #376 ground truth (RID 200062 → "CRIO 0062", CRC 0x6A96).
